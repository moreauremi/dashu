//! Recherche partout (SPEC, « Recherche partout ») : la barre sans « / ».
//!
//! `GET /cmd/recherche?q=…` cherche dans les notes, les tâches, les fichiers et
//! les événements de tous les espaces du compte. Chaque requête passe par
//! [`VISIBLES`] : la corbeille et les espaces supprimés n'y sont jamais, les
//! espaces archivés non plus, comme dans les listes de Perso.
//!
//! Rien de ce qui est cherché ne va dans un journal : la trace HTTP n'écrit que
//! la route, et aucune erreur d'ici ne porte la saisie.

use std::time::Duration;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::Datelike;
use governor::DefaultKeyedRateLimiter;
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::auth::ratelimit;
use crate::auth::session::Ctx;
use crate::notes::{self, MARK_CLOSE, MARK_OPEN};
use crate::spaces::url;
use crate::time;
use crate::web::AppResult;

/// Les espaces où le compte ?1 cherche.
const VISIBLES: &str = "(SELECT a.space_id FROM space_access a JOIN spaces s ON s.id = a.space_id
      WHERE a.user_id = ?1 AND s.archived_at IS NULL)";
/// Caractères lus dans la saisie ; la suite est ignorée.
const SAISIE_MAX: usize = 100;
/// Résultats montrés par type.
const PAR_TYPE: usize = 5;
/// Titres lus par recherche, pour ce qui n'a pas d'index (tâches, événements).
/// raccourci : au-delà, les plus anciens ne se trouvent plus ; un index FTS5
/// si un compte y arrive.
const LUS: i64 = 3000;

/// Recherches d'un compte : 60 d'un coup, puis deux par seconde.
pub fn debit() -> DefaultKeyedRateLimiter<i64> {
    DefaultKeyedRateLimiter::keyed(ratelimit::quota(60, Duration::from_millis(500)))
}

#[derive(Deserialize)]
pub struct RechercheQuery {
    #[serde(default)]
    q: String,
}

/// Un élément trouvé. Dans `titre` et `extrait`, les mots trouvés sont entre
/// [`MARK_OPEN`] et [`MARK_CLOSE`] : le navigateur n'y lit que du texte.
#[derive(Serialize)]
struct Trouve {
    titre: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    extrait: String,
    espace: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    quand: String,
    href: String,
}

#[derive(Serialize)]
struct Groupe {
    nom: &'static str,
    items: Vec<Trouve>,
}

/// `GET /cmd/recherche?q=…` : ce qui correspond, groupé par type.
pub async fn page(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(query): Query<RechercheQuery>,
) -> AppResult<Response> {
    if let Err(attente) = ratelimit::passer(&state.debit_recherche, &ctx.user.id) {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, attente.to_string())],
            Json(serde_json::json!({ "groupes": [] })),
        )
            .into_response());
    }
    let q: String = query.q.chars().take(SAISIE_MAX).collect();
    let groupes = chercher(&ctx, &state, &q).await?;
    Ok(Json(serde_json::json!({ "groupes": groupes })).into_response())
}

async fn chercher(ctx: &Ctx, state: &AppState, q: &str) -> AppResult<Vec<Groupe>> {
    // Une seule lettre trouverait presque tout.
    if q.chars().filter(|c| c.is_alphanumeric()).count() < 2 {
        return Ok(Vec::new());
    }
    let Some(fts) = notes::fts_query(q) else {
        return Ok(Vec::new());
    };
    let mots = notes::mots_cherches(&fts);
    // Un module coupé (Réglages › Modules) n'est pas fouillé.
    let mut groupes = Vec::new();
    for (nom, module) in [
        ("Notes", "notes"),
        ("Tâches", "tasks"),
        ("Fichiers", "files"),
        ("Événements", "calendar"),
    ] {
        if ctx.tools.is_cut(module) {
            continue;
        }
        let items = match module {
            "notes" => des_notes(ctx, state, &fts, &mots).await?,
            "tasks" => des_taches(ctx, state, &mots).await?,
            "files" => des_fichiers(ctx, state, &fts, &mots).await?,
            _ => des_evenements(ctx, state, &mots).await?,
        };
        if !items.is_empty() {
            groupes.push(Groupe { nom, items });
        }
    }
    Ok(groupes)
}

/// Le texte, ses mots trouvés entre les deux marques.
fn marquer(texte: &str, mots: &[String]) -> String {
    notes::surligner(texte, mots, &MARK_OPEN.to_string(), &MARK_CLOSE.to_string())
}

/// `None` si l'espace n'est pas de ceux du compte : rien ne se montre.
fn trouve(
    ctx: &Ctx,
    space_id: i64,
    titre: String,
    extrait: String,
    quand: String,
    path: &str,
) -> Option<Trouve> {
    let space = ctx.space_by_id(space_id)?;
    Some(Trouve {
        titre,
        extrait,
        espace: space.name.clone(),
        quand,
        href: if url::is_scoped(path) {
            url::prefixed(&space.slug, path)
        } else {
            path.to_string()
        },
    })
}

