//! L'outil « Mémoire » de dashu (SPEC, « Mémoire de Claude », étape 5) : les
//! pages qui montrent, en lecture seule, ce que le service de la mémoire
//! garde. Notes, graphe, runs, quota et zip du vault.
//!
//! Outil réservé, comme 1Life : il n'existe que pour les comptes autorisés
//! (`dashu tools grant <email> memoire`) et seulement si le service est réglé
//! (`MEMOIRE_URL` et `MEMOIRE_TOKEN`). Pour tout autre cas, sans session
//! comprise, toutes ses adresses répondent 404 comme une adresse qui
//! n'existe pas. Rien n'écrit dans la mémoire : le client n'envoie que des
//! `GET` au service. Seule exception à « que des `GET` » : `POST
//! /memoire/bascule` (administrateur, session web et jeton CSRF), qui range
//! dans dashu le souhait de basculer l'atelier vers un compte
//! (`crate::validation::bascule`).
//!
//! Tout passe par le serveur de dashu ([`super::client`]) : le navigateur ne
//! parle jamais au service, ne voit jamais le jeton, et la CSP reste celle du
//! site (`connect-src 'self'`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use askama::Template;
use axum::Form;
use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::json;

use super::client::{self, Memoire, MemoireError, RunFilters};
use super::historique;
use super::locataire::Locataire;
use super::modele::{
    FENETRE_5H_SECS, FENETRE_7J_SECS, Fenetre, Frontmatter, NIVEAU_BASCULER, NoteType,
    QUOTA_ALERTE, QuotaCompte, QuotaEtat, lire_fenetre,
};
use super::prix;
use super::quota::Verdict;
use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::notes::markdown;
use crate::registry;
use crate::settings::instance::is_admin;
use crate::time;
use crate::validation::bascule;
use crate::web::{self, AppError, AppResult};

/// Identifiant de l'outil dans le registre.
pub const TOOL: &str = "memoire";
/// Début des adresses des notes (les liens `[[slug]]` y mènent).
const NOTE_BASE: &str = "/memoire/n";

// ---------------------------------------------------------------------
// Accès à l'outil
// ---------------------------------------------------------------------

/// Le locataire de ce compte, créé au premier besoin : tiré par dashu,
/// enregistré, puis créé dans le service (idempotent). Il ne vient que de la
/// table `memoire_locataires`, jamais d'une requête.
async fn locataire_du_compte(
    state: &AppState,
    memoire: &Memoire,
    user_id: i64,
) -> AppResult<Arc<Memoire>> {
    let tire = Locataire::nouveau();
    let tire = tire.as_str();
    let now = time::now();
    let neuf = sqlx::query!(
        "INSERT INTO memoire_locataires (user_id, locataire, cree_le) VALUES (?, ?, ?)
         ON CONFLICT (user_id) DO NOTHING",
        user_id,
        tire,
        now
    )
    .execute(&state.db)
    .await?
    .rows_affected()
        > 0;
    if neuf && let Err(error) = memoire.creer_locataire(tire).await {
        // Pas de ligne sans espace : la prochaine ouverture recommence.
        sqlx::query!("DELETE FROM memoire_locataires WHERE user_id = ?", user_id)
            .execute(&state.db)
            .await?;
        return Err(AppError::Unavailable(error.message()));
    }
    let id = sqlx::query_scalar!(
        "SELECT locataire FROM memoire_locataires WHERE user_id = ?",
        user_id
    )
    .fetch_one(&state.db)
    .await?;
    let vue = memoire.chez(&id).ok_or(AppError::NotFound)?;
    Ok(Arc::new(vue))
}

/// Le compte peut entrer : connecté, autorisé, et le service est réglé, sinon
/// 404 (pas la page de connexion, ni 403 : rien ne dit que l'outil existe).
/// Masqué dans l'espace actif : retour à l'accueil de l'espace, comme les
/// autres outils.
///
/// Avec `MEMOIRE_TOKEN_SERVICE`, un compte qui n'est pas administrateur
/// n'a que son locataire : le client rendu est le sien, et les pages
/// réservées (`reserve`) répondent 404. L'administrateur, et tout le monde
/// sans ce jeton, garde `principal`.
async fn enter(
    state: &AppState,
    ctx: Result<Ctx, Response>,
    reserve: bool,
) -> AppResult<Result<(Ctx, Arc<Memoire>), Response>> {
    let ctx = ctx.map_err(|_| AppError::NotFound)?;
    let memoire = state.memoire.clone().ok_or(AppError::NotFound)?;
    if ctx.tools.tool(TOOL).is_none() {
        return Err(AppError::NotFound);
    }
    if let Some(back) = registry::guard(&ctx, TOOL).await? {
        return Ok(Err(back));
    }
    if memoire.ouverte() && !is_admin(&state.db, ctx.user.id).await? {
        if reserve {
            return Err(AppError::NotFound);
        }
        let vue = locataire_du_compte(state, &memoire, ctx.user.id).await?;
        return Ok(Ok((ctx, vue)));
    }
    Ok(Ok((ctx, memoire)))
}

/// Sortie anticipée d'un handler : la réponse déjà prête (retour à
/// l'accueil de l'espace) ou, à défaut, le contexte et le client.
macro_rules! entered {
    ($state:expr, $ctx:expr) => {
        entered!($state, $ctx, false)
    };
    ($state:expr, $ctx:expr, reserve) => {
        entered!($state, $ctx, true)
    };
    ($state:expr, $ctx:expr, $reserve:expr) => {
        match enter(&$state, $ctx, $reserve).await? {
            Ok(entered) => entered,
            Err(back) => return Ok(back),
        }
    };
}

// ---------------------------------------------------------------------
// Bandeau du gardien et pages d'erreur
// ---------------------------------------------------------------------

/// Le bandeau du gardien, en haut de chaque page de l'outil.
pub struct Banner {
    /// `basculer` (98 %) ou `preparer` (95 %).
    pub level: String,
    pub text: String,
}

/// L'alerte du gardien, si le quota est lisible (en cache 60 secondes). Le
/// service injoignable n'ajoute rien : la page dit déjà pourquoi.
async fn banner(memoire: &Memoire) -> Option<Banner> {
    if memoire.est_locataire() {
        return None; // le quota est celui des comptes de l'atelier : réservé
    }
    let quota = memoire.quota().await.ok()?;
    banner_of(&quota.etat)
}

/// L'alerte d'un quota déjà lu, en bandeau : « Bascule maintenant vers le
/// compte école (perso : fenêtre de 5 h) ».
fn banner_of(quota: &QuotaEtat) -> Option<Banner> {
    let alert = quota.alerte.as_ref()?;
    let text = if alert.message.trim().is_empty() {
        match alert.vers.as_deref() {
            Some(to) if alert.niveau == NIVEAU_BASCULER => {
                format!("Bascule maintenant vers le compte {to}")
            }
            _ if alert.niveau == NIVEAU_BASCULER => "Bascule maintenant vers l'autre compte".into(),
            _ => "Prépare-toi à basculer".to_string(),
        }
    } else {
        alert.message.trim().to_string()
    };
    Some(Banner {
        level: alert.niveau.clone(),
        text: format!(
            "{text} ({} : {})",
            alert.compte,
            window_label(&alert.fenetre)
        ),
    })
}

