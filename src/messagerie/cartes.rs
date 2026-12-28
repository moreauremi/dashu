//! Les cartes de Messages : le titre et l'espace d'un lien de Survol (SPEC,
//! « Messagerie »). Le site seulement.
//!
//! Le droit est celui de la page de l'élément, par la même fonction. « N'existe
//! pas », « pas le droit », « outil éteint » et « pas un lien de Survol »
//! donnent la même réponse : `null`.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use axum::Json;
use axum::extract::{Path, Query, State};
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::api::{ApiError, ApiResult};
use crate::auth::ratelimit;
use crate::auth::session::Ctx;
use crate::web::{AppError, AppResult};
use crate::{calendar, files, notes, registry, spaces, tasks};

/// Liens par appel : une page de messages, ou un message à envoyer.
const LIENS_MAX: usize = 50;
const LIENS_ENVOI_MAX: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Cible {
    Note(i64),
    Fichier(i64),
    Tache(i64),
    Evenement(i64),
}

impl Cible {
    /// `https://<survol>/e/<espace>/notes/12?…`, ou son chemin seul. Une autre
    /// adresse n'est jamais visitée.
    fn lire(lien: &str, base: &str) -> Option<Self> {
        let chemin = lien.strip_prefix(base).unwrap_or(lien);
        let chemin = chemin.split(['?', '#']).next()?;
        let chemin = spaces::url::split(chemin).map_or(chemin, |(_, reste)| reste);
        let (page, id) = chemin.rsplit_once('/')?;
        if !id.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let id = id.parse().ok()?;
        match page {
            "/notes" => Some(Self::Note(id)),
            "/files" => Some(Self::Fichier(id)),
            "/tasks" => Some(Self::Tache(id)),
            "/calendar/events" => Some(Self::Evenement(id)),
            _ => None,
        }
    }

    fn href(self) -> String {
        match self {
            Self::Note(id) => format!("/notes/{id}"),
            Self::Fichier(id) => format!("/files/{id}"),
            Self::Tache(id) => format!("/tasks/{id}"),
            Self::Evenement(id) => format!("/calendar/events/{id}"),
        }
    }

    fn genre(self) -> &'static str {
        match self {
            Self::Note(_) => "note",
            Self::Fichier(_) => "file",
            Self::Tache(_) => "task",
            Self::Evenement(_) => "event",
        }
    }

    /// Le titre et l'espace (`None` : Temporaire), si `compte` peut ouvrir
    /// l'élément, par la fonction de sa page.
    async fn voir(self, state: &AppState, compte: i64) -> AppResult<Option<(String, Option<i64>)>> {
        let db = &state.db;
        let vu = match self {
            Self::Note(id) => notes::voir(db, compte, id).await?.map(|n| {
                let nom = notes::nom(&n.title, &n.body_md, n.created_at);
                (nom, Some(n.space_id))
            }),
            Self::Fichier(_) if state.config.files.is_none() => None,
            Self::Fichier(id) => files::voir(db, compte, id)
                .await?
                .map(|f| (f.name, f.expires_at.is_none().then_some(f.space_id))),
            Self::Tache(id) => {
                trouve(tasks::task_of(db, compte, id).await)?.map(|t| (t.title, Some(t.space_id)))
            }
            Self::Evenement(id) => trouve(calendar::events::owned(state, compte, id).await)?
                .map(|e| (e.title, Some(e.space_id))),
        };
        Ok(vu)
    }
}

fn trouve<T>(lu: AppResult<T>) -> AppResult<Option<T>> {
    match lu {
        Err(AppError::NotFound) => Ok(None),
        lu => lu.map(Some),
    }
}

#[derive(Clone, Serialize)]
pub(super) struct Carte {
    kind: &'static str,
    title: String,
    space: Option<String>,
    href: String,
    /// Avant l'envoi seulement : les membres qui n'ont pas l'espace. Vide ne
    /// veut pas dire que tous peuvent ouvrir (outil éteint, suspension).
    #[serde(skip_serializing_if = "Option::is_none")]
    cannot_open: Option<Vec<i64>>,
}

#[derive(Serialize)]
pub(super) struct Cartes {
    /// Une par lien, dans l'ordre reçu.
    cards: Vec<Option<Carte>>,
}

#[derive(Deserialize)]
pub(super) struct Liens {
    /// Séparés par des blancs : une adresse n'en contient pas.
    #[serde(default)]
    links: String,
}

