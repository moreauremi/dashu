//! Notes Markdown : liste, recherche plein texte, éditeur, tags.
//!
//! Toutes les requêtes filtrent sur les espaces accessibles à l'utilisateur
//! (vue `space_access` : les siens et ceux dont il est membre) : l'identifiant
//! d'une note dans l'URL ne suffit jamais à y accéder. La colonne `user_id`
//! d'une note garde son auteur.
//!
//! Les tags sont rangés par compte mais communs à l'affichage : deux tags de
//! même nom (un par compte) n'en font qu'un sur une note ou dans les pastilles.

pub mod cle;
pub mod export;
pub(crate) mod fusion;
pub mod historique;
pub mod live;
pub mod markdown;
pub mod modeles;

use std::collections::HashMap;

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::{Html, IntoResponse, Response};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::dashboard::jour::moment;
use crate::folders;
use crate::time;
use crate::verrou::{self, Element, Sorte};
use crate::web::{self, AppError, AppResult, escape, see_other};

pub(crate) const TITLE_MAX_CHARS: usize = 200;
const TAG_MAX_CHARS: usize = 40;
/// Marqueurs que SQLite place autour des mots trouvés ; remplacés par
/// `<mark>` après échappement du texte (voir `mark_matches`).
pub(crate) const MARK_OPEN: char = '\u{1}';
pub(crate) const MARK_CLOSE: char = '\u{2}';

// ---------------------------------------------------------------------
// Liste et recherche
// ---------------------------------------------------------------------

pub struct NoteItem {
    pub id: i64,
    /// Titre prêt à insérer (échappé, avec `<mark>` en cas de recherche).
    pub title_html: String,
    /// Extrait prêt à insérer (échappé, avec `<mark>` en cas de recherche).
    pub excerpt_html: String,
    pub updated: String,
    /// Nom de la note ([`nom`]), pour un gabarit qui échappe lui-même.
    pub(crate) plain: String,
}

/// L'auteur d'une note, tel que la page le montre : jamais son adresse.
pub struct Auteur {
    pub initials: String,
    pub name: String,
    pub color: String,
}

#[derive(sqlx::FromRow)]
pub(crate) struct AuteurRow {
    id: i64,
    first_name: Option<String>,
    last_name: Option<String>,
    username: Option<String>,
    avatar_color: Option<String>,
}

/// Les notes que d'autres membres ont écrites dans un espace partagé du
/// compte `reader` (seulement celles de `only`, s'il y en a). Une note de soi, ou d'un espace dont
/// on est seul, n'a pas d'auteur à montrer. Un auteur qui n'est plus membre
/// de l'espace n'est pas lu : « Compte supprimé ».
pub(crate) async fn auteurs(
    db: &SqlitePool,
    reader: i64,
    only: Option<&[i64]>,
) -> AppResult<HashMap<i64, Auteur>> {
    let rows: Vec<AuteurRow> = sqlx::query_as(
        "SELECT n.id, u.first_name, u.last_name, u.username, u.avatar_color
             FROM notes n
             LEFT JOIN space_access sa ON sa.space_id = n.space_id AND sa.user_id = n.user_id
             LEFT JOIN users u ON u.id = sa.user_id
             WHERE n.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
               AND n.user_id != ?1
               AND (SELECT COUNT(*) FROM space_access WHERE space_id = n.space_id) > 1
               AND (?2 IS NULL OR n.id IN (SELECT value FROM json_each(?2)))",
    )
    .bind(reader)
    .bind(only.map(|ids| serde_json::json!(ids).to_string()))
    .fetch_all(db)
    .await?;
    Ok(noms_des_auteurs(rows))
}

/// Ce que la page montre de chaque auteur lu (aussi pour les fichiers).
pub(crate) fn noms_des_auteurs(rows: Vec<AuteurRow>) -> HashMap<i64, Auteur> {
    rows.into_iter()
        .map(|row| {
            let AuteurRow {
                id,
                first_name: first,
                last_name: last,
                username,
                avatar_color: color,
            } = row;
            let (first, last) = (first.unwrap_or_default(), last.unwrap_or_default());
            let first_letter = |s: &str| s.trim().chars().next();
            let auteur = if color.is_none() {
                Auteur {
                    initials: "?".into(),
                    name: "Compte supprimé".into(),
                    color: String::new(),
                }
            } else {
                let name = match (first.trim(), &username) {
                    ("", Some(u)) => format!("@{u}"),
                    ("", None) => "Membre".into(),
                    (f, _) => f.to_string(),
                };
                let letters: String = [first_letter(&first), first_letter(&last)]
                    .into_iter()
                    .flatten()
                    .collect();
                let initials = if letters.is_empty() {
                    username
                        .as_deref()
                        .and_then(first_letter)
                        .map_or_else(|| "?".into(), String::from)
                } else {
                    letters
                };
                Auteur {
                    initials: initials.to_uppercase(),
                    name,
                    color: color.unwrap_or_default(),
                }
            };
            (id, auteur)
        })
        .collect()
}

pub struct TagChip {
    pub name: String,
    pub count: i64,
    pub active: bool,
    pub href: String,
}

/// La liste des notes : l'onglet Fichiers, filtre « Notes ».
pub(crate) const LISTE: &str = "/files?type=notes";

#[derive(Deserialize)]
pub struct ListQuery {
    q: Option<String>,
    tag: Option<String>,
    dossier: Option<String>,
    seul: Option<String>,
}

/// `GET /notes?q=…&tag=…&dossier=…` : l'ancienne liste (favori, historique).
/// Elle mène à la même, dans Fichiers (`spaces::url::rewrite` garde l'espace).
pub async fn list(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> AppResult<Response> {
    // Outil masqué dans cet espace : retour à l'accueil (SPEC, « Outils par espace »).
    if let Some(back) = crate::registry::guard(&ctx, "notes").await? {
        return Ok(back);
    }
    // Le bandeau « Tes notes sont ici maintenant » : une fois par compte.
    if ctx.tools.is_shown("files")
        && sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM notes WHERE user_id = ?)")
            .bind(ctx.user.id)
            .fetch_one(&state.db)
            .await?
        && crate::registry::noter_notes_deplacees(&state.db, ctx.user.id).await?
    {
        ctx.session.insert(crate::files::NOTES_ICI, true).await?;
    }
    Ok(see_other(&ancienne_adresse(&query)))
}

fn ancienne_adresse(query: &ListQuery) -> String {
    let mut params = form_urlencoded::Serializer::new(String::new());
    for (cle, valeur) in [
        ("q", &query.q),
        ("tag", &query.tag),
        ("dossier", &query.dossier),
        ("seul", &query.seul.clone().filter(|v| v == "1")),
    ] {
        if let Some(valeur) = valeur.as_deref().filter(|v| !v.is_empty()) {
            params.append_pair(cle, valeur);
        }
    }
    match params.finish() {
        vide if vide.is_empty() => LISTE.into(),
        params => format!("{LISTE}&{params}"),
    }
}

/// Transforme la saisie de l'utilisateur en requête FTS5.
///
/// On ne garde que des mots (lettres et chiffres), chacun entre guillemets et
/// suivi de `*` : « reseau vl » cherche les notes qui contiennent un mot
/// commençant par « reseau » ET un mot commençant par « vl ». Aucun caractère
/// de la syntaxe FTS5 (guillemets, parenthèses, OR, NEAR…) ne peut donc venir
/// de la saisie.
pub fn fts_query(input: &str) -> Option<String> {
    let words: Vec<String> = input
        .split(|c: char| !lettre_de_mot(c))
        .filter(|w| !w.is_empty())
        .take(12)
        .map(|w| format!("\"{w}\"*"))
        .collect();
    if words.is_empty() {
        None
    } else {
        Some(words.join(" "))
    }
}

/// Échappe un texte renvoyé par FTS5 puis transforme ses marqueurs en `<mark>`.
pub fn mark_matches(text: &str) -> String {
    escape(text)
        .replace(MARK_OPEN, "<mark>")
        .replace(MARK_CLOSE, "</mark>")
}