/// « 5 h » ou « 7 jours ».
fn window_label(window: &str) -> &'static str {
    match window {
        super::modele::FENETRE_5H => "fenêtre de 5 h",
        _ => "fenêtre de 7 jours",
    }
}

#[derive(Template)]
#[template(path = "memoire/erreur.html")]
struct ErrorPage {
    shell: Shell,
    current: &'static str,
    banner: Option<Banner>,
    /// Vue d'un locataire : les onglets réservés à l'administrateur sont cachés.
    locataire: bool,
    message: String,
}

/// La page d'une erreur du service : « Mémoire injoignable », dans l'habillage
/// de l'outil. Le reste de dashu n'en sait rien.
async fn error_page(
    ctx: &Ctx,
    current: &'static str,
    error: &MemoireError,
    locataire: bool,
) -> AppResult<Response> {
    Ok(web::html(ErrorPage {
        shell: ctx.shell(TOOL).await?,
        current,
        banner: None,
        locataire,
        message: error.message(),
    }))
}

// ---------------------------------------------------------------------
// Mise en forme
// ---------------------------------------------------------------------

/// Une date ISO (`2026-12-08`) en « 8 déc. » ; le texte tel quel s'il n'en
/// est pas une.
fn iso_label(iso: &str) -> String {
    match NaiveDate::parse_from_str(iso.get(..10).unwrap_or(iso), "%Y-%m-%d") {
        Ok(date) => time::day_month_short(date),
        Err(_) => iso.to_string(),
    }
}

/// « 8 déc. 10:15 » pour un instant en secondes Unix.
fn stamp_label(ts: i64) -> String {
    format!(
        "{} {}",
        time::day_month_short(time::paris_date(ts)),
        time::hm(ts)
    )
}

/// « 12 min » ou « 1 h 05 », pour une durée en secondes.
pub(super) fn duration_label(seconds: i64) -> String {
    let seconds = seconds.max(0);
    match seconds {
        0..=59 => format!("{seconds} s"),
        60..=3599 => format!("{} min", seconds / 60),
        _ => format!("{} h {:02}", seconds / 3600, seconds % 3600 / 60),
    }
}

/// Un nombre avec une espace entre les milliers : « 12 345 ».
pub(super) fn thousands(n: i64) -> String {
    let digits = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

/// Un extrait de recherche : le texte échappé, avec les mots trouvés (entre
/// les caractères de contrôle 1 et 2 de FTS5) dans des `<mark>`.
fn snippet_html(snippet: &str) -> String {
    web::escape(snippet)
        .replace('\u{1}', "<mark>")
        .replace('\u{2}', "</mark>")
}

/// Une adresse avec sa recherche : les paires non vides, encodées.
fn href(path: &str, pairs: &[(&str, &str)]) -> String {
    let mut params = form_urlencoded::Serializer::new(String::new());
    for (key, value) in pairs.iter().filter(|(_, v)| !v.is_empty()) {
        params.append_pair(key, value);
    }
    let params = params.finish();
    if params.is_empty() {
        path.to_string()
    } else {
        format!("{path}?{params}")
    }
}

/// Une étiquette de filtre venue de l'adresse : courte, lettres (accents
/// compris), chiffres, `-`, `_`, `.` et espace. Sinon : pas de filtre.
fn label(value: Option<&str>) -> Option<String> {
    let value = value?.trim();
    let ok = !value.is_empty()
        && value.chars().count() <= 32
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' '));
    ok.then(|| value.to_string())
}

/// L'identifiant d'un run dans une adresse de dashu : son `/` encodé.
pub(super) fn run_href(id: &str) -> String {
    format!("/memoire/runs/{id}")
}

/// Un nom de fichier est une image qu'on montre (extension ; le type réel est
/// vérifié à la livraison).
fn is_image_name(name: &str) -> bool {
    name.rsplit('.')
        .next()
        .is_some_and(|ext| matches!(ext, "png" | "jpg" | "jpeg" | "webp"))
}

// ---------------------------------------------------------------------
// Notes : liste, recherche, filtres
// ---------------------------------------------------------------------

#[derive(Deserialize, Default)]
pub struct ListQuery {
    q: Option<String>,
    #[serde(rename = "type")]
    note_type: Option<String>,
    tag: Option<String>,
}

pub struct Chip {
    label: String,
    href: String,
    active: bool,
    count: Option<usize>,
}

pub struct NoteRow {
    slug: String,
    title: String,
    note_type: &'static str,
    description: String,
    snippet: Option<String>,
    tags: Vec<String>,
    pinned: bool,
    updated: String,
}

#[derive(Template)]
#[template(path = "memoire/liste.html")]
struct ListPage {
    shell: Shell,
    current: &'static str,
    banner: Option<Banner>,
    /// Vue d'un locataire : les onglets réservés à l'administrateur sont cachés.
    locataire: bool,
    q: String,
    note_type: Option<&'static str>,
    tag: Option<String>,
    type_chips: Vec<Chip>,
    tag_chips: Vec<Chip>,
    clear_href: String,
    filtered: bool,
    pinned: Vec<NoteRow>,
    notes: Vec<NoteRow>,
}