/// `membres` : ceux dont l'accès à l'espace se regarde aussi, avant l'envoi.
async fn cartes(
    ctx: &Ctx,
    state: &AppState,
    liens: &Liens,
    max: usize,
    membres: Option<&[i64]>,
) -> ApiResult<Json<Cartes>> {
    ratelimit::passer(&state.debit_recherche, &ctx.user.id).map_err(ApiError::trop_d_appels)?;
    let liens: Vec<&str> = liens.links.split_whitespace().take(max + 1).collect();
    if liens.len() > max {
        return Err(ApiError::bad_request(format!(
            "{max} liens au plus à la fois"
        )));
    }
    // Un lien répété n'est lu qu'une fois.
    let mut lues: HashMap<Cible, Option<Carte>> = HashMap::new();
    let mut cards = Vec::with_capacity(liens.len());
    for lien in liens {
        let Some(cible) = Cible::lire(lien, &state.config.base_url) else {
            cards.push(None);
            continue;
        };
        let lue = match lues.entry(cible) {
            Entry::Occupied(lue) => lue.into_mut(),
            Entry::Vacant(place) => place.insert(carte(ctx, state, cible, membres).await?),
        };
        cards.push(lue.clone());
    }
    Ok(Json(Cartes { cards }))
}

async fn carte(
    ctx: &Ctx,
    state: &AppState,
    cible: Cible,
    membres: Option<&[i64]>,
) -> AppResult<Option<Carte>> {
    let href = cible.href();
    // Outil éteint : sa page est introuvable (`Ctx`), sa carte aussi.
    if registry::module_of_path(&href).is_some_and(|m| ctx.tools.is_cut(m)) {
        return Ok(None);
    }
    let Some((title, espace)) = cible.voir(state, ctx.user.id).await? else {
        return Ok(None);
    };
    let cannot_open = match membres {
        None => None,
        Some(membres) => {
            // Un rendez-vous, un fichier de Temporaire : à leur auteur seul. Le
            // reste, à qui a l'espace, comme le veulent les fonctions des pages.
            let ouverts: Vec<i64> = match (cible, espace) {
                (Cible::Evenement(_), _) | (_, None) => Vec::new(),
                (_, Some(espace)) => {
                    sqlx::query_scalar("SELECT user_id FROM space_access WHERE space_id = ?")
                        .bind(espace)
                        .fetch_all(&state.db)
                        .await?
                }
            };
            let fermes = membres.iter().filter(|m| !ouverts.contains(m));
            Some(fermes.copied().collect())
        }
    };
    Ok(Some(Carte {
        kind: cible.genre(),
        title,
        space: espace
            .and_then(|id| ctx.space_by_id(id))
            .map(|s| s.name.clone()),
        href,
        cannot_open,
    }))
}

/// `GET /messages/api/cards?links=` : pour qui lit. Une lecture : elle marche
/// aussi quand l'essai est fini.
pub(super) async fn lire(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(liens): Query<Liens>,
) -> ApiResult<Json<Cartes>> {
    super::moi(&state, ctx.user.id).await?;
    cartes(&ctx, &state, &liens, LIENS_MAX, None).await
}

/// `GET /messages/api/conversations/{id}/cards?links=` : pour qui va envoyer,
/// avec les membres qui ne pourront pas ouvrir. Tous les membres actifs, sans
/// écarter un compte suspendu ou sans accord : son absence le dirait.
pub(super) async fn avant_envoi(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(liens): Query<Liens>,
) -> ApiResult<Json<Cartes>> {
    super::acces(&state, ctx.user.id, id).await?;
    let membres: Vec<i64> = sqlx::query_scalar(
        "SELECT user_id FROM conversation_membres
          WHERE conversation_id = ? AND etat = 'actif' AND user_id != ? ORDER BY id",
    )
    .bind(id)
    .bind(ctx.user.id)
    .fetch_all(&state.db)
    .await
    .map_err(AppError::from)?;
    cartes(&ctx, &state, &liens, LIENS_ENVOI_MAX, Some(&membres)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seul_un_lien_de_survol_bien_forme_est_lu() {
        let base = "https://survol.test";
        for (lien, attendu) in [
            ("https://survol.test/notes/12", Some(Cible::Note(12))),
            (
                "https://survol.test/e/ecole/files/3?depuis=/files#a",
                Some(Cible::Fichier(3)),
            ),
            ("/tasks/4", Some(Cible::Tache(4))),
            ("/calendar/events/5", Some(Cible::Evenement(5))),
            ("https://autre.test/notes/12", None),
            ("https://survol.test@autre.test/notes/12", None),
            ("https://survol.test.autre.test/notes/12", None),
            ("//autre.test/notes/12", None),
            ("http://survol.test/notes/12", None),
            ("/e/ecole/e/ecole/notes/12", None),
            ("/notes/12/historique", None),
            ("/notes/", None),
            ("/notes/+12", None),
            ("/notes/-12", None),
            ("/notes/99999999999999999999", None),
            ("notes/12", None),
            ("", None),
        ] {
            assert_eq!(Cible::lire(lien, base), attendu, "{lien}");
        }
    }
}
