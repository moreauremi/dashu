//! L'outil « Mémoire » de dashu (SPEC, « Mémoire de Claude », étape 5) : les
//! pages qui montrent, en lecture seule, ce que le service de la mémoire
//! garde. Notes, graphe, runs, quota et zip du vault.
//!
//! Outil réservé, comme 1Life : il n'existe que pour les comptes autorisés
//! (`dashu tools grant <email> memoire`) et seulement si le service est réglé
//! (`MEMOIRE_URL` et `MEMOIRE_TOKEN`). Pour tout autre cas, sans session
//! comprise, toutes ses adresses répondent 404 comme une adresse qui
//! n'existe pas. Rien n'écrit dans la mémoire : le client n'envoie que des
//! `GET` au service (sauf « Supprimer ma mémoire », pour un locataire).
//!
//! Tout passe par le serveur de dashu ([`super::client`]) : le navigateur ne
//! parle jamais au service, ne voit jamais le jeton, et la CSP reste celle du
//! site (`connect-src 'self'`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use askama::Template;
use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::json;

use super::client::{self, Memoire, MemoireError, RunFilters};
use super::equipe;
use super::historique;
use super::locataire::{locataire_du_compte, supprimer_du_compte};
use super::modele::{
    FENETRE_5H_SECS, FENETRE_7J_SECS, Fenetre, Frontmatter, NIVEAU_PREPARER, Note, NoteType,
    QUOTA_ALERTE, QuotaEtat, RunResume, lire_fenetre,
};
use super::prix;
use super::quota::Verdict;
use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::notes::markdown;
use crate::registry;
use crate::settings::instance::is_admin;
use crate::time;
use crate::web::{self, AppError, AppResult};

/// Identifiant de l'outil dans le registre.
pub const TOOL: &str = "memoire";
/// Début des adresses des notes (les liens `[[slug]]` y mènent).
const NOTE_BASE: &str = "/memoire/n";

// ---------------------------------------------------------------------
// Accès à l'outil
// ---------------------------------------------------------------------