/// `GET /memoire` : les notes, avec recherche, filtres de type et de tag. Les
/// épinglées d'abord quand on ne cherche rien.
pub async fn list(
    ctx: Result<Ctx, Response>,
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> AppResult<Response> {
    let (ctx, memoire) = entered!(state, ctx);

    let q: String = query
        .q
        .as_deref()
        .unwrap_or("")
        .trim()
        .chars()
        .take(200)
        .collect();
    let note_type = query
        .note_type
        .as_deref()
        .and_then(|t| t.parse::<NoteType>().ok());
    let tag = label(query.tag.as_deref()).filter(|t| !t.contains(' '));

    let (notes, banner) = tokio::join!(
        memoire.notes(&q, note_type.map(NoteType::as_str), tag.as_deref()),
        banner(&memoire)
    );
    let notes = match notes {
        Ok(notes) => notes,
        Err(error) => return error_page(&ctx, "notes", &error, memoire.est_locataire()).await,
    };

    let here = |note_type: Option<&str>, tag: Option<&str>| {
        href(
            "/memoire",
            &[
                ("q", &q),
                ("type", note_type.unwrap_or("")),
                ("tag", tag.unwrap_or("")),
            ],
        )
    };
    let type_chips = NoteType::ALL
        .iter()
        .map(|t| Chip {
            label: t.as_str().to_string(),
            href: here(Some(t.as_str()), tag.as_deref()),
            active: note_type == Some(*t),
            count: None,
        })
        .collect();
    let mut tag_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for note in &notes {
        for t in &note.tags {
            *tag_counts.entry(t.as_str()).or_default() += 1;
        }
    }
    let tag_chips = tag_counts
        .into_iter()
        .map(|(name, count)| Chip {
            label: format!("#{name}"),
            href: here(note_type.map(NoteType::as_str), Some(name)),
            active: tag.as_deref() == Some(name),
            count: Some(count),
        })
        .collect();

    let rows = |only_pinned: bool| -> Vec<NoteRow> {
        notes
            .iter()
            // Une recherche garde l'ordre de pertinence du service.
            .filter(|n| q.is_empty() && n.pinned == only_pinned || !q.is_empty() && !only_pinned)
            .map(|n| NoteRow {
                slug: n.slug.clone(),
                title: n.title.clone(),
                note_type: n.note_type.as_str(),
                description: n.description.clone(),
                snippet: n
                    .snippet
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(snippet_html),
                tags: n.tags.clone(),
                pinned: n.pinned,
                updated: iso_label(&n.updated),
            })
            .collect()
    };

    Ok(web::html(ListPage {
        shell: ctx.shell(TOOL).await?,
        current: "notes",
        locataire: memoire.est_locataire(),
        banner,
        filtered: !q.is_empty() || note_type.is_some() || tag.is_some(),
        clear_href: "/memoire".to_string(),
        type_chips,
        tag_chips,
        pinned: rows(true),
        notes: rows(false),
        note_type: note_type.map(NoteType::as_str),
        tag,
        q,
    }))
}

// ---------------------------------------------------------------------
// Une note
// ---------------------------------------------------------------------

pub struct LinkRow {
    slug: String,
    title: String,
    exists: bool,
}

#[derive(Template)]
#[template(path = "memoire/note.html")]
struct NotePage {
    shell: Shell,
    current: &'static str,
    banner: Option<Banner>,
    /// Vue d'un locataire : les onglets réservés à l'administrateur sont cachés.
    locataire: bool,
    slug: String,
    title: String,
    note_type: &'static str,
    description: String,
    tags: Vec<String>,
    pinned: bool,
    updated: String,
    revision: String,
    html: String,
    links: Vec<LinkRow>,
    backlinks: Vec<LinkRow>,
}

/// `GET /memoire/n/{slug}` : la note rendue (liens `[[…]]` cliquables, les
/// manquants marqués), ses liens sortants et ses rétroliens.
pub async fn note(
    ctx: Result<Ctx, Response>,
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> AppResult<Response> {
    let (ctx, memoire) = entered!(state, ctx);
    let (note, banner) = tokio::join!(memoire.note(&slug), banner(&memoire));
    let note = match note {
        Ok(note) => note,
        Err(MemoireError::NotFound) => return Err(AppError::NotFound),
        Err(error) => return error_page(&ctx, "notes", &error, memoire.est_locataire()).await,
    };

    // Le corps est déjà sans en-tête ; par prudence, un en-tête resté devant
    // n'est pas affiché comme du texte.
    let body = match Frontmatter::parse(&note.body_md) {
        Ok((_, body)) => body,
        Err(_) => note.body_md.as_str(),
    };
    let missing: BTreeSet<&str> = note
        .liens
        .iter()
        .filter(|l| !l.existe)
        .map(|l| l.slug.as_str())
        .collect();
    let html = markdown::render_wiki_with(body, NOTE_BASE, |slug| !missing.contains(slug));

    let resume = &note.resume;
    Ok(web::html(NotePage {
        shell: ctx.shell(TOOL).await?,
        current: "notes",
        locataire: memoire.est_locataire(),
        banner,
        slug: resume.slug.clone(),
        title: resume.title.clone(),
        note_type: resume.note_type.as_str(),
        description: resume.description.clone(),
        tags: resume.tags.clone(),
        pinned: resume.pinned,
        updated: iso_label(&resume.updated),
        revision: note.revision.clone(),
        html,
        links: note
            .liens
            .iter()
            .map(|l| LinkRow {
                slug: l.slug.clone(),
                title: l.title.clone().unwrap_or_else(|| l.slug.clone()),
                exists: l.existe,
            })
            .collect(),
        backlinks: note
            .retroliens
            .iter()
            .map(|l| LinkRow {
                slug: l.slug.clone(),
                title: l.title.clone(),
                exists: true,
            })
            .collect(),
    }))
}

// ---------------------------------------------------------------------
// Graphe
// ---------------------------------------------------------------------

#[derive(Template)]
#[template(path = "memoire/graphe.html")]
struct GraphPage {
    shell: Shell,
    current: &'static str,
    banner: Option<Banner>,
    /// Vue d'un locataire : les onglets réservés à l'administrateur sont cachés.
    locataire: bool,
    notes: usize,
    /// Liens distincts entre deux notes (voir `Graphe::nb_liens`).
    links: usize,
}

/// `GET /memoire/graphe` : la page du graphe. Le dessin est fait dans le
/// navigateur (`frontend/js/memoire.js`) avec les données de `graphe.json`.
pub async fn graph(
    ctx: Result<Ctx, Response>,
    State(state): State<AppState>,
) -> AppResult<Response> {
    let (ctx, memoire) = entered!(state, ctx);
    let (graph, banner) = tokio::join!(memoire.graphe(), banner(&memoire));
    let graph = match graph {
        Ok(graph) => graph,
        Err(error) => return error_page(&ctx, "graphe", &error, memoire.est_locataire()).await,
    };
    Ok(web::html(GraphPage {
        shell: ctx.shell(TOOL).await?,
        current: "graphe",
        locataire: memoire.est_locataire(),
        banner,
        notes: graph.noeuds.len(),
        links: graph.nb_liens(),
    }))
}

/// `GET /memoire/graphe.json` : le graphe, tel que le service le donne, pour
/// le canvas. Même origine : la CSP (`connect-src 'self'`) n'a pas à changer.
pub async fn graph_json(
    ctx: Result<Ctx, Response>,
    State(state): State<AppState>,
) -> AppResult<Response> {
    let (_ctx, memoire) = entered!(state, ctx);
    Ok(match memoire.graphe().await {
        Ok(graph) => Json(graph).into_response(),
        Err(error) => {
            let status = match error {
                MemoireError::NotFound => StatusCode::NOT_FOUND,
                _ => StatusCode::BAD_GATEWAY,
            };
            (status, Json(json!({ "erreur": error.message() }))).into_response()
        }
    })
}

// ---------------------------------------------------------------------
// Runs
// ---------------------------------------------------------------------

#[derive(Deserialize, Default)]
pub struct RunsQuery {
    compte: Option<String>,
    statut: Option<String>,
    /// Secondes Unix, texte : une valeur mal formée est ignorée, pas refusée.
    avant: Option<String>,
}

pub struct RunRow {
    href: String,
    title: String,
    account: String,
    agent: String,
    model: String,
    effort: String,
    status: String,
    ok: bool,
    started: String,
    duration: Option<String>,
    tools: i64,
    tokens: String,
    /// Coût estimé, quand l'usage du run est connu (voir `run_cost`).
    cost: Option<String>,
}

#[derive(Template)]
#[template(path = "memoire/runs.html")]
struct RunsPage {
    shell: Shell,
    current: &'static str,
    banner: Option<Banner>,
    /// Vue d'un locataire : les onglets réservés à l'administrateur sont cachés.
    locataire: bool,
    account_chips: Vec<Chip>,
    status_chips: Vec<Chip>,
    filtered: bool,
    runs: Vec<RunRow>,
    /// Un coût est affiché : l'étiquette « valeur estimée » l'accompagne.
    prices: bool,
    /// Le lien « Plus anciens », quand la page est pleine.
    older: Option<String>,
}

/// L'instant `avant` de l'adresse : un entier strictement positif, sinon rien.
fn before(value: Option<&str>) -> Option<i64> {
    value?.parse().ok().filter(|&t| t > 0)
}

/// `GET /memoire/runs` : les runs, filtrables par compte et par statut.
pub async fn runs(
    ctx: Result<Ctx, Response>,
    State(state): State<AppState>,
    Query(query): Query<RunsQuery>,
) -> AppResult<Response> {
    let (ctx, memoire) = entered!(state, ctx, reserve);
    let account = label(query.compte.as_deref());
    let status = label(query.statut.as_deref()).filter(|s| !s.contains(' '));
    let filters = RunFilters {
        compte: account.as_deref(),
        statut: status.as_deref(),
        avant: before(query.avant.as_deref()),
    };

    let (runs, quota) = tokio::join!(memoire.runs(&filters), memoire.quota());
    let runs = match runs {
        Ok(runs) => runs,
        Err(error) => return error_page(&ctx, "historique-runs", &error, false).await,
    };
    let banner = quota.as_ref().ok().and_then(|q| banner_of(&q.etat));

    // Les comptes connus du quota, et ceux des runs montrés ; les statuts
    // habituels, et ceux des runs montrés.
    let mut accounts: BTreeSet<String> = runs.iter().map(|r| r.compte.clone()).collect();
    if let Ok(quota) = &quota {
        accounts.extend(quota.etat.comptes.iter().map(|c| c.compte.clone()));
    }
    accounts.extend(account.clone());
    let mut statuses: BTreeSet<String> = ["ok", "echec"].map(String::from).into();
    statuses.extend(runs.iter().map(|r| r.statut.clone()));
    statuses.extend(status.clone());
    accounts.retain(|a| !a.is_empty());
    statuses.retain(|s| !s.is_empty());

    let here = |account: Option<&str>, status: Option<&str>| {
        href(
            "/memoire/runs",
            &[
                ("compte", account.unwrap_or("")),
                ("statut", status.unwrap_or("")),
            ],
        )
    };
    let account_chips = accounts
        .iter()
        .map(|a| Chip {
            label: a.clone(),
            href: here(Some(a), status.as_deref()),
            active: account.as_deref() == Some(a.as_str()),
            count: None,
        })
        .collect();
    let status_chips = statuses
        .iter()
        .map(|s| Chip {
            label: s.clone(),
            href: here(account.as_deref(), Some(s)),
            active: status.as_deref() == Some(s.as_str()),
            count: None,
        })
        .collect();

    let rows: Vec<RunRow> = runs
        .iter()
        .map(|r| RunRow {
            href: run_href(&r.id),
            title: if r.titre.trim().is_empty() {
                r.id.clone()
            } else {
                r.titre.clone()
            },
            account: r.compte.clone(),
            agent: r.agent_type.clone(),
            model: r.modele.clone(),
            effort: r.effort.clone(),
            ok: r.statut == "ok",
            status: r.statut.clone(),
            started: stamp_label(r.debut),
            duration: r.fin.map(|fin| duration_label(fin - r.debut)),
            tools: r.outils,
            tokens: thousands(r.tokens),
            cost: run_cost(r),
        })
        .collect();

    // Page pleine : il y en a peut-être d'autres, après le plus ancien montré.
    let older = runs
        .last()
        .filter(|_| runs.len() >= super::runs::PAGE as usize)
        .map(|last| {
            href(
                "/memoire/runs",
                &[
                    ("compte", account.as_deref().unwrap_or("")),
                    ("statut", status.as_deref().unwrap_or("")),
                    ("avant", &last.debut.to_string()),
                ],
            )
        });
    Ok(web::html(RunsPage {
        shell: ctx.shell(TOOL).await?,
        current: "historique-runs",
        locataire: false,
        banner,
        filtered: account.is_some() || status.is_some(),
        account_chips,
        status_chips,
        prices: rows.iter().any(|r| r.cost.is_some()),
        runs: rows,
        older,
    }))
}

#[derive(Template)]
#[template(path = "memoire/historique.html")]
struct HistoryPage {
    shell: Shell,
    current: &'static str,
    banner: Option<Banner>,
    /// Vue d'un locataire : les onglets réservés à l'administrateur sont cachés.
    locataire: bool,
    vue: historique::Vue,
    courbes: historique::Courbes,
    periodes: Vec<Chip>,
    comptes: Vec<Chip>,
}

#[derive(Deserialize, Default)]
pub struct HistoryQuery {
    /// `7`, `30` ou `90` ; autre chose : 30.
    periode: Option<String>,
    /// Un compte connu ; autre chose : tous.
    compte: Option<String>,
}

/// `GET /memoire/historique` : la vue d'ensemble de l'usage des sous-agents,
/// en chiffres et en graphiques SVG (`historique.rs`). Un service d'avant
/// l'historique (404 sur `/api/historique`) le dit au lieu d'échouer.
pub async fn historique(
    ctx: Result<Ctx, Response>,
    State(state): State<AppState>,
    Query(query): Query<HistoryQuery>,
) -> AppResult<Response> {
    let (ctx, memoire) = entered!(state, ctx, reserve);
    let periode = query
        .periode
        .as_deref()
        .and_then(historique::Periode::parse)
        .unwrap_or_default();
    let now = time::now();
    let (since, until) = historique::fenetre(periode, now);
    let (stats, quota, points) = tokio::join!(
        memoire.statistiques(since, until),
        memoire.quota(),
        memoire.quota_historique(since, until)
    );
    let banner = quota.as_ref().ok().and_then(|q| banner_of(&q.etat));
    let stats = match stats {
        Ok(stats) => stats,
        Err(MemoireError::NotFound) => {
            return Ok(web::html(ErrorPage {
                shell: ctx.shell(TOOL).await?,
                current: "historique",
                banner,
                locataire: false,
                message: "Statistiques indisponibles : service mémoire à mettre à jour.".into(),
            }));
        }
        Err(error) => return error_page(&ctx, "historique", &error, false).await,
    };

    // Les comptes connus : ceux du quota et ceux des chiffres reçus.
    let mut accounts: BTreeSet<String> = stats
        .historique
        .lignes
        .iter()
        .map(|l| l.compte.clone())
        .chain(stats.runs.iter().map(|r| r.compte.clone()))
        .collect();
    if let Ok(quota) = &quota {
        accounts.extend(quota.etat.comptes.iter().map(|c| c.compte.clone()));
    }
    accounts.retain(|a| !a.is_empty());
    let account = label(query.compte.as_deref()).filter(|a| accounts.contains(a));

    let here = |periode: historique::Periode, account: Option<&str>| {
        let key = if periode == historique::Periode::default() {
            ""
        } else {
            periode.cle()
        };
        href(
            "/memoire/historique",
            &[("periode", key), ("compte", account.unwrap_or(""))],
        )
    };
    let periodes = historique::Periode::TOUTES
        .iter()
        .map(|p| Chip {
            label: format!("{} j", p.cle()),
            href: here(*p, account.as_deref()),
            active: *p == periode,
            count: None,
        })
        .collect();
    let mut comptes = vec![Chip {
        label: "Tous".into(),
        href: here(periode, None),
        active: account.is_none(),
        count: None,
    }];
    comptes.extend(accounts.iter().map(|a| Chip {
        label: a.clone(),
        href: here(periode, Some(a)),
        active: account.as_deref() == Some(a.as_str()),
        count: None,
    }));
    let courbes = match points {
        Ok(h) => historique::Courbes::Disponibles {
            comptes: historique::courbes_quota(&h.points, since, until, account.as_deref()),
            tronque: h.tronque,
        },
        Err(MemoireError::NotFound) => historique::Courbes::ServiceAncien,
        Err(_) => historique::Courbes::Indisponibles,
    };
    Ok(web::html(HistoryPage {
        shell: ctx.shell(TOOL).await?,
        current: "historique",
        locataire: false,
        banner,
        courbes,
        vue: historique::construire(
            &stats,
            periode,
            account.as_deref(),
            now,
            crate::config::TARIFS_MEMOIRE,
        ),
        periodes,
        comptes,
    }))
}

pub struct Shot {
    name: String,
    src: String,
}

#[derive(Template)]
#[template(path = "memoire/run.html")]
struct RunPage {
    shell: Shell,
    current: &'static str,
    banner: Option<Banner>,
    /// Vue d'un locataire : les onglets réservés à l'administrateur sont cachés.
    locataire: bool,
    title: String,
    account: String,
    agent: String,
    model: String,
    effort: String,
    status: String,
    ok: bool,
    started: String,
    ended: Option<String>,
    duration: Option<String>,
    tools: i64,
    tokens: String,
    cost: Option<String>,
    report_html: String,
    shots: Vec<Shot>,
}

/// Le coût estimé d'un run, dit en « 0,12 $ » ou « sans tarif » (modèle
/// inconnu) ; rien tant que son usage n'est pas calculé.
fn run_cost(run: &super::modele::RunResume) -> Option<String> {
    let usage = run.usage.as_ref().filter(|u| u.messages > 0)?;
    Some(
        prix::cout_run(
            crate::config::TARIFS_MEMOIRE,
            &run.modele,
            usage,
            &run.usage_modeles,
        )
        .map_or("sans tarif".into(), historique::argent),
    )
}

/// `GET /memoire/runs/{jour}/{nom}` : le rapport final d'un run et ses
/// captures. L'identifiant du run est `AAAA-MM-JJ/HHMMSS-agent`.
pub async fn run(
    ctx: Result<Ctx, Response>,
    State(state): State<AppState>,
    Path((day, name)): Path<(String, String)>,
) -> AppResult<Response> {
    let (ctx, memoire) = entered!(state, ctx, reserve);
    let id = format!("{day}/{name}");
    let (run, banner) = tokio::join!(memoire.run(&id), banner(&memoire));
    let run = match run {
        Ok(run) => run,
        Err(MemoireError::NotFound) => return Err(AppError::NotFound),
        Err(error) => return error_page(&ctx, "historique-runs", &error, false).await,
    };

    let resume = &run.resume;
    let base = run_href(&resume.id);
    let shots = run
        .fichiers
        .iter()
        .filter(|name| is_image_name(name) && client::valid_file_name(name))
        .map(|name| Shot {
            name: name.clone(),
            src: format!("{base}/fichiers/{name}"),
        })
        .collect();
    Ok(web::html(RunPage {
        shell: ctx.shell(TOOL).await?,
        current: "historique-runs",
        locataire: false,
        banner,
        title: if resume.titre.trim().is_empty() {
            resume.id.clone()
        } else {
            resume.titre.clone()
        },
        account: resume.compte.clone(),
        agent: resume.agent_type.clone(),
        model: resume.modele.clone(),
        effort: resume.effort.clone(),
        ok: resume.statut == "ok",
        status: resume.statut.clone(),
        started: stamp_label(resume.debut),
        ended: resume.fin.map(stamp_label),
        duration: resume.fin.map(|fin| duration_label(fin - resume.debut)),
        tools: resume.outils,
        tokens: thousands(resume.tokens),
        cost: run_cost(resume),
        // Le rapport est le texte d'un agent : même nettoyage que les notes.
        report_html: markdown::render_run(&run.rapport_md),
        shots,
    }))
}

/// Les types d'image qu'on relaie, et le début de leur contenu.
fn image_type(content_type: &str, bytes: &[u8]) -> Option<&'static str> {
    let kind = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match kind.as_str() {
        "image/png" if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => Some("image/png"),
        "image/jpeg" | "image/jpg" if bytes.starts_with(b"\xff\xd8\xff") => Some("image/jpeg"),
        "image/webp" if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" => {
            Some("image/webp")
        }
        _ => None,
    }
}