/// Le nom d'une note, partout où le site la montre : son titre ; sans titre, la
/// première ligne de son texte ; sans texte, « Note du 25 déc. » (sa création).
/// Jamais écrit : le titre de la note reste vide, et `/api/v1` le rend tel quel.
/// Sans échappement, pour un gabarit askama ou un message, qui échappent
/// eux-mêmes (sinon « R&D » s'afficherait « R&amp;D »).
pub(crate) fn nom(titre: &str, texte: &str, creee: i64) -> String {
    if !titre.trim().is_empty() {
        return titre.to_string();
    }
    match markdown::premiere_ligne(texte) {
        ligne if ligne.is_empty() => {
            format!("Note du {}", time::day_month_short(time::paris_date(creee)))
        }
        ligne => ligne,
    }
}

/// L'extrait d'une note, sans la première ligne si elle lui sert déjà de nom.
pub(crate) fn suite<'a>(titre: &str, nom: &str, extrait: &'a str) -> &'a str {
    if !titre.trim().is_empty() {
        return extrait;
    }
    extrait.strip_prefix(nom).unwrap_or(extrait).trim_start()
}

/// [`nom`], pour qui n'a que le titre (déchiffré) : le texte n'est lu que s'il
/// est vide. À n'appeler que pour une note que le compte peut lire.
pub(crate) async fn nom_de(db: &SqlitePool, id: i64, titre: String) -> AppResult<String> {
    if !titre.trim().is_empty() {
        return Ok(titre);
    }
    let note: Option<(String, i64)> =
        sqlx::query_as("SELECT body_md, created_at FROM notes WHERE id = ?")
            .bind(id)
            .fetch_optional(db)
            .await?;
    let (texte, creee) = note.unwrap_or_default();
    Ok(nom("", &cle::cle().texte(id, &texte)?, creee))
}

/// Une note de la liste, sans son texte : de quoi la trier, la ranger et la
/// retrouver. Le texte (chiffré) n'est lu que pour la page affichée.
#[derive(Clone, sqlx::FromRow)]
pub(crate) struct Ligne {
    pub(crate) id: i64,
    pub(crate) pinned: bool,
    pub(crate) updated: i64,
    pub(crate) creee: i64,
    pub(crate) space_id: i64,
    pub(crate) folder_id: Option<i64>,
}

/// Les notes visibles dans `space` (toutes celles du compte si `None`, sauf
/// les espaces archivés ou supprimés), avec ce tag, et ce qui correspond à
/// `fts` s'il y en a une, dans l'ordre de la liste : épinglées, puis les plus
/// récentes ; en recherche, les plus pertinentes (un mot du titre pèse 5 fois
/// plus). Aucune limite : les colonnes sont petites, la page n'en lit que 50.
pub(crate) async fn lignes(
    db: &SqlitePool,
    user: i64,
    space: Option<i64>,
    tag: Option<&str>,
    fts: Option<&str>,
) -> AppResult<Vec<Ligne>> {
    // Même filtre dans les deux requêtes ; ?1 compte, ?2 espace, ?3 tag.
    const FILTRE: &str = "n.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
        AND (?2 IS NULL AND n.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR n.space_id = ?2)
        AND (?3 IS NULL OR EXISTS (
              SELECT 1 FROM note_tags nt JOIN tags t ON t.id = nt.tag_id
              WHERE nt.note_id = n.id AND t.name = ?3))";
    let colonnes =
        "n.id, n.pinned, n.updated_at AS updated, n.created_at AS creee, n.space_id, n.folder_id";
    let rows = match fts {
        None => {
            sqlx::query_as(&format!(
                "SELECT {colonnes} FROM notes n WHERE {FILTRE}
                 ORDER BY n.pinned DESC, n.updated_at DESC, n.id DESC"
            ))
            .bind(user)
            .bind(space)
            .bind(tag)
            .fetch_all(db)
            .await
        }
        Some(fts) => {
            sqlx::query_as(&format!(
                "SELECT {colonnes}
                 FROM notes_fts JOIN notes n ON n.id = notes_fts.rowid
                 WHERE notes_fts MATCH ?4 AND {FILTRE}
                 ORDER BY bm25(notes_fts, 5.0, 1.0), n.id"
            ))
            .bind(user)
            .bind(space)
            .bind(tag)
            .bind(fts)
            .fetch_all(db)
            .await
        }
    };
    match rows {
        Err(e) if requete_refusee(&e) => Ok(Vec::new()),
        rows => Ok(rows?),
    }
}

/// Tags des notes visibles dans `space` (voir [`lignes`]), en une requête.
pub(crate) async fn tags_by_note(
    db: &SqlitePool,
    user: i64,
    space: Option<i64>,
) -> AppResult<HashMap<i64, Vec<String>>> {
    let mut tags: HashMap<i64, Vec<String>> = HashMap::new();
    for row in sqlx::query!(
        r#"SELECT DISTINCT nt.note_id AS "note_id!", t.name AS "name!"
           FROM note_tags nt
           JOIN tags t ON t.id = nt.tag_id
           JOIN notes n ON n.id = nt.note_id
           WHERE n.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1) AND (?2 IS NULL AND n.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR n.space_id = ?2)
           ORDER BY t.name"#,
        user,
        space
    )
    .fetch_all(db)
    .await?
    {
        tags.entry(row.note_id).or_default().push(row.name);
    }
    Ok(tags)
}

/// Noms ([`nom`]) des notes visibles dans `space` (voir [`lignes`]) : le tri par
/// nom de l'onglet Fichiers. Le texte n'est lu que pour celles sans titre.
pub(crate) async fn titres(
    db: &SqlitePool,
    user: i64,
    space: Option<i64>,
) -> AppResult<HashMap<i64, String>> {
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, title FROM notes
         WHERE space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
           AND (?2 IS NULL OR space_id = ?2)",
    )
    .bind(user)
    .bind(space)
    .fetch_all(db)
    .await?;
    let mut noms = HashMap::with_capacity(rows.len());
    for (id, titre) in rows {
        let titre = cle::cle().titre(id, &titre)?;
        noms.insert(id, nom_de(db, id, titre).await?);
    }
    Ok(noms)
}

/// Lit le texte des `lignes` (une note à la fois, `cle::Lecteur`) : titre et
/// extrait, avec les mots de `fts` surlignés en recherche.
pub(crate) async fn lire_items(
    db: &SqlitePool,
    lignes: &[Ligne],
    fts: Option<&str>,
    now: i64,
) -> AppResult<Vec<NoteItem>> {
    let mots = fts.map(mots_cherches);
    let (open, close) = (MARK_OPEN.to_string(), MARK_CLOSE.to_string());
    let mut items = Vec::with_capacity(lignes.len());
    let mut lecteur = cle::Lecteur::ouvrir(db).await?;
    for ligne in lignes {
        let Some((title, body)) = lecteur.lire(ligne.id).await? else {
            continue;
        };
        let nom = nom(&title, &body, ligne.creee);
        let (title_html, excerpt_html) = match &mots {
            None => {
                let head: String = body.chars().take(600).collect();
                (
                    escape(&nom),
                    escape(suite(&title, &nom, &markdown::excerpt(&head, 160))),
                )
            }
            Some(mots) => (
                mark_matches(&surligner(&nom, mots, &open, &close)),
                mark_matches(&extrait_note(&body, mots, &open, &close, 24)),
            ),
        };
        items.push(NoteItem {
            id: ligne.id,
            plain: nom,
            title_html,
            excerpt_html,
            updated: time::ago(ligne.updated, now),
        });
    }
    Ok(items)
}

/// Un caractère de mot pour l'index (tokenizer `unicode61` de SQLite) :
/// lettre (L*), chiffre (N*), usage privé (Co), ou accent combinant
/// (U+0300 à U+036F, retiré sans couper le mot) ; tout le reste sépare, y
/// compris les autres signes combinants (U+093E « ा » coupe le mot).
pub fn lettre_de_mot(c: char) -> bool {
    use unicode_properties::{GeneralCategory, GeneralCategoryGroup, UnicodeGeneralCategory};
    matches!(
        c.general_category_group(),
        GeneralCategoryGroup::Letter | GeneralCategoryGroup::Number
    ) || c.general_category() == GeneralCategory::PrivateUse
        || ('\u{300}'..='\u{36f}').contains(&c)
}