/// Le compte peut entrer : connecté, autorisé, et le service est réglé, sinon
/// 404 (pas la page de connexion, ni 403 : rien ne dit que l'outil existe).
/// Masqué dans l'espace actif : retour à l'accueil de l'espace, comme les
/// autres outils.
///
/// Un compte qui n'est pas administrateur n'a que son locataire : le client
/// rendu est le sien, et les pages réservées (`reserve`) répondent 404.
/// Sans `MEMOIRE_TOKEN_SERVICE` (mémoire non ouverte), il reçoit 404 aussi :
/// jamais `principal`, qui est la mémoire de l'administrateur.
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
    if !is_admin(&state.db, ctx.user.id).await? {
        if reserve || !memoire.ouverte() {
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
    /// `limite` (98 %) ou `preparer` (95 %).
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

/// L'alerte d'un quota déjà lu, en bandeau : « Limite proche : … (compte1 :
/// fenêtre de 5 h) ». Tout niveau autre que `preparer` est la limite (98 %).
fn banner_of(quota: &QuotaEtat) -> Option<Banner> {
    let alert = quota.alerte.as_ref()?;
    let preparer = alert.niveau == NIVEAU_PREPARER;
    let text = if !alert.message.trim().is_empty() {
        alert.message.trim().to_string()
    } else if preparer {
        "Prépare-toi".to_string()
    } else {
        "Limite proche".to_string()
    };
    Some(Banner {
        level: if preparer { "preparer" } else { "limite" }.into(),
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

/// Le corps d'une note en HTML : liens `[[…]]` cliquables, les manquants
/// marqués, nettoyé par ammonia. Le corps est déjà sans en-tête ; par
/// prudence, un en-tête resté devant n'est pas affiché comme du texte.
fn note_html(note: &Note) -> String {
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
    markdown::render_wiki_with(body, NOTE_BASE, |slug| !missing.contains(slug))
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

    let html = note_html(&note);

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
}

pub struct QuotaView {
    accounts: Vec<AccountView>,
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

/// Ce que la page « Quota » montre, à l'instant `now`.
fn quota_view(verdict: &Verdict, now: i64) -> QuotaView {
    let quota = &verdict.etat;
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
        })
        .collect();
    QuotaView { accounts }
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
}

#[derive(Template)]
#[template(path = "memoire/equipe.html")]
struct TeamPage {
    shell: Shell,
    current: &'static str,
    banner: Option<Banner>,
    /// Toujours faux : l'onglet est réservé à l'administrateur.
    locataire: bool,
    /// Les notes `equipe` et `erreurs` en HTML ; `None` : la note n'existe pas.
    equipe: Option<String>,
    erreurs: Option<String>,
    /// Nombre d'agents (cartes avec carnet).
    nombre: usize,
    agents: Vec<AgentCard>,
    /// Les bilans récents du manager (liens, aucune note rendue ici).
    bilans: Vec<BilanRow>,
}

/// La carte d'un agent : son carnet, sa dernière activité et sa dernière note.
/// La dernière carte, « Autres runs », n'a pas de carnet (`carnet` faux).
struct AgentCard {
    carnet: bool,
    href: String,
    title: String,
    /// « 17 déc. » ou « 17 déc. 09:40 » ; `None` : aucune activité vue.
    activity: Option<String>,
    last_note: Option<AgentNote>,
    /// Nombre de notes de travail.
    notes: usize,
    /// Nombre de runs vus, et les plus récents.
    runs_seen: usize,
    runs: Vec<AgentRun>,
}

/// Une ligne de run dans une carte (comme `runs.html`).
struct AgentRun {
    href: String,
    started: String,
    duration: Option<String>,
    tokens: String,
    ok: bool,
    status: String,
}

/// Runs montrés par carte.
const RUNS_PAR_CARTE: usize = 3;
/// Pages de runs lues (200 au plus). Raccourci : un agent actif la veille
/// peut paraître sans run ; à améliorer par un filtre côté service.
const PAGES_DE_RUNS: usize = 4;

/// Les runs les plus récents, `PAGES_DE_RUNS` pages à la suite.
async fn runs_recents(memoire: &Memoire) -> Result<Vec<RunResume>, MemoireError> {
    let mut all: Vec<RunResume> = Vec::new();
    for _ in 0..PAGES_DE_RUNS {
        let filters = RunFilters {
            compte: None,
            statut: None,
            avant: all.last().map(|r| r.debut),
        };
        let page = memoire.runs(&filters).await?;
        let pleine = page.len() >= super::runs::PAGE as usize;
        all.extend(page);
        if !pleine {
            break;
        }
    }
    Ok(all)
}

fn agent_runs(runs: &[&RunResume]) -> Vec<AgentRun> {
    runs.iter()
        .take(RUNS_PAR_CARTE)
        .map(|r| AgentRun {
            href: run_href(&r.id),
            started: stamp_label(r.debut),
            duration: r.fin.map(|fin| duration_label(fin - r.debut)),
            tokens: thousands(r.tokens),
            ok: r.statut == "ok",
            status: r.statut.clone(),
        })
        .collect()
}

struct BilanRow {
    href: String,
    title: String,
    description: String,
    updated: String,
}

struct AgentNote {
    href: String,
    title: String,
}

/// Une note en HTML, ou `None` si elle n'existe pas (état vide, pas une erreur).
async fn note_ou_vide(memoire: &Memoire, slug: &str) -> Result<Option<String>, MemoireError> {
    match memoire.note(slug).await {
        Ok(note) => Ok(Some(note_html(&note))),
        Err(MemoireError::NotFound) => Ok(None),
        Err(error) => Err(error),
    }
}

/// `GET /memoire/equipe` : l'équipe des agents de Claude. Lecture seule,
/// réservée à l'administrateur (404 pour tout autre, comme Runs et Quota) :
/// ces notes sont la mémoire `principal`.
pub async fn equipe(
    ctx: Result<Ctx, Response>,
    State(state): State<AppState>,
) -> AppResult<Response> {
    let (ctx, memoire) = entered!(state, ctx, reserve);
    let (equipe, erreurs, notes, runs, banner) = tokio::join!(
        note_ou_vide(&memoire, "equipe"),
        note_ou_vide(&memoire, "erreurs"),
        memoire.notes("", None, Some(equipe::TAG)),
        runs_recents(&memoire),
        banner(&memoire)
    );
    let (equipe, erreurs, notes, runs) = match (equipe, erreurs, notes, runs) {
        (Ok(equipe), Ok(erreurs), Ok(notes), Ok(runs)) => (equipe, erreurs, notes, runs),
        (Err(error), ..) | (_, Err(error), ..) | (_, _, Err(error), _) | (.., Err(error)) => {
            return error_page(&ctx, "equipe", &error, false).await;
        }
    };
    let rangees = equipe::carnets(&notes);
    let (runs_par_agent, autres) = equipe::ranger_runs(&rangees, &runs);
    let mut cartes: Vec<(Option<String>, AgentCard)> = rangees
        .iter()
        .zip(&runs_par_agent)
        .map(|(a, runs)| {
            let activite = equipe::plus_recente(
                a.derniere_activite(),
                runs.first().map(|r| r.debut), // du plus récent au plus ancien
            );
            let carte = AgentCard {
                carnet: true,
                href: format!("{NOTE_BASE}/{}", a.carnet.slug),
                title: a.carnet.title.clone(),
                activity: activite.as_ref().map(|act| match act.run {
                    Some(ts) => stamp_label(ts),
                    None => iso_label(&act.cle),
                }),
                last_note: a.derniere_note().map(|n| AgentNote {
                    href: format!("{NOTE_BASE}/{}", n.slug),
                    title: n.title.clone(),
                }),
                notes: a.travail.len(),
                runs_seen: runs.len(),
                runs: agent_runs(runs),
            };
            (activite.map(|act| act.cle), carte)
        })
        .collect();
    // Les plus récemment actifs d'abord, puis ceux sans activité vue, par titre.
    cartes.sort_by(|(ka, a), (kb, b)| kb.cmp(ka).then_with(|| a.title.cmp(&b.title)));
    let mut agents: Vec<AgentCard> = cartes.into_iter().map(|(_, carte)| carte).collect();
    let nombre = agents.len();
    if !autres.is_empty() {
        agents.push(AgentCard {
            carnet: false,
            href: String::new(),
            title: "Autres runs".into(),
            activity: None,
            last_note: None,
            notes: 0,
            runs_seen: autres.len(),
            runs: agent_runs(&autres),
        });
    }
    Ok(web::html(TeamPage {
        shell: ctx.shell(TOOL).await?,
        current: "equipe",
        banner,
        locataire: false,
        equipe,
        erreurs,
        nombre,
        agents,
        bilans: equipe::bilans(&notes)
            .into_iter()
            .map(|n| BilanRow {
                href: format!("{NOTE_BASE}/{}", n.slug),
                title: n.title.clone(),
                description: n.description.clone(),
                updated: iso_label(&n.updated),
            })
            .collect(),
    }))
}

/// `GET /memoire/quota` : le quota par compte et par fenêtre, et le rythme.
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
    }))
}