/// `GET /memoire/runs/{jour}/{nom}/fichiers/{fichier}` : une capture d'écran,
/// relayée.
/// Seuls PNG, JPEG et WebP passent (type annoncé et contenu vérifiés) : jamais
/// du HTML. Servie en pièce jointe, isolée (`sandbox`) et sans reniflage de
/// type (`nosniff`), comme les fichiers de dashu.
pub async fn run_file(
    ctx: Result<Ctx, Response>,
    State(state): State<AppState>,
    Path((day, run, name)): Path<(String, String, String)>,
) -> AppResult<Response> {
    let (_ctx, memoire) = entered!(state, ctx, reserve);
    // Seules les captures sont relayées : tout autre nom (rapport,
    // transcription) est refusé ici, sans appeler le service.
    if !crate::memoire::client::image_name(&name) {
        return Err(AppError::NotFound);
    }
    let id = format!("{day}/{run}");
    let file = match memoire.run_file(&id, &name).await {
        Ok(file) => file,
        Err(MemoireError::NotFound) => return Err(AppError::NotFound),
        Err(MemoireError::Unreachable) => {
            return Err(AppError::Unavailable(MemoireError::Unreachable.message()));
        }
        Err(error) => return Err(AppError::Unavailable(error.message())),
    };
    let Some(content_type) = image_type(&file.content_type, &file.bytes) else {
        // Une transcription, un fichier de type inattendu : pas relayé.
        return Err(AppError::NotFound);
    };
    let mut response = Body::from(file.bytes).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(header::CONTENT_DISPOSITION, crate::files::attachment(&name));
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(crate::files::FILE_CSP),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    Ok(response)
}

