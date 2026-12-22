//! API, module Candidatures (SPEC, « Candidatures ») : lister, lire, créer,
//! modifier (dont l'étape : le glisser de l'app) et effacer. Les mêmes
//! vérifications que le site (`candidatures::verifier`). Fichiers joints,
//! tâche de relance et événement d'entretien restent au site pour l'instant.
//!
//! Un compte qui n'a pas allumé le module reçoit 404 (`module_of_path`), un
//! compte qui l'a coupé aussi ; jamais la candidature d'un autre compte.

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use super::{ApiError, ApiResult, ApiUser};
use crate::AppState;
use crate::candidatures::{self, Candidature, Saisie, Valide};
use crate::time;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/candidatures", get(list).post(create))
        .route("/candidatures/{id}", get(read).patch(update).delete(remove))
}

#[derive(Serialize)]
pub(crate) struct CandidatureOut {
    id: i64,
    organisme: String,
    poste: String,
    lien: String,
    /// `a_envoyer`, `envoyee`, `entretien` ou `reponse`.
    etape: String,
    envoye_le: Option<String>,
    entretien_le: Option<String>,
    entretien_a: Option<String>,
    reponse_le: Option<String>,
    relance_le: Option<String>,
    contact_nom: String,
    contact_email: String,
    note: String,
    /// Envoyée sans réponse depuis 10 jours ou plus (« À relancer »).
    a_relancer: bool,
    jours_sans_reponse: Option<i64>,
}

fn sortie(c: Candidature) -> CandidatureOut {
    let jours = candidatures::jours_sans_reponse(&c, time::paris_date(time::now()));
    CandidatureOut {
        id: c.id,
        organisme: c.organisme,
        poste: c.poste,
        lien: c.lien,
        etape: c.etape,
        envoye_le: c.envoye_le,
        entretien_le: c.entretien_le,
        entretien_a: c.entretien_a,
        reponse_le: c.reponse_le,
        relance_le: c.relance_le,
        contact_nom: c.contact_nom,
        contact_email: c.contact_email,
        note: c.note,
        a_relancer: jours.is_some(),
        jours_sans_reponse: jours,
    }
}

/// Les champs d'un `PATCH` : ceux qui manquent ne changent pas ; une chaîne
/// vide efface un champ facultatif.
#[derive(Deserialize, Default)]
pub(crate) struct Changes {
    organisme: Option<String>,
    poste: Option<String>,
    lien: Option<String>,
    etape: Option<String>,
    envoye_le: Option<String>,
    entretien_le: Option<String>,
    entretien_a: Option<String>,
    reponse_le: Option<String>,
    contact_nom: Option<String>,
    contact_email: Option<String>,
    note: Option<String>,
}

impl Changes {
    fn appliquer(self, mut s: Saisie) -> Saisie {
        let mettre = |champ: &mut String, nouveau: Option<String>| {
            if let Some(n) = nouveau {
                *champ = n;
            }
        };
        mettre(&mut s.organisme, self.organisme);
        mettre(&mut s.poste, self.poste);
        mettre(&mut s.lien, self.lien);
        mettre(&mut s.etape, self.etape);
        mettre(&mut s.envoye_le, self.envoye_le);
        mettre(&mut s.entretien_le, self.entretien_le);
        mettre(&mut s.entretien_a, self.entretien_a);
        mettre(&mut s.reponse_le, self.reponse_le);
        mettre(&mut s.contact_nom, self.contact_nom);
        mettre(&mut s.contact_email, self.contact_email);
        mettre(&mut s.note, self.note);
        s
    }
}

/// Une saisie vérifiée et complétée (une étape avancée a sa date).
fn valider(saisie: &Saisie) -> ApiResult<Valide> {
    let mut valide = candidatures::verifier(saisie).map_err(ApiError::bad_request)?;
    let jour = time::paris_date(time::now()).format("%Y-%m-%d").to_string();
    candidatures::completer(&mut valide, &jour);
    Ok(valide)
}

/// `GET /api/v1/candidatures`
async fn list(
    user: ApiUser,
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<CandidatureOut>>> {
    user.open("candidatures")?;
    let toutes = candidatures::toutes(&state.db, user.id).await?;
    Ok(Json(toutes.into_iter().map(sortie).collect()))
}

/// `GET /api/v1/candidatures/{id}`
async fn read(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<CandidatureOut>> {
    user.open("candidatures")?;
    let c = candidatures::une(&state.db, user.id, id)
        .await?
        .ok_or_else(|| ApiError::not_found("candidature"))?;
    Ok(Json(sortie(c)))
}

/// `POST /api/v1/candidatures` `{"organisme": "Acme", "poste": "Alternance", "etape": "envoyee"}`
async fn create(
    user: ApiUser,
    State(state): State<AppState>,
    payload: Result<Json<Saisie>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<CandidatureOut>)> {
    user.open("candidatures")?;
    user.ecriture()?;
    let Json(saisie) = payload?;
    let valide = valider(&saisie)?;
    let id = candidatures::creer(&state.db, user.id, &valide).await?;
    let c = candidatures::une(&state.db, user.id, id)
        .await?
        .ok_or_else(|| ApiError::not_found("candidature"))?;
    Ok((StatusCode::CREATED, Json(sortie(c))))
}

/// `PATCH /api/v1/candidatures/{id}` `{"etape": "entretien", "entretien_le": "2026-12-20"}`
async fn update(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    payload: Result<Json<Changes>, JsonRejection>,
) -> ApiResult<Json<CandidatureOut>> {
    user.open("candidatures")?;
    user.ecriture()?;
    let Json(changes) = payload?;
    let actuelle = candidatures::une(&state.db, user.id, id)
        .await?
        .ok_or_else(|| ApiError::not_found("candidature"))?;
    let valide = valider(&changes.appliquer(Saisie::de(&actuelle)))?;
    if !candidatures::remplacer(&state.db, user.id, id, &valide).await? {
        return Err(ApiError::not_found("candidature"));
    }
    let c = candidatures::une(&state.db, user.id, id)
        .await?
        .ok_or_else(|| ApiError::not_found("candidature"))?;
    Ok(Json(sortie(c)))
}

/// `DELETE /api/v1/candidatures/{id}`
async fn remove(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    user.open("candidatures")?;
    user.ecriture()?;
    if !candidatures::effacer(&state.db, user.id, id).await? {
        return Err(ApiError::not_found("candidature"));
    }
    Ok(StatusCode::NO_CONTENT)
}