/// Notes : l'index sans contenu trie, puis seules celles montrées sont déchiffrées.
async fn des_notes(
    ctx: &Ctx,
    state: &AppState,
    fts: &str,
    mots: &[String],
) -> AppResult<Vec<Trouve>> {
    let now = time::now();
    let mut out = Vec::new();
    let lignes = notes::lignes(&state.db, ctx.user.id, None, None, Some(fts)).await?;
    for ligne in lignes.into_iter().take(PAR_TYPE) {
        let Some((titre, corps)) = notes::cle::lire_note(&state.db, ligne.id).await? else {
            continue;
        };
        out.extend(trouve(
            ctx,
            ligne.space_id,
            marquer(&notes::nom(&titre, &corps, ligne.creee), mots),
            notes::extrait_note(
                &corps,
                mots,
                &MARK_OPEN.to_string(),
                &MARK_CLOSE.to_string(),
                12,
            ),
            time::ago(ligne.updated, now),
            &format!("/notes/{}", ligne.id),
        ));
    }
    Ok(out)
}

/// Tâches, par leur titre : celles à faire d'abord, les plus proches en tête.
async fn des_taches(ctx: &Ctx, state: &AppState, mots: &[String]) -> AppResult<Vec<Trouve>> {
    type Ligne = (i64, i64, String, bool, Option<String>, Option<String>);
    let lignes: Vec<Ligne> = sqlx::query_as(&format!(
        "SELECT id, space_id, title, done, due_date, due_time FROM taches_vues
          WHERE lecteur = ?1 AND space_id IN {VISIBLES}
          ORDER BY done, CASE WHEN done = 1 THEN -COALESCE(done_at, 0) END,
                   due_date IS NULL, due_date, id DESC
          LIMIT ?2"
    ))
    .bind(ctx.user.id)
    .bind(LUS)
    .fetch_all(&state.db)
    .await?;
    let today = time::paris_date(time::now());
    Ok(lignes
        .into_iter()
        .filter(|(_, _, titre, ..)| notes::correspond(titre, mots))
        .take(PAR_TYPE)
        .filter_map(|(id, space_id, titre, faite, jour, heure)| {
            let quand = if faite {
                "faite".to_string()
            } else {
                crate::tasks::due_label(jour.as_deref(), heure.as_deref(), today).0
            };
            trouve(
                ctx,
                space_id,
                marquer(&titre, mots),
                String::new(),
                quand,
                &format!("/tasks/{id}"),
            )
        })
        .collect())
}

/// Fichiers rangés, par leur nom (`files_fts`) : les derniers modifiés d'abord.
/// Ceux de Temporaire et de l'onglet Outils (`expires_at`) n'y sont pas.
async fn des_fichiers(
    ctx: &Ctx,
    state: &AppState,
    fts: &str,
    mots: &[String],
) -> AppResult<Vec<Trouve>> {
    let lignes: Result<Vec<(i64, i64, String, i64)>, sqlx::Error> = sqlx::query_as(&format!(
        "SELECT id, space_id, name, updated_at FROM files
          WHERE space_id IN {VISIBLES} AND expires_at IS NULL
            AND id IN (SELECT rowid FROM files_fts WHERE files_fts MATCH ?2)
          ORDER BY updated_at DESC, id DESC
          LIMIT ?3"
    ))
    .bind(ctx.user.id)
    .bind(fts)
    .bind(PAR_TYPE as i64)
    .fetch_all(&state.db)
    .await;
    let lignes = match lignes {
        Err(e) if notes::requete_refusee(&e) => Vec::new(),
        lignes => lignes?,
    };
    let now = time::now();
    Ok(lignes
        .into_iter()
        .filter_map(|(id, space_id, nom, modifie)| {
            trouve(
                ctx,
                space_id,
                marquer(&nom, mots),
                String::new(),
                time::ago(modifie, now),
                &format!("/files/{id}"),
            )
        })
        .collect())
}

/// Événements, par leur titre et leur lieu : ceux à venir d'abord, puis les
/// derniers passés. Ceux que le compte voit (`agenda_items`) : les siens, et ce qui
/// est montré à ses groupes, avec le nom de qui l'a créé.
async fn des_evenements(ctx: &Ctx, state: &AppState, mots: &[String]) -> AppResult<Vec<Trouve>> {
    let now = time::now();
    type Lu = (i64, String, String, i64, bool, Option<String>);
    let lignes: Vec<Lu> = sqlx::query_as(&format!(
        "SELECT space_id, title, location, starts_at, all_day, auteur FROM agenda_items
          WHERE user_id = ?1 AND NOT doublon AND space_id IN {VISIBLES}
          ORDER BY ends_at <= ?2, abs(starts_at - ?2)
          LIMIT ?3"
    ))
    .bind(ctx.user.id)
    .bind(now)
    .bind(LUS)
    .fetch_all(&state.db)
    .await?;
    let today = time::paris_date(now);
    Ok(lignes
        .into_iter()
        .map(|(space_id, titre, lieu, debut, journee, auteur)| {
            let lieu = crate::calendar::events::lieu_et_auteur(lieu, auteur.as_deref());
            (space_id, titre, lieu, debut, journee)
        })
        .filter(|(_, titre, lieu, ..)| notes::correspond(&format!("{titre} {lieu}"), mots))
        .take(PAR_TYPE)
        .filter_map(|(space_id, titre, lieu, debut, journee)| {
            let jour = time::paris_date(debut);
            let iso = jour.format("%Y-%m-%d").to_string();
            let quand = if jour.year() == today.year() {
                let heure = (!journee).then(|| time::hm(debut));
                crate::tasks::due_label(Some(&iso), heure.as_deref(), today).0
            } else {
                format!("{} {}", time::day_month_short(jour), jour.year())
            };
            trouve(
                ctx,
                space_id,
                marquer(&titre, mots),
                marquer(&lieu, mots),
                quand,
                &format!("/calendar?view=day&date={iso}"),
            )
        })
        .collect())
}