// ---------------------------------------------------------------------
// Quota
// ---------------------------------------------------------------------

/// Une fenêtre (5 h ou 7 jours) d'un compte, prête à afficher.
pub struct WindowView {
    /// Pourcentage arrondi, de 0 à 100 (0 si la fenêtre est remise à zéro).
    percent: u32,
    /// Part écoulée de la fenêtre de 7 jours, si on la connaît.
    pace: Option<u32>,
    /// « en avance de 12 points », « au rythme », « en retard de 4 points ».
    gap: Option<String>,
    /// `alerte` (95 % ou plus), sinon vide : la couleur de la barre.
    level: &'static str,
    /// « remise à zéro 12 déc. 10:15 », ou « remise à zéro passée » pour une
    /// fenêtre périmée.
    reset: String,
    /// « relevé il y a 2 h 05 » : l'âge du relevé, pour ne pas croire frais
    /// un chiffre qui ne l'est pas.
    age: String,
    /// Relevé périmé : la date de remise à zéro est passée, le compte compte
    /// pour 0 %.
    stale: bool,
}

pub struct AccountView {
    name: String,
    five: Option<WindowView>,
    seven: Option<WindowView>,
    /// Le compte que le gardien conseille.
    advised: bool,
}

pub struct TotalView {
    five_percent: u32,
    seven_percent: u32,
    seven_pace: u32,
    gap: String,
}