/// Requête refusée par FTS5 (un mot que l'index découpe autrement) : la
/// recherche ne trouve rien, ce n'est pas une panne.
pub fn requete_refusee(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(d) if d.message().starts_with("fts5:"))
}

/// Mots cherchés, repliés comme dans l'index (minuscules, sans accents) :
/// ceux de la saisie, ou ceux d'une requête faite par `fts_query`.
pub fn mots_cherches(input: &str) -> Vec<String> {
    input
        .split(|c: char| !lettre_de_mot(c))
        .filter(|w| !w.is_empty())
        .take(12)
        .map(crate::commands::fold)
        .collect()
}

/// Positions (en octets) des mots d'un texte, découpé comme l'index.
fn mots_du_texte(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        match (lettre_de_mot(c), start) {
            (true, None) => start = Some(i),
            (false, Some(a)) => {
                out.push((a, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(a) = start {
        out.push((a, text.len()));
    }
    out
}

/// Vrai si le mot commence par l'un des mots cherchés (requête `"mot"*`).
fn trouve(mot: &str, mots: &[String]) -> bool {
    let mot = crate::commands::fold(mot);
    mots.iter().any(|m| mot.starts_with(m.as_str()))
}

/// Chaque mot cherché commence-t-il un mot du texte ? La règle de `fts_query`,
/// pour un texte sans index (titre d'une tâche, d'un événement).
pub(crate) fn correspond(text: &str, mots: &[String]) -> bool {
    let presents: Vec<String> = mots_du_texte(text)
        .into_iter()
        .map(|(a, b)| crate::commands::fold(&text[a..b]))
        .collect();
    mots.iter()
        .all(|m| presents.iter().any(|p| p.starts_with(m.as_str())))
}

/// Comme `highlight()` de FTS5 (que l'index sans contenu ne peut plus
/// donner) : chaque mot trouvé entre `open` et `close`.
pub fn surligner(text: &str, mots: &[String], open: &str, close: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    for (a, b) in mots_du_texte(text) {
        out.push_str(&text[pos..a]);
        if trouve(&text[a..b], mots) {
            out.push_str(open);
            out.push_str(&text[a..b]);
            out.push_str(close);
        } else {
            out.push_str(&text[a..b]);
        }
        pos = b;
    }
    out.push_str(&text[pos..]);
    out
}

/// Comme `snippet()` de FTS5 : au plus `n` mots autour du premier mot trouvé,
/// mots trouvés marqués, « … » là où le texte est coupé.
pub fn extrait(text: &str, mots: &[String], open: &str, close: &str, n: usize) -> String {
    let spans = mots_du_texte(text);
    if spans.is_empty() || n == 0 {
        return String::new();
    }
    let premier = spans
        .iter()
        .position(|&(a, b)| trouve(&text[a..b], mots))
        .unwrap_or(0);
    // Deux mots avant, pas plus : un téléphone n'en montre qu'une ligne.
    let debut = if premier <= (n / 2).min(4) {
        0
    } else {
        premier - (n / 4).min(2)
    };
    let fin = (debut + n).min(spans.len());
    let (from, to) = (spans[debut].0, spans[fin - 1].1);
    let mut out = String::new();
    if debut > 0 {
        out.push('…');
    }
    out.push_str(&surligner(&text[from..to], mots, open, close));
    if fin < spans.len() {
        out.push('…');
    }
    out
}

/// Extrait de recherche d'une note : le texte nu d'abord, puis la coupe. Couper
/// le Markdown avant (`![croquis.jpg](/files/…`) laisserait des morceaux de
/// syntaxe que `markdown::plain` ne reconnaît plus.
pub fn extrait_note(body: &str, mots: &[String], open: &str, close: &str, n: usize) -> String {
    extrait(&markdown::plain(body), mots, open, close, n)
}

// ---------------------------------------------------------------------
// Création
// ---------------------------------------------------------------------

#[derive(Template)]
#[template(path = "notes/new.html")]
struct NewPage {
    shell: Shell,
}

/// `GET /notes/new` : un GET ne doit rien modifier, la page envoie donc
/// elle-même le POST de création (avec son jeton CSRF) dès son affichage.
pub async fn new_page(ctx: Ctx) -> AppResult<Response> {
    Ok(web::html(NewPage {
        shell: ctx.shell("notes").await?,
    }))
}

#[derive(Deserialize)]
pub struct CreateQuery {
    /// Dossier de l'espace actif où créer la note (« Note rapide » d'un
    /// dossier de l'onglet Fichiers) ; sa racine sans précision.
    dossier: Option<i64>,
    /// La page quittée (app.js) : le retour de l'éditeur y ramène.
    depuis: Option<String>,
}

/// `POST /notes?dossier=…` : crée une note vide dans l'espace actif (et le
/// dossier demandé) et ouvre l'éditeur. Le dossier passe par l'adresse :
/// un POST sans corps reste accepté.
pub async fn create(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(query): Query<CreateQuery>,
) -> AppResult<Response> {
    // Un dossier d'un autre espace ou d'un autre compte : 404, rien n'est créé.
    let folder = folders::target(&state.db, ctx.user.id, ctx.active.id, query.dossier).await?;
    let (id, creee) = creer(&state.db, ctx.user.id, ctx.active.id, "").await?;
    // Une note vierge resservie a pu être ouverte ailleurs (voir `Live::naitre`).
    let maintenant = time::now();
    state.live.naitre(
        id,
        ctx.user.id,
        creee.unwrap_or(maintenant),
        creee.is_some(),
    );
    // Toujours écrit : une note vierge réutilisée (voir `create_note`) quitte
    // le dossier où elle était restée.
    sqlx::query!(
        "UPDATE notes SET folder_id = ? WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
        folder,
        id,
        ctx.user.id
    )
    .execute(&state.db)
    .await?;
    // Le retour de l'éditeur ramène à la page quittée, sinon au dossier.
    let dossier = folder.map(|f| folders::view_url(&ctx.active.slug, Some(f)));
    let depuis = crate::files::valid_origin(query.depuis.as_deref()).or(dossier.as_deref());
    Ok(see_other(&crate::files::with_origin(
        &format!("/notes/{id}"),
        depuis,
    )))
}

/// Crée une note (titre éventuel) dans un espace de l'utilisateur et rend
/// son identifiant. Aussi appelée par la barre de commandes (`/add note`).
pub(crate) async fn create_note(
    db: &SqlitePool,
    user: i64,
    space: i64,
    title: &str,
) -> AppResult<i64> {
    Ok(creer(db, user, space, title).await?.0)
}

/// [`create_note`], avec la date de création d'une note vraiment neuve (`None` :
/// une note vierge a resservi).
async fn creer(
    db: &SqlitePool,
    user: i64,
    space: i64,
    title: &str,
) -> AppResult<(i64, Option<i64>)> {
    let title: String = title.trim().chars().take(TITLE_MAX_CHARS).collect();

    // Une note encore vierge dans cet espace ? On la réutilise plutôt que
    // d'empiler des notes vides.
    let blank = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM notes WHERE user_id = ? AND space_id = ? AND title = '' AND body_md = '' AND lecture_seule = 0 LIMIT 1"#,
        user,
        space
    )
    .fetch_optional(db)
    .await?;

    let now = time::now();
    // Un titre vide reste vide une fois chiffré : la note vierge se retrouve
    // par la requête ci-dessus.
    let mut tx = db.begin().await?;
    let id = match blank {
        Some(id) if title.is_empty() => id,
        Some(id) => {
            sqlx::query!(
                "UPDATE notes SET updated_at = ?, revision = revision + 1 WHERE id = ? AND user_id = ?",
                now,
                id,
                user
            )
            .execute(&mut *tx)
            .await?;
            id
        }
        None => sqlx::query!(
            "INSERT INTO notes (user_id, space_id, created_at, updated_at) VALUES (?, ?, ?, ?)",
            user,
            space,
            now,
            now
        )
        .execute(&mut *tx)
        .await?
        .last_insert_rowid(),
    };
    cle::ecrire(&mut tx, id, &title, "").await?;
    tx.commit().await?;
    Ok((id, blank.is_none().then_some(now)))
}

#[derive(Deserialize)]
pub struct FermerForm {
    /// La page n'a rien vu s'écrire : la note peut s'effacer.
    vide: Option<String>,
    /// « Où ranger cette note ? » est resté sans réponse.
    question: Option<String>,
}

/// `POST /notes/{id}/fermer` : la page d'une note neuve se ferme. Efface la note,
/// sans corbeille, si elle n'a jamais servi ; sinon dit où elle est rangée.
pub async fn fermer(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<FermerForm>,
) -> AppResult<Response> {
    let reponse = |texte: String, effacee: bool, ranger: bool| {
        axum::Json(serde_json::json!({ "texte": texte, "effacee": effacee, "ranger": ranger }))
            .into_response()
    };
    if form.vide.is_some()
        && let Some(creee) = state.live.vierge(id, ctx.user.id)
        && effacer_vierge(&state.db, ctx.user.id, id, creee).await?
    {
        return Ok(reponse(
            "Note vide\u{a0}: rien n'a été gardé.".into(),
            true,
            false,
        ));
    }
    let (espace, dossier): (i64, Option<i64>) = sqlx::query_as(
        "SELECT space_id, folder_id FROM notes
         WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
    )
    .bind(id)
    .bind(ctx.user.id)
    .fetch_optional(&state.db)
    .await?
    .ok_or(AppError::NotFound)?;
    let espace = ctx.space_by_id(espace).ok_or(AppError::NotFound)?;
    if form.question.is_some() && espace.is_overview() && dossier.is_none() {
        return Ok(reponse(
            format!("Note gardée dans {}.", espace.name),
            false,
            true,
        ));
    }
    let lieu = crate::files::place_label(&ctx, &state.db, espace, dossier).await?;
    Ok(reponse(format!("Note rangée dans {lieu}."), false, false))
}

/// Efface une note jamais écrite : `revision` compte tous ses enregistrements,
/// une note vidée après coup en a donc au moins un et reste. Une étiquette, une
/// épingle ou un fichier d'origine la gardent aussi.
async fn effacer_vierge(db: &SqlitePool, user: i64, id: i64, creee: i64) -> AppResult<bool> {
    let effacees = sqlx::query(
        "DELETE FROM notes
         WHERE id = ?1 AND user_id = ?2 AND created_at = ?3
           AND revision = 0 AND title = '' AND body_md = ''
           AND pinned = 0 AND source_file_id IS NULL AND deleted_at IS NULL
           AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?2)
           AND NOT EXISTS (SELECT 1 FROM note_tags WHERE note_id = ?1)
           AND NOT EXISTS (SELECT 1 FROM note_envois WHERE note_id = ?1)",
    )
    .bind(id)
    .bind(user)
    .bind(creee)
    .execute(db)
    .await?
    .rows_affected();
    Ok(effacees == 1)
}

// ---------------------------------------------------------------------
// Éditeur
// ---------------------------------------------------------------------

pub struct NoteTag {
    pub id: i64,
    pub name: String,
}

#[derive(Template)]
#[template(path = "notes/edit.html")]
struct EditPage {
    shell: Shell,
    id: i64,
    title: String,
    /// Le nom montré quand le titre est vide ([`nom`]).
    nom: String,
    /// Le même, si le texte est vide aussi.
    nom_vide: String,
    /// « Note rapide » vient de la donner : curseur dans le texte, et la page dit
    /// au serveur quand elle se ferme ([`fermer`]).
    neuve: bool,
    /// Ouverte depuis son moment, en cours, et rien d'écrit sous « Pendant » :
    /// prête à écrire à cet endroit.
    ecrire: bool,
    /// Le moment auquel tient la note, s'il est dans l'agenda du compte.
    moment: Option<moment::MomentDeNote>,
    /// « Créer une tâche » avec le texte choisi sous « À faire ».
    taches: bool,
    body_md: String,
    pinned: bool,
    /// Rendu du texte, déjà nettoyé par ammonia : affiché le temps que
    /// l'éditeur se charge (et sans JavaScript).
    body_html: String,
    saved_label: String,
    /// Numéro de version de la note, renvoyé à chaque enregistrement.
    revision: i64,
    tags: Vec<NoteTag>,
    /// Tags existants, proposés à la saisie.
    suggestions: Vec<String>,
    /// Le sélecteur « Dossier », à côté des tags.
    folder: NoteFolder,
    /// « Télécharger › PDF » : seulement avec le service de conversion.
    pdf: bool,
    /// Tailles du texte proposées pour le PDF.
    zooms: &'static [u16],
    /// Page où revenir (d'où l'on a ouvert la note) et son nom.
    back: String,
    back_label: String,
    /// Espace de la note quand elle s'ouvre depuis Perso sans en changer.
    space: Option<crate::spaces::SpaceTag>,
    /// Espace de la note : une image collée y est envoyée.
    space_id: i64,
    /// L'espace a d'autres membres, et signaler est en service.
    signalable: bool,
    auteur: Option<Auteur>,
    /// Lecture seule : ce compte ne modifie pas la note (une page à lire, sans
    /// éditeur ni canal en direct), ou choisit si les autres la modifient.
    verrou: verrou::Etat,
    /// Qui peut la modifier, quand elle est en lecture seule pour ce compte.
    mention: String,
    /// Cette page, origine comprise : on y revient après avoir choisi.
    ici: String,
    /// Une note d'audit de 1Life (notes ou version) : « Générer l'audit »,
    /// « Exporter en Word » et le lien vers l'audit. Seulement pour un compte
    /// autorisé à 1Life.
    audit: Option<crate::onelife::audit::EditorLink>,
    /// « Exporter en Word » (feuille « … » du téléphone) : l'export de l'audit
    /// pour une note d'audit, sinon la note ; absent sans service de conversion.
    word: Option<String>,
}

/// Une note que le compte a le droit d'ouvrir (voir [`voir`]), déchiffrée.
pub(crate) struct Lue {
    pub(crate) space_id: i64,
    folder_id: Option<i64>,
    pub(crate) title: String,
    pub(crate) body_md: String,
    pinned: bool,
    updated_at: i64,
    revision: i64,
    pub(crate) created_at: i64,
}

/// La note `id`, si `compte` a le droit de l'ouvrir ; `None` sinon, qu'elle
/// existe ou non. Pour sa page et pour sa carte dans Messages.
pub(crate) async fn voir(db: &SqlitePool, compte: i64, id: i64) -> AppResult<Option<Lue>> {
    let note = sqlx::query_as!(
        Lue,
        r#"SELECT space_id, folder_id, title, body_md, pinned AS "pinned!: bool", updated_at,
                  revision AS "revision!: i64", created_at
           FROM notes WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)"#,
        id,
        compte
    )
    .fetch_optional(db)
    .await?;
    let Some(mut note) = note else {
        return Ok(None);
    };
    note.title = cle::cle().titre(id, &note.title)?;
    note.body_md = cle::cle().texte(id, &note.body_md)?;
    Ok(Some(note))
}

/// Une note atteinte par un message : son nom et son texte, rien d'autre.
pub(crate) struct Donnee {
    pub(crate) nom: String,
    pub(crate) body_md: String,
}

/// Porte des accès donnés dans Messages (`messagerie::partage::regle`) : pour
/// les cartes et `/messages/acces/…`, jamais à la place de [`voir`].
pub(crate) async fn par_message(
    state: &AppState,
    lecteur: i64,
    id: i64,
) -> AppResult<Option<Donnee>> {
    use crate::messagerie::partage;
    let Some(regle) = partage::regle(state, lecteur, Element::Note(id)).await? else {
        return Ok(None);
    };
    let ligne: Option<(String, String, i64)> = sqlx::query_as(&format!(
        "SELECT e.title, e.body_md, e.created_at FROM notes e WHERE e.id = ?2 AND {regle}"
    ))
    .bind(lecteur)
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let Some((titre, texte, creee)) = ligne else {
        return Ok(None);
    };
    let titre = cle::cle().titre(id, &titre)?;
    let body_md = cle::cle().texte(id, &texte)?;
    Ok(Some(Donnee {
        nom: nom(&titre, &body_md, creee),
        body_md,
    }))
}

/// `GET /notes/{id}`
pub async fn edit_page(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<crate::files::ViewQuery>,
) -> AppResult<Response> {
    let depuis = crate::files::valid_origin(query.depuis.as_deref());
    let note = voir(&state.db, ctx.user.id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    let (title, body_md) = (note.title, note.body_md);

    // Note d'un autre espace (recherche globale, lien) : elle s'ouvre dans
    // le sien, par l'adresse de cet espace. Depuis Perso, la vue d'ensemble,
    // elle s'ouvre sur place, avec la pastille de son espace : le retour
    // ramène à Perso.
    if note.space_id != ctx.active.id && !ctx.active.is_overview() {
        let space = ctx.space_by_id(note.space_id).ok_or(AppError::NotFound)?;
        let mut adresse = crate::files::with_origin(&format!("/notes/{id}"), depuis);
        if query.ecrire.is_some() {
            adresse += if depuis.is_some() { "&" } else { "?" };
            adresse += "ecrire=1";
        }
        return Ok(see_other(&crate::spaces::url::prefixed(
            &space.slug,
            &adresse,
        )));
    }

    let neuve = state.live.ouvrir(id, ctx.user.id) && title.is_empty() && body_md.is_empty();

    // Retour à la page d'où l'on vient ; à défaut, au dossier de la note.
    let all = folders::all(&state.db, ctx.user.id).await?;
    let origin = match depuis {
        Some(depuis) => crate::files::origin_label(&ctx, &state.db, &all, depuis)
            .await?
            .map(|label| (depuis.to_string(), label)),
        None => None,
    };
    let (back, back_label) = match origin {
        Some(origin) => origin,
        None => {
            let space = ctx.space_by_id(note.space_id).ok_or(AppError::NotFound)?;
            let href = if space.id == ctx.active.id {
                folders::view_url(&space.slug, note.folder_id)
            } else {
                // Ouverte sur place depuis Perso : on y reste, comme pour un fichier.
                "/files?dossier=racine".to_string()
            };
            (href, folders::label(&space.name, &all, note.folder_id))
        }
    };

    let (verrou, mention) = verrou::page(&state.db, ctx.user.id, Element::Note(id)).await?;
    let audit = crate::onelife::audit::editor_link(&state, &ctx, id).await?;
    let word = audit.as_ref().and_then(|a| a.word.clone()).or_else(|| {
        state
            .config
            .work_dir
            .is_some()
            .then(|| format!("/notes/{id}/download.docx"))
    });
    let moment = moment::de_la_note(&state.db, &ctx, id, note.space_id).await?;
    let page = EditPage {
        id,
        ecrire: query.ecrire.is_some()
            && !verrou.ferme
            && !ctx.lecture_seule
            && moment.as_ref().is_some_and(|m| m.en_cours)
            && moment::pendant_vide(&body_md),
        taches: moment.is_some() && !ctx.tools.is_cut("tasks") && !ctx.lecture_seule,
        moment,
        body_html: markdown::render(&body_md),
        saved_label: if neuve {
            "Nouvelle note".into()
        } else {
            format!(
                "Enregistré · modifié {}",
                time::ago(note.updated_at, time::now())
            )
        },
        nom: nom(&title, &body_md, note.created_at),
        nom_vide: nom("", "", note.created_at),
        neuve,
        revision: note.revision,
        title,
        body_md,
        pinned: note.pinned,
        tags: tags_of(&state.db, ctx.user.id, id).await?,
        suggestions: all_tag_names(&state.db, ctx.user.id).await?,
        folder: NoteFolder {
            // Une note neuve à la racine de Perso : la page demande où la ranger.
            ailleurs: ctx
                .space_by_id(note.space_id)
                .filter(|s| neuve && s.is_overview() && note.folder_id.is_none())
                .map(|_| ctx.spaces.iter().filter(|s| !s.is_overview()).cloned())
                .map(|autres| autres.take(2).collect())
                .unwrap_or_default(),
            ..note_folder(&ctx, &state.db, note.space_id, note.folder_id).await?
        },
        pdf: state.config.work_dir.is_some(),
        zooms: &export::ZOOMS,
        back,
        back_label,
        space: ctx.tag_of(note.space_id),
        space_id: note.space_id,
        signalable: ctx.signalement
            && sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (SELECT 1 FROM space_members WHERE space_id = ?)",
            )
            .bind(note.space_id)
            .fetch_one(&state.db)
            .await?,
        audit,
        word,
        verrou,
        mention,
        ici: crate::files::with_origin(&format!("/notes/{id}"), depuis),
        auteur: auteurs(&state.db, ctx.user.id, Some(&[id]))
            .await?
            .remove(&id),
        shell: ctx.shell("notes").await?,
    };
    Ok(web::html(page))
}

#[derive(Deserialize)]
pub struct SaveForm {
    title: String,
    body_md: String,
    /// Version de la note quand la page l'a lue. Absente : pas de contrôle.
    revision: Option<i64>,
}

/// Le champ caché qui porte la version, mis à jour par htmx après chaque
/// enregistrement (`hx-swap-oob`).
fn revision_field(revision: i64) -> String {
    format!(
        r#"<input type="hidden" name="revision" id="note-revision" value="{revision}" hx-swap-oob="true">"#
    )
}

/// Réponse 409 : la note a changé ailleurs, rien n'est écrit.
fn conflict() -> Response {
    (
        axum::http::StatusCode::CONFLICT,
        Html("Modifiée ailleurs entre-temps : copie tes changements, puis recharge la note"),
    )
        .into_response()
}

/// `POST /notes/{id}` : sauvegarde automatique. Répond par le texte de
/// l'indicateur d'état, suivi de la nouvelle version de la note. Si la version
/// reçue n'est plus celle de la base (quelqu'un d'autre, ou un autre onglet, a
/// enregistré), rien n'est écrit et la réponse est un 409.
pub async fn save(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<SaveForm>,
) -> AppResult<Response> {
    let title: String = form.title.trim().chars().take(TITLE_MAX_CHARS).collect();
    let body = normalize_newlines(&form.body_md);
    state.live.doute(id);

    let current = sqlx::query!(
        r#"SELECT title, body_md, revision AS "revision!: i64" FROM notes WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)"#,
        id,
        ctx.user.id
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or(AppError::NotFound)?;

    let now = time::now();
    let mut revision = current.revision;
    // Rien n'a changé : on ne touche ni à la date de modification ni à la version.
    // Un texte déjà enregistré qui revient (réponse perdue en route) n'est pas un conflit.
    if cle::cle().titre(id, &current.title)? != title
        || cle::cle().texte(id, &current.body_md)? != body
    {
        let mut tx = verrou::ecrire(&state.db, ctx.user.id, Element::Note(id)).await?;
        if form.revision.is_some_and(|r| r != current.revision) {
            return Ok(conflict());
        }
        // Le test de version est refait dans l'UPDATE : deux enregistrements
        // simultanés ne passent pas tous les deux.
        let updated = sqlx::query_scalar!(
            r#"UPDATE notes SET updated_at = ?, revision = revision + 1
               WHERE id = ? AND revision = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)
               RETURNING revision AS "revision!: i64""#,
            now,
            id,
            current.revision,
            ctx.user.id
        )
        .fetch_optional(&mut *tx)
        .await?;
        match updated {
            Some(new) => revision = new,
            None => return Ok(conflict()),
        }
        historique::garder(&mut tx, id, ctx.user.id, None, now).await?;
        cle::ecrire(&mut tx, id, &title, &body).await?;
        tx.commit().await?;
    }
    Ok(Html(format!(
        "Enregistré à {}{}",
        time::hm(now),
        revision_field(revision)
    ))
    .into_response())
}

/// Un formulaire HTML envoie les retours à la ligne en CRLF : on stocke en LF.
pub(crate) fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n")
}