/// `POST /memoire/supprimer` : « Supprimer ma mémoire », pour un compte qui
/// n'est pas administrateur (404 sinon : `principal` ne se supprime pas).
pub async fn supprimer(
    ctx: Result<Ctx, Response>,
    State(state): State<AppState>,
) -> AppResult<Response> {
    let (ctx, memoire) = entered!(state, ctx);
    if !memoire.est_locataire() {
        return Err(AppError::NotFound);
    }
    // `memoire` est la vue du locataire ; la suppression part du client de base.
    let base = state.memoire.as_ref().ok_or(AppError::NotFound)?;
    supprimer_du_compte(&state, base, ctx.user.id).await?;
    ctx.flash_ok("Ta mémoire est supprimée. Elle repart vide à la prochaine ouverture.")
        .await?;
    Ok(web::see_other("/memoire"))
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
    use crate::memoire::modele::{Alerte, QuotaCompte, rythme};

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
    fn quota_par_fenetre_et_rythme() {
        // Mi-fenêtre : rythme de 50 %.
        let half = FENETRE_7J_SECS / 2;
        let quota = Verdict {
            etat: QuotaEtat {
                comptes: vec![account("compte1", 40.0, 62.0, half)],
                alerte: None,
            },
        };
        let view = quota_view(&quota, NOW);
        let compte = &view.accounts[0];
        assert_eq!(compte.seven.as_ref().unwrap().percent, 62);
        assert_eq!(compte.seven.as_ref().unwrap().pace, Some(50));
        assert_eq!(
            compte.seven.as_ref().unwrap().gap.as_deref(),
            Some("en avance de 12 points")
        );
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
    fn alerte_au_dela_de_95() {
        let half = FENETRE_7J_SECS / 2;
        let alerte = |niveau: &str| Alerte {
            niveau: niveau.into(),
            compte: "compte1".into(),
            fenetre: "five_hour".into(),
            message: String::new(),
        };
        let quota = Verdict {
            etat: QuotaEtat {
                comptes: vec![account("compte1", 96.0, 70.0, half)],
                alerte: Some(alerte("preparer")),
            },
        };
        let view = quota_view(&quota, NOW);
        assert_eq!(view.accounts[0].five.as_ref().unwrap().level, "alerte");
        let b = banner_of(&quota.etat).unwrap();
        assert_eq!(
            (b.level.as_str(), b.text.as_str()),
            ("preparer", "Prépare-toi (compte1 : fenêtre de 5 h)")
        );
        // Tout autre niveau (service plus ancien) : la limite.
        let ancien = QuotaEtat {
            comptes: vec![],
            alerte: Some(alerte("ancien")),
        };
        assert_eq!(banner_of(&ancien).unwrap().level, "limite");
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