pub struct QuotaView {
    accounts: Vec<AccountView>,
    total: Option<TotalView>,
    /// « Utilise le compte école pour garder les deux au même rythme. »
    advice: Option<String>,
}

/// Part en retard (+) ou en avance (−) sur le rythme, en points.
fn gap_label(percent: f64, pace: f64) -> String {
    let diff = (percent - pace).round() as i64;
    match diff {
        0 => "au rythme".into(),
        d if d > 0 => format!("en avance de {d} point{}", if d > 1 { "s" } else { "" }),
        d => format!("en retard de {} point{}", -d, if d < -1 { "s" } else { "" }),
    }
}

/// Une fenêtre telle que le gardien la lit : une remise à zéro passée compte
/// pour 0 %.
fn window_view(window: &Fenetre, secs: i64, with_pace: bool, now: i64) -> WindowView {
    // Lecture commune (`lire_fenetre`) : remise à zéro passée reportée.
    let lue = lire_fenetre(window.pourcentage, window.resets_at, now, secs);
    let stale = lue.reportee;
    let percent = lue.pourcentage.clamp(0.0, 100.0);
    let pace = with_pace.then(|| {
        // Un rythme déjà calculé par le service vaut pour une fenêtre à jour ;
        // pour une fenêtre reportée ici, on recalcule.
        if stale {
            lue.rythme
        } else {
            window.rythme.unwrap_or(lue.rythme)
        }
        .clamp(0.0, 100.0)
    });
    WindowView {
        percent: percent.round() as u32,
        pace: pace.map(|p| p.round() as u32),
        gap: pace.map(|p| gap_label(percent, p)),
        level: if percent >= QUOTA_ALERTE {
            "alerte"
        } else {
            ""
        },
        reset: if stale {
            "remise à zéro passée, pas de nouveau relevé".into()
        } else {
            format!("remise à zéro {}", stamp_label(lue.resets_at))
        },
        age: format!("relevé il y a {}", duration_label(now - window.releve_at)),
        stale,
    }
}

/// Le pourcentage effectif d'une fenêtre, pour comparer les comptes.
fn effective(window: &Option<Fenetre>, secs: i64, now: i64) -> Option<f64> {
    window.as_ref().map(|w| {
        lire_fenetre(w.pourcentage, w.resets_at, now, secs)
            .pourcentage
            .clamp(0.0, 100.0)
    })
}