#[derive(Template)]
#[template(path = "notes/_pin.html")]
struct PinButton {
    id: i64,
    pinned: bool,
}

/// `POST /notes/{id}/pin` : épingle ou désépingle. Répond par le bouton à jour.
#[derive(Deserialize, Default)]
pub struct PinForm {
    /// Page où revenir (le menu d'une ligne de la liste) ; sans elle, le
    /// bouton de l'éditeur, à jour.
    next: Option<String>,
}

pub async fn toggle_pin(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<PinForm>,
) -> AppResult<Response> {
    let pinned = toggle_pinned(&state.db, ctx.user.id, id).await?;
    if let Some(next) = form.next.as_deref() {
        ctx.flash_ok(if pinned {
            "Note épinglée"
        } else {
            "Note désépinglée"
        })
        .await?;
        return Ok(see_other(web::local_path(Some(next))));
    }
    Ok(web::html(PinButton { id, pinned }))
}

/// Épingle ou désépingle une note de l'utilisateur ; rend le nouvel état.
/// Aussi appelée par la barre de commandes (`/pin`).
pub(crate) async fn toggle_pinned(db: &SqlitePool, user: i64, id: i64) -> AppResult<bool> {
    let mut tx = verrou::ecrire(db, user, Element::Note(id)).await?;
    let pinned = sqlx::query_scalar!(
        r#"UPDATE notes SET pinned = NOT pinned WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?) RETURNING pinned AS "pinned!: bool""#,
        id,
        user
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(AppError::NotFound)?;
    tx.commit().await?;
    Ok(pinned)
}

#[derive(Deserialize)]
pub struct MoveForm {
    pub(crate) space_id: i64,
    /// Dossier de cet espace où la ranger ; vide : sa racine.
    pub(crate) folder_id: Option<String>,
    /// Page où revenir ; la liste des notes ([`LISTE`]) sans précision.
    pub(crate) next: Option<String>,
}

/// `POST /notes/{id}/move` : range la note dans un espace et un dossier (la
/// racine de l'espace sans dossier).
pub async fn move_to_space(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<MoveForm>,
) -> AppResult<Response> {
    let folder = folders::parse_id(form.folder_id.as_deref())?;
    let (target, folder, carried, restent) =
        ranger(&ctx, &state, id, form.space_id, folder).await?;
    let mut message = match folder {
        Some(_) => format!(
            "Note rangée dans {}",
            crate::files::place_label(&ctx, &state.db, target, folder).await?
        ),
        None => format!("Note déplacée vers {}", target.name),
    };
    match carried {
        0 => {}
        1 => message.push_str(" · 1 image la suit"),
        n => message.push_str(&format!(" · {n} images la suivent")),
    }
    if restent > 0 {
        message.push_str(" · ");
        message.push_str(&images_restees(restent));
    }
    ctx.flash_ok(message).await?;
    Ok(see_other(match form.next.as_deref() {
        Some(next) => web::local_path(Some(next)),
        None => LISTE,
    }))
}

/// Range la note dans un espace et un dossier de cet espace. Rend l'espace, le
/// dossier, le nombre d'images qui l'ont suivie et de celles restées faute de place.
async fn ranger<'a>(
    ctx: &'a Ctx,
    state: &AppState,
    id: i64,
    space_id: i64,
    folder: Option<i64>,
) -> AppResult<(&'a crate::spaces::Space, Option<i64>, usize, usize)> {
    // L'espace cible doit appartenir à l'utilisateur, le dossier à cet espace.
    let target = ctx.space_by_id(space_id).ok_or(AppError::NotFound)?;
    let mut tx = verrou::ecrire(&state.db, ctx.user.id, Element::Note(id)).await?;
    verrou::retirer(&mut *tx, ctx.user.id, Sorte::Note, id, Some(target.id)).await?;
    let folder = folders::target(&mut *tx, ctx.user.id, target.id, folder).await?;
    // L'espace d'où elle part : ses images la suivent (voir `carry_images`).
    let from = sqlx::query_scalar!(
        "SELECT space_id FROM notes WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
        id,
        ctx.user.id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(AppError::NotFound)?;
    let moved = sqlx::query!(
        "UPDATE notes SET space_id = ?, folder_id = ? WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
        target.id,
        folder,
        id,
        ctx.user.id
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if moved == 0 {
        return Err(AppError::NotFound);
    }
    tx.commit().await?;
    state.live.lecture_seule(&state.db, id).await;
    let (carried, restent) = carry_images(state, ctx.user.id, id, from, target.id, folder).await?;
    Ok((target, folder, carried, restent))
}

/// « 2 images sont restées dans l'ancien espace, faute de place »
pub(crate) fn images_restees(n: usize) -> String {
    match n {
        1 => "1 image est restée dans l'ancien espace, faute de place".into(),
        n => format!("{n} images sont restées dans l'ancien espace, faute de place"),
    }
}

/// Les fichiers de dashu qu'une note affiche ou cite : les identifiants des
/// adresses `/files/<id>` de son Markdown (`/files/12/raw` d'une image
/// collée, `/files/12` d'un lien), sans doublon.
pub fn attachments(body: &str) -> Vec<i64> {
    let mut ids = Vec::new();
    for (at, _) in body.match_indices("/files/") {
        let rest = &body[at + "/files/".len()..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        // Le nombre doit s'arrêter là (pas « /files/12abc »).
        let next = rest[digits.len()..].chars().next();
        if digits.is_empty() || next.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-') {
            continue;
        }
        if let Ok(id) = digits.parse::<i64>()
            && !ids.contains(&id)
        {
            ids.push(id);
        }
    }
    ids
}

/// Déplace avec une note les images (et fichiers liés) qu'elle affiche,
/// quand elle change d'espace (SPEC, « Parcours et espaces ») : sinon, un
/// membre du nouvel espace qui n'a pas accès à l'ancien verrait des images
/// cassées. Un fichier suit s'il est encore dans l'espace de départ et
/// qu'aucune autre note de cet espace ne l'affiche ; il va dans le dossier
/// de la note. Le fichier d'un autre membre ne bouge pas, ni celui qui n'a pas
/// la place d'arriver (la note, elle, se range toujours). Rend le nombre de
/// fichiers déplacés, puis de ceux restés faute de place.
pub(crate) async fn carry_images(
    state: &AppState,
    user: i64,
    note: i64,
    from: i64,
    to: i64,
    folder: Option<i64>,
) -> AppResult<(usize, usize)> {
    let db = &state.db;
    if from == to {
        return Ok((0, 0));
    }
    let body = sqlx::query_scalar!("SELECT body_md FROM notes WHERE id = ?", note)
        .fetch_optional(db)
        .await?
        .unwrap_or_default();
    let body = cle::cle().texte(note, &body)?;
    let wanted = attachments(&body);
    if wanted.is_empty() {
        return Ok((0, 0));
    }
    // Ce que les autres notes de l'espace de départ affichent reste.
    let mut kept = Vec::new();
    for other in sqlx::query!(
        r#"SELECT id AS "id!", body_md FROM notes WHERE space_id = ? AND id != ?"#,
        from,
        note
    )
    .fetch_all(db)
    .await?
    {
        kept.extend(attachments(&cle::cle().texte(other.id, &other.body_md)?));
    }
    let (mut carried, mut restent) = (0, 0);
    for id in wanted.into_iter().filter(|id| !kept.contains(id)) {
        let here = sqlx::query_scalar!(
            r#"SELECT id AS "id!" FROM files WHERE id = ? AND space_id = ? AND expires_at IS NULL"#,
            id,
            from
        )
        .fetch_optional(db)
        .await?;
        if here.is_some() {
            match crate::files::move_into(state, user, id, to, folder).await {
                Ok(_) => carried += 1,
                Err(AppError::Protege(_)) => {}
                Err(AppError::TooLarge(_)) => restent += 1,
                Err(error) => return Err(error),
            }
        }
    }
    Ok((carried, restent))
}

/// Le sélecteur « Dossier » de l'éditeur, à côté des tags.
pub struct NoteFolder {
    /// Où est la note : « École / Math ».
    pub label: String,
    /// Son dossier ; `None` à la racine de l'espace.
    pub current: Option<i64>,
    /// L'espace de la note, son nom et sa couleur.
    pub space_id: i64,
    pub space_name: String,
    pub space_color: String,
    /// « Où ranger cette note ? » : les autres espaces proposés, deux au plus.
    /// Vide : la puce ordinaire.
    pub ailleurs: Vec<crate::spaces::Space>,
    /// Les dossiers du premier niveau de l'espace de la note. Les
    /// sous-dossiers ne se choisissent que par « Voir plus ».
    pub top: Vec<TopFolder>,
}

pub struct TopFolder {
    pub id: i64,
    pub name: String,
    /// La note est dans ce dossier (pas dans un de ses sous-dossiers).
    pub current: bool,
}

async fn note_folder(
    ctx: &Ctx,
    db: &SqlitePool,
    space: i64,
    folder: Option<i64>,
) -> AppResult<NoteFolder> {
    let all = folders::all(db, ctx.user.id).await?;
    let (space_name, space_color) = ctx
        .space_by_id(space)
        .map(|s| (s.name.clone(), s.color.clone()))
        .unwrap_or_default();
    Ok(NoteFolder {
        label: folders::label(&space_name, &all, folder),
        current: folder,
        top: all
            .iter()
            .filter(|f| f.space_id == space && f.is_top())
            .map(|f| TopFolder {
                id: f.id,
                name: f.name.clone(),
                current: folder == Some(f.id),
            })
            .collect(),
        space_id: space,
        space_name,
        space_color,
        ailleurs: Vec::new(),
    })
}

#[derive(Template)]
#[template(path = "notes/_folder.html")]
struct FolderFragment {
    id: i64,
    folder: NoteFolder,
}

#[derive(Deserialize)]
pub struct FolderForm {
    /// Vide : la racine de l'espace de la note.
    folder_id: Option<String>,
    /// « Où ranger cette note ? » : un autre espace. Absent, la note reste dans
    /// le sien.
    space_id: Option<i64>,
}

/// Range une note dans un dossier de son espace (`None` : sa racine). Rend
/// l'espace de la note et le dossier. 404 si la note ou le dossier n'est pas
/// accessible, ou si le dossier est dans un autre espace. Aussi pour l'API.
pub(crate) async fn file_in_folder(
    db: &SqlitePool,
    user: i64,
    id: i64,
    folder: Option<i64>,
) -> AppResult<(i64, Option<i64>)> {
    let mut tx = verrou::ecrire(db, user, Element::Note(id)).await?;
    let space = sqlx::query_scalar!(
        "SELECT space_id FROM notes WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
        id,
        user
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(AppError::NotFound)?;
    let folder = folders::target(&mut *tx, user, space, folder).await?;
    sqlx::query!(
        "UPDATE notes SET folder_id = ? WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
        folder,
        id,
        user
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((space, folder))
}

/// `POST /notes/{id}/folder` : range la note dans un dossier de son espace
/// (le sélecteur de l'éditeur), ou d'un autre espace (« Où ranger cette note ? »).
/// Répond par le sélecteur, à jour : la page de l'éditeur ne se recharge pas.
pub async fn set_folder(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<FolderForm>,
) -> AppResult<Response> {
    let folder = folders::parse_id(form.folder_id.as_deref())?;
    let (space, folder) = match form.space_id {
        Some(space) => {
            let (space, folder, _, restent) = ranger(&ctx, &state, id, space, folder).await?;
            // raccourci : dit à la prochaine page, le sélecteur n'a pas où l'écrire.
            if restent > 0 {
                ctx.flash_error(format!("Note rangée · {}", images_restees(restent)))
                    .await?;
            }
            (space.id, folder)
        }
        None => file_in_folder(&state.db, ctx.user.id, id, folder).await?,
    };
    Ok(web::html(FolderFragment {
        id,
        folder: note_folder(&ctx, &state.db, space, folder).await?,
    }))
}

#[derive(Deserialize, Default)]
pub struct DeleteForm {
    /// Page où revenir (celle d'où l'on a ouvert la note) ; la liste sans
    /// précision.
    pub(crate) next: Option<String>,
}

/// `POST /notes/{id}/delete`
pub async fn delete(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<DeleteForm>,
) -> AppResult<Response> {
    // Dans la corbeille, pas effacée : le temps réglé par le propriétaire
    // de l'espace (30 jours par défaut) pour la restaurer.
    crate::trash::note(&state.db, crate::trash::Who::site(ctx.user.id), id).await?;
    let days = crate::trash::days_of_note(&state.db, id).await?;
    let nom = crate::trash::nom(&state.db, crate::trash::Kind::Note, id).await?;
    let retour = match form.next.as_deref() {
        Some(next) => web::local_path(Some(next)),
        None => LISTE,
    };
    ctx.flash_annuler(
        format!("Note « {nom} » mise dans la corbeille, pour {days} jours"),
        format!("/settings/trash/note/{id}/restore"),
        retour,
    )
    .await?;
    Ok(see_other(retour))
}

// ---------------------------------------------------------------------
// Tags
// ---------------------------------------------------------------------

#[derive(Template)]
#[template(path = "notes/_tags.html")]
struct TagsFragment {
    id: i64,
    tags: Vec<NoteTag>,
    suggestions: Vec<String>,
}

#[derive(Deserialize)]
pub struct TagForm {
    name: String,
}

/// `POST /notes/{id}/tags`
pub async fn add_tag(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<TagForm>,
) -> AppResult<Response> {
    let user = ctx.user.id;
    attach_tag(&state.db, user, id, &form.name).await?;
    tags_fragment(&state.db, user, id).await
}

/// `POST /notes/{id}/copier` : une copie de la note dans Perso, au nom de ce
/// compte. L'original ne change pas.
pub async fn copier(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let (titre, texte): (String, String) = sqlx::query_as(
        "SELECT title, body_md FROM notes
          WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
    )
    .bind(id)
    .bind(ctx.user.id)
    .fetch_optional(&state.db)
    .await?
    .ok_or(AppError::NotFound)?;
    let (titre, texte) = (cle::cle().titre(id, &titre)?, cle::cle().texte(id, &texte)?);
    let perso = ctx
        .spaces
        .iter()
        .find(|s| s.is_overview())
        .ok_or(AppError::NotFound)?;
    let now = time::now();
    let mut tx = state.db.begin().await?;
    let copie = sqlx::query(
        "INSERT INTO notes (user_id, space_id, created_at, updated_at) VALUES (?, ?, ?, ?)",
    )
    .bind(ctx.user.id)
    .bind(perso.id)
    .bind(now)
    .bind(now)
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    cle::ecrire(&mut tx, copie, &titre, &texte).await?;
    tx.commit().await?;
    ctx.flash_ok(format!("Note copiée dans {}", perso.name))
        .await?;
    Ok(see_other(&crate::spaces::url::prefixed(
        &perso.slug,
        &format!("/notes/{copie}"),
    )))
}

/// Nom de tag tel qu'il est stocké : sans `#`, en minuscules, 40 caractères au plus.
pub(crate) fn normalize_tag(input: &str) -> String {
    input
        .trim()
        .trim_start_matches('#')
        .trim()
        .to_lowercase()
        .chars()
        .take(TAG_MAX_CHARS)
        .collect()
}

/// Pose un tag sur une note (créé au besoin) que `user` peut modifier. Un nom
/// vide est ignoré, de même qu'un tag que la note porte déjà (même posé par un
/// autre compte).
pub(crate) async fn attach_tag(
    db: &SqlitePool,
    user: i64,
    note_id: i64,
    input: &str,
) -> AppResult<()> {
    let mut tx = verrou::ecrire(db, user, Element::Note(note_id)).await?;
    let name = normalize_tag(input);
    if name.is_empty() {
        return Ok(());
    }
    let already = sqlx::query_scalar!(
        r#"SELECT nt.tag_id AS "tag_id!" FROM note_tags nt JOIN tags t ON t.id = nt.tag_id
           WHERE nt.note_id = ? AND t.name = ? LIMIT 1"#,
        note_id,
        name
    )
    .fetch_optional(&mut *tx)
    .await?;
    if already.is_some() {
        return Ok(());
    }
    sqlx::query!(
        "INSERT OR IGNORE INTO tags (user_id, name) VALUES (?, ?)",
        user,
        name
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT OR IGNORE INTO note_tags (note_id, tag_id)
             SELECT ?, id FROM tags WHERE user_id = ? AND name = ?",
        note_id,
        user,
        name
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// `DELETE /notes/{id}/tags/{tag_id}`
pub async fn remove_tag(
    ctx: Ctx,
    State(state): State<AppState>,
    Path((id, tag_id)): Path<(i64, i64)>,
) -> AppResult<Response> {
    let user = ctx.user.id;
    detach_tag(&state.db, user, id, tag_id).await?;
    tags_fragment(&state.db, user, id).await
}

/// Retire un tag d'une note accessible à l'utilisateur (404 sinon), ainsi que
/// les tags de même nom posés par d'autres comptes. Aussi appelée par la barre de commandes (`/untag`).
pub(crate) async fn detach_tag(
    db: &SqlitePool,
    user: i64,
    note_id: i64,
    tag_id: i64,
) -> AppResult<()> {
    let mut tx = verrou::ecrire(db, user, Element::Note(note_id)).await?;
    sqlx::query!(
        "DELETE FROM note_tags WHERE note_id = ?
           AND tag_id IN (SELECT id FROM tags WHERE name = (SELECT name FROM tags WHERE id = ?))",
        note_id,
        tag_id
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    prune_orphan_tags(db, user).await
}

async fn tags_fragment(db: &SqlitePool, user: i64, id: i64) -> AppResult<Response> {
    Ok(web::html(TagsFragment {
        id,
        tags: tags_of(db, user, id).await?,
        suggestions: all_tag_names(db, user).await?,
    }))
}

pub(crate) async fn tags_of(db: &SqlitePool, _user: i64, note_id: i64) -> AppResult<Vec<NoteTag>> {
    let tags = sqlx::query_as!(
        NoteTag,
        r#"SELECT t.id AS "id!", t.name AS "name!"
           FROM tags t JOIN note_tags nt ON nt.tag_id = t.id
           WHERE nt.note_id = ?
           GROUP BY t.name
           ORDER BY t.name"#,
        note_id
    )
    .fetch_all(db)
    .await?;
    Ok(tags)
}

pub(crate) async fn all_tag_names(db: &SqlitePool, user: i64) -> AppResult<Vec<String>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT name AS "name!" FROM (
               SELECT name FROM tags WHERE user_id = ?1
               UNION
               SELECT t.name FROM tags t
                 JOIN note_tags nt ON nt.tag_id = t.id
                 JOIN notes n ON n.id = nt.note_id
                WHERE n.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
               UNION
               SELECT t.name FROM tags t
                 JOIN file_tags ft ON ft.tag_id = t.id
                 JOIN files f ON f.id = ft.file_id
                WHERE f.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
           ) ORDER BY name"#,
        user
    )
    .fetch_all(db)
    .await?)
}

/// Supprime les tags qui ne sont plus portés par aucune note ni aucun
/// fichier (les deux partagent la table `tags`), tous comptes confondus : un
/// tag posé sur une note partagée peut rester à un autre compte.
pub(crate) async fn prune_orphan_tags(db: &SqlitePool, _user: i64) -> AppResult<()> {
    sqlx::query!(
        "DELETE FROM tags
           WHERE NOT EXISTS (SELECT 1 FROM note_tags WHERE tag_id = tags.id)
           AND NOT EXISTS (SELECT 1 FROM file_tags WHERE tag_id = tags.id)"
    )
    .execute(db)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surlignage_et_extrait_sans_index() {
        let mots = mots_cherches("eleve vl");
        assert_eq!(
            surligner("Un Élève, VLAN 10.", &mots, "[", "]"),
            "Un [Élève], [VLAN] 10."
        );
        let texte = "un deux trois quatre cinq six sept huit neuf dix vlan onze douze";
        assert_eq!(extrait(texte, &mots, "[", "]", 4), "…dix [vlan] onze douze");
        // Aucun mot trouvé : le début du texte ; fin du texte : pas de « … » final.
        assert_eq!(extrait("a b c", &mots, "[", "]", 2), "a b…");
        assert_eq!(extrait("a b vlan", &mots, "[", "]", 8), "a b [vlan]");
        assert_eq!(extrait("", &mots, "[", "]", 8), "");
    }

    #[test]
    fn un_titre_correspond_par_debuts_de_mots() {
        let trouve = |titre: &str, q: &str| correspond(titre, &mots_cherches(q));
        assert!(trouve("Rendre le TP SQL (jointures)", "JOINTURE tp"));
        assert!(trouve("Réviser l'électricité", "electri"));
        assert!(!trouve("Rendre le TP SQL", "tp réseau"));
        assert!(!trouve("Conjointure", "jointure"));
    }

    #[test]
    fn requete_fts_sans_syntaxe_injectable() {
        assert_eq!(
            fts_query("réseau vlan").as_deref(),
            Some("\"réseau\"* \"vlan\"*")
        );
        // Guillemets, opérateurs et parenthèses de FTS5 sont neutralisés.
        assert_eq!(
            fts_query("\"a\" OR (b) c*").as_deref(),
            Some("\"a\"* \"OR\"* \"b\"* \"c\"*")
        );
        assert_eq!(fts_query("   "), None);
        assert_eq!(fts_query("***"), None);
    }

    #[test]
    fn extrait_de_recherche_echappe() {
        let raw = format!("<b>{MARK_OPEN}mot{MARK_CLOSE}</b>");
        assert_eq!(mark_matches(&raw), "&lt;b&gt;<mark>mot</mark>&lt;/b&gt;");
    }

    #[test]
    fn extrait_de_note_lisible() {
        let mots = vec!["vlan".to_string()];
        let body = "# Réseau\n\n![croquis.jpg](/files/12/raw#1600x1200 \"x\") le **VLAN** [guide](https://e.fr/a?b=1)\n\n- [x] fait\n\n```\nlet a = 1;\n```";
        let out = extrait_note(body, &mots, "[", "]", 40);
        assert_eq!(out, "Réseau croquis.jpg le [VLAN] guide fait let a = 1");
        // Coupe au milieu d'une image : pas de syntaxe qui traîne.
        let long = format!(
            "{} ![croquis.jpg](/files/1/raw) vlan fin",
            "mot ".repeat(30)
        );
        let out = extrait_note(&long, &mots, "[", "]", 6);
        assert!(
            !out.contains("![") && !out.contains("](") && out.contains("[vlan]"),
            "{out}"
        );
        // Le HTML du texte reste échappé à l'affichage.
        assert_eq!(
            mark_matches(&extrait_note(
                "a < b vlan",
                &mots,
                &MARK_OPEN.to_string(),
                &MARK_CLOSE.to_string(),
                8
            )),
            "a &lt; b <mark>vlan</mark>"
        );
    }

    #[test]
    fn fichiers_cites_par_une_note() {
        let body = "![photo](/files/12/raw) et [cours](/files/7), encore ![x](/files/12/raw)
                    `/files/99abc` /files/ seul, /files/3?depuis=x";
        assert_eq!(attachments(body), vec![12, 7, 3]);
        assert!(attachments("aucun fichier").is_empty());
        // L'éditeur ajoute la taille de l'image : elle ne cache pas le fichier.
        assert_eq!(attachments("![p](/files/12/raw#1600x1200 \"x\")"), vec![12]);
    }

    #[test]
    fn l_ancienne_adresse_garde_ses_filtres() {
        let vers = |params: &str| {
            let uri = format!("/notes?{params}").parse().unwrap();
            ancienne_adresse(&Query::<ListQuery>::try_from_uri(&uri).unwrap())
        };
        assert_eq!(vers(""), "/files?type=notes");
        assert_eq!(vers("q=&tag=&seul=0&dossiers=1"), "/files?type=notes");
        assert_eq!(
            vers("q=a%26type%3Dx+b&tag=%23%C3%A9cole&dossier=7&seul=1"),
            "/files?type=notes&q=a%26type%3Dx+b&tag=%23%C3%A9cole&dossier=7&seul=1"
        );
    }
}