/// Le compte conseillé hors alerte : celui qui a le plus de retard sur son
/// rythme, parmi les comptes sous 95 % (SPEC, « Le gardien »).
fn advised_account(accounts: &[QuotaCompte], now: i64) -> Option<String> {
    accounts
        .iter()
        .filter(|a| {
            [
                effective(&a.five_hour, FENETRE_5H_SECS, now),
                effective(&a.seven_day, FENETRE_7J_SECS, now),
            ]
            .into_iter()
            .flatten()
            .all(|p| p < QUOTA_ALERTE)
        })
        .filter_map(|a| {
            let window = a.seven_day.as_ref()?;
            let lue = lire_fenetre(window.pourcentage, window.resets_at, now, FENETRE_7J_SECS);
            Some((a.compte.clone(), lue.rythme - lue.pourcentage))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(name, _)| name)
}

/// Ce que la page « Quota » montre, à l'instant `now`. Le rythme cumulé et
/// le compte conseillé viennent du service quand il les envoie (une seule
/// source de vérité, `memoire::quota`) ; le calcul d'ici ne sert que si le
/// service ne les envoie pas (service plus ancien).
fn quota_view(verdict: &Verdict, now: i64) -> QuotaView {
    let quota = &verdict.etat;
    let du_service = verdict.cumul.is_some() || verdict.conseille.is_some();
    let advised = if du_service {
        verdict.conseille.clone()
    } else {
        advised_account(&quota.comptes, now)
    };
    let accounts: Vec<AccountView> = quota
        .comptes
        .iter()
        .map(|a| AccountView {
            name: a.compte.clone(),
            five: a
                .five_hour
                .as_ref()
                .map(|w| window_view(w, FENETRE_5H_SECS, false, now)),
            seven: a
                .seven_day
                .as_ref()
                .map(|w| window_view(w, FENETRE_7J_SECS, true, now)),
            advised: advised.as_deref() == Some(a.compte.as_str()),
        })
        .collect();

    // Cumulé : moyenne des pourcentages contre moyenne des parts écoulées.
    let mean = |values: Vec<f64>| {
        (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
    };
    let five = mean(
        quota
            .comptes
            .iter()
            .filter_map(|a| effective(&a.five_hour, FENETRE_5H_SECS, now))
            .collect(),
    );
    let seven = mean(
        quota
            .comptes
            .iter()
            .filter_map(|a| effective(&a.seven_day, FENETRE_7J_SECS, now))
            .collect(),
    );
    let pace = mean(
        quota
            .comptes
            .iter()
            .filter_map(|a| a.seven_day.as_ref())
            .map(|w| {
                let lue = lire_fenetre(w.pourcentage, w.resets_at, now, FENETRE_7J_SECS);
                if lue.reportee {
                    lue.rythme
                } else {
                    w.rythme.unwrap_or(lue.rythme)
                }
            })
            .collect(),
    );
    let (seven, pace) = match &verdict.cumul {
        Some(cumul) => (Some(cumul.pourcentage), Some(cumul.rythme)),
        None => (seven, pace),
    };
    let total = match (seven, pace) {
        (Some(seven), Some(pace)) => Some(TotalView {
            five_percent: five.unwrap_or(0.0).round() as u32,
            seven_percent: seven.round() as u32,
            seven_pace: pace.round() as u32,
            gap: gap_label(seven, pace),
        }),
        _ => None,
    };

    let advice = match (&quota.alerte, advised) {
        (None, Some(name)) if quota.comptes.len() > 1 => Some(format!(
            "Compte conseillé : {name}, pour garder les deux comptes au même rythme."
        )),
        _ => None,
    };
    QuotaView {
        accounts,
        total,
        advice,
    }
}

#[derive(Template)]
#[template(path = "memoire/quota.html")]
struct QuotaPage {
    shell: Shell,
    current: &'static str,
    banner: Option<Banner>,
    /// Vue d'un locataire : les onglets réservés à l'administrateur sont cachés.
    locataire: bool,
    view: QuotaView,
    /// Les boutons « Passer à compteX » : administrateur seulement.
    admin: bool,
}

/// `GET /memoire/quota` : le quota par compte et cumulé, le rythme, et le
/// compte conseillé.
pub async fn quota(
    ctx: Result<Ctx, Response>,
    State(state): State<AppState>,
) -> AppResult<Response> {
    let (ctx, memoire) = entered!(state, ctx, reserve);
    let quota = match memoire.quota().await {
        Ok(quota) => quota,
        Err(error) => return error_page(&ctx, "quota", &error, false).await,
    };
    Ok(web::html(QuotaPage {
        shell: ctx.shell(TOOL).await?,
        current: "quota",
        locataire: false,
        banner: banner_of(&quota.etat),
        view: quota_view(&quota, time::now()),
        admin: is_admin(&state.db, ctx.user.id).await?,
    }))
}

// ---------------------------------------------------------------------
// Bascule entre les comptes de l'atelier
// ---------------------------------------------------------------------

#[derive(Template)]
#[template(path = "memoire/bascule.html")]
struct BasculePage {
    shell: Shell,
    current: &'static str,
    banner: Option<Banner>,
    /// Vue d'un locataire : les onglets réservés à l'administrateur sont cachés.
    locataire: bool,
    vers: String,
}

#[derive(Deserialize)]
pub struct BasculeForm {
    #[serde(default)]
    vers: String,
}

/// L'outil, un administrateur et un compte connu ; sinon 404. Session web
/// seulement : l'extracteur `Ctx` ne lit que le cookie de session, jamais un
/// jeton Bearer (API, MCP, Hermès).
async fn admin_seulement(state: &AppState, ctx: &Ctx, vers: &str) -> AppResult<()> {
    if is_admin(&state.db, ctx.user.id).await? && bascule::compte_valide(vers) {
        Ok(())
    } else {
        Err(AppError::NotFound)
    }
}

/// `GET /memoire/bascule?vers=compteX` : la confirmation (rien ne part
/// sans ce second clic).
pub async fn bascule_page(
    ctx: Result<Ctx, Response>,
    State(state): State<AppState>,
    Query(form): Query<BasculeForm>,
) -> AppResult<Response> {
    let (ctx, memoire) = entered!(state, ctx, reserve);
    admin_seulement(&state, &ctx, &form.vers).await?;
    Ok(web::html(BasculePage {
        shell: ctx.shell(TOOL).await?,
        current: "quota",
        locataire: false,
        banner: banner(&memoire).await,
        vers: form.vers,
    }))
}

/// `POST /memoire/bascule` : range le souhait (compte et date), dans les
/// plafonds ; l'agent de l'hôte le lit dans les 30 secondes.
pub async fn basculer(
    ctx: Result<Ctx, Response>,
    State(state): State<AppState>,
    Form(form): Form<BasculeForm>,
) -> AppResult<Response> {
    let (ctx, _) = entered!(state, ctx, reserve);
    admin_seulement(&state, &ctx, &form.vers).await?;
    match bascule::demander(&state.db, &form.vers, time::now()).await? {
        bascule::Demande::Deposee => {
            ctx.flash_ok(format!(
                "Bascule vers {} demandée : une notification dira le résultat dans la minute.",
                form.vers
            ))
            .await?
        }
        bascule::Demande::TropTot => {
            ctx.flash_error("Bascule refusée : une seule toutes les 10 minutes.")
                .await?
        }
        bascule::Demande::Plafond => {
            ctx.flash_error("Bascule refusée : 6 bascules en 24 heures, plafond atteint.")
                .await?
        }
    }
    Ok(web::see_other("/memoire/quota"))
}

// ---------------------------------------------------------------------
// Vault
// ---------------------------------------------------------------------

/// `GET /memoire/vault.zip` : le vault entier, relayé en pièce jointe.
pub async fn vault_zip(
    ctx: Result<Ctx, Response>,
    State(state): State<AppState>,
) -> AppResult<Response> {
    let (_ctx, memoire) = entered!(state, ctx);
    let flux = memoire
        .vault_zip()
        .await
        .map_err(|error| AppError::Unavailable(error.message()))?;
    // Relayé au fil de l'eau : le zip ne passe jamais en entier par la mémoire.
    let mut response = Body::from_stream(tokio_util::io::ReaderStream::new(flux)).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        crate::files::attachment("memoire-vault.zip"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(crate::files::FILE_CSP),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memoire::modele::{Alerte, rythme};
    use crate::memoire::quota::RythmeCumule;

    const NOW: i64 = 1_800_000_000;

    fn window(percent: f64, resets_in: i64, secs: i64) -> Fenetre {
        Fenetre {
            pourcentage: percent,
            resets_at: NOW + resets_in,
            releve_at: NOW - 30,
            rythme: Some(rythme(percent, NOW + resets_in, NOW, secs)),
        }
    }

    fn account(name: &str, five: f64, seven: f64, seven_left: i64) -> QuotaCompte {
        QuotaCompte {
            compte: name.into(),
            five_hour: Some(window(five, 3600, FENETRE_5H_SECS)),
            seven_day: Some(window(seven, seven_left, FENETRE_7J_SECS)),
        }
    }

    #[test]
    fn ecart_de_rythme() {
        assert_eq!(gap_label(62.0, 50.0), "en avance de 12 points");
        assert_eq!(gap_label(51.0, 50.0), "en avance de 1 point");
        assert_eq!(gap_label(50.2, 50.0), "au rythme");
        assert_eq!(gap_label(38.0, 50.0), "en retard de 12 points");
    }

    #[test]
    fn quota_par_compte_et_cumule() {
        // Mi-fenêtre : rythme de 50 %.
        let half = FENETRE_7J_SECS / 2;
        let quota = Verdict {
            etat: QuotaEtat {
                comptes: vec![
                    account("perso", 40.0, 62.0, half),
                    account("ecole", 10.0, 30.0, half),
                ],
                alerte: None,
            },
            ..Default::default()
        };
        let view = quota_view(&quota, NOW);
        let perso = &view.accounts[0];
        assert_eq!(perso.seven.as_ref().unwrap().percent, 62);
        assert_eq!(perso.seven.as_ref().unwrap().pace, Some(50));
        assert_eq!(
            perso.seven.as_ref().unwrap().gap.as_deref(),
            Some("en avance de 12 points")
        );
        // Cumulé : (62 + 30) / 2 = 46 contre un rythme de 50 : en retard de 4.
        let total = view.total.unwrap();
        assert_eq!((total.seven_percent, total.seven_pace), (46, 50));
        assert_eq!(total.gap, "en retard de 4 points");
        // Conseillé : celui qui a le plus de retard, ici « ecole ».
        assert!(view.accounts[1].advised && !view.accounts[0].advised);
        assert!(view.advice.unwrap().contains("ecole"));
    }

    #[test]
    fn le_service_a_le_dernier_mot_sur_le_cumul_et_le_conseil() {
        let half = FENETRE_7J_SECS / 2;
        let etat = QuotaEtat {
            comptes: vec![
                account("perso", 40.0, 62.0, half),
                account("ecole", 10.0, 30.0, half),
            ],
            alerte: None,
        };
        // Le calcul d'ici conseillerait « ecole » et trouverait 46 % ; le
        // service dit autre chose : c'est lui qui est affiché.
        let quota = Verdict {
            etat,
            cumul: Some(RythmeCumule {
                pourcentage: 70.0,
                rythme: 50.0,
                ecart: 20.0,
            }),
            conseille: Some("perso".into()),
        };
        let view = quota_view(&quota, NOW);
        let total = view.total.unwrap();
        assert_eq!((total.seven_percent, total.seven_pace), (70, 50));
        assert_eq!(total.gap, "en avance de 20 points");
        assert!(view.accounts[0].advised && !view.accounts[1].advised);
        assert!(view.advice.unwrap().contains("perso"));
    }

    #[test]
    fn fenetre_remise_a_zero_compte_pour_zero() {
        let half = FENETRE_7J_SECS / 2;
        let mut old = account("ecole", 99.0, 97.0, -10);
        old.five_hour = Some(window(99.0, -10, FENETRE_5H_SECS));
        let quota = Verdict {
            etat: QuotaEtat {
                comptes: vec![account("perso", 20.0, 40.0, half), old],
                alerte: None,
            },
            ..Default::default()
        };
        let view = quota_view(&quota, NOW);
        let ecole = &view.accounts[1];
        assert_eq!(ecole.seven.as_ref().unwrap().percent, 0);
        assert!(ecole.seven.as_ref().unwrap().stale);
        assert_eq!(ecole.seven.as_ref().unwrap().level, "");
        assert_eq!(ecole.five.as_ref().unwrap().percent, 0);
        // L'âge du relevé est visible, et la remise à zéro passée est dite.
        assert_eq!(ecole.seven.as_ref().unwrap().age, "relevé il y a 30 s");
        assert!(ecole.seven.as_ref().unwrap().reset.contains("passée"));
        let perso = &view.accounts[0];
        assert!(
            perso
                .seven
                .as_ref()
                .unwrap()
                .reset
                .starts_with("remise à zéro ")
        );
        assert!(!perso.seven.as_ref().unwrap().reset.contains("passée"));
    }

    #[test]
    fn pas_de_conseil_au_dela_de_95() {
        let half = FENETRE_7J_SECS / 2;
        let quota = Verdict {
            etat: QuotaEtat {
                comptes: vec![
                    account("perso", 96.0, 70.0, half),
                    account("ecole", 10.0, 20.0, half),
                ],
                alerte: Some(Alerte {
                    niveau: "preparer".into(),
                    compte: "perso".into(),
                    fenetre: "five_hour".into(),
                    vers: Some("ecole".into()),
                    message: "Prépare-toi à basculer".into(),
                }),
            },
            ..Default::default()
        };
        let view = quota_view(&quota, NOW);
        // « perso » dépasse 95 % : il n'est pas conseillé, et pendant une
        // alerte c'est le bandeau qui parle.
        assert!(!view.accounts[0].advised);
        assert!(view.advice.is_none());
        assert_eq!(view.accounts[0].five.as_ref().unwrap().level, "alerte");
    }

    #[test]
    fn images_relayees() {
        let png = b"\x89PNG\r\n\x1a\n....";
        assert_eq!(image_type("image/png", png), Some("image/png"));
        assert_eq!(image_type("image/png; charset=x", png), Some("image/png"));
        assert_eq!(
            image_type("image/jpeg", b"\xff\xd8\xff\xe0x"),
            Some("image/jpeg")
        );
        assert_eq!(
            image_type("image/webp", b"RIFF1234WEBPVP8 "),
            Some("image/webp")
        );
        // Du HTML annoncé comme une image, ou une image annoncée comme du HTML.
        assert_eq!(image_type("image/png", b"<html><script>"), None);
        assert_eq!(image_type("text/html", png), None);
        assert_eq!(image_type("image/svg+xml", b"<svg>"), None);
        assert_eq!(image_type("", png), None);
    }

    #[test]
    fn mise_en_forme() {
        assert_eq!(duration_label(42), "42 s");
        assert_eq!(duration_label(720), "12 min");
        assert_eq!(duration_label(3900), "1 h 05");
        assert_eq!(thousands(1234567), "1\u{202f}234\u{202f}567");
        assert_eq!(thousands(12), "12");
        assert_eq!(iso_label("2026-12-08"), "8 déc.");
        assert_eq!(iso_label("hier"), "hier");
        assert_eq!(
            run_href("2026-12-08/101500-agent"),
            "/memoire/runs/2026-12-08/101500-agent"
        );
        assert_eq!(
            snippet_html("a <b> \u{1}VLAN\u{2}"),
            "a &lt;b&gt; <mark>VLAN</mark>"
        );
        assert_eq!(label(Some("école")), Some("école".into()));
        assert_eq!(label(Some("a/b")), None);
        assert_eq!(label(Some("")), None);
        assert!(is_image_name("001.png") && !is_image_name("run.md"));
    }
}
