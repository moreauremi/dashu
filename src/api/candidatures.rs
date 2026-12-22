//! API, module Candidatures (SPEC, « Candidatures ») : lister, lire, créer,
//! modifier (dont `stage` : le glisser de l'app) et effacer. Les mêmes
//! vérifications que le site (`candidatures::verifier`). Clés et étapes en
//! anglais, comme les tâches ; l'adresse et la base gardent le français. Fichiers joints,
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

/// Les étapes de l'API (anglais, comme `todo`/`doing`/`done` des tâches) et leur valeur en base.
const STAGES: [(&str, &str); 4] = [
    ("to_send", "a_envoyer"),
    ("sent", "envoyee"),
    ("interview", "entretien"),
    ("answered", "reponse"),
];

fn stage_out(etape: &str) -> String {
    STAGES
        .iter()
        .find(|(_, base)| *base == etape)
        .map_or(etape, |(api, _)| *api)
        .to_string()
}

fn stage_in(stage: &str) -> ApiResult<String> {
    STAGES
        .iter()
        .find(|(api, _)| *api == stage)
        .map(|(_, base)| base.to_string())
        .ok_or_else(|| {
            ApiError::bad_request("stage inconnu : to_send, sent, interview ou answered")
        })
}

#[derive(Serialize)]
pub(crate) struct CandidatureOut {
    id: i64,
    organization: String,
    position: String,
    link: String,
    /// `to_send`, `sent`, `interview` ou `answered`.
    stage: String,
    sent_on: Option<String>,
    interview_on: Option<String>,
    /// `HH:MM`.
    interview_at: Option<String>,
    answered_on: Option<String>,
    follow_up_on: Option<String>,
    contact_name: String,
    contact_email: String,
    note: String,
    /// Envoyée sans réponse depuis 10 jours ou plus (« À relancer »).
    needs_follow_up: bool,
    days_without_answer: Option<i64>,
}

fn sortie(c: Candidature) -> CandidatureOut {
    let jours = candidatures::jours_sans_reponse(&c, time::paris_date(time::now()));
    CandidatureOut {
        id: c.id,
        organization: c.organisme,
        position: c.poste,
        link: c.lien,
        stage: stage_out(&c.etape),
        sent_on: c.envoye_le,
        interview_on: c.entretien_le,
        interview_at: c.entretien_a,
        answered_on: c.reponse_le,
        follow_up_on: c.relance_le,
        contact_name: c.contact_nom,
        contact_email: c.contact_email,
        note: c.note,
        needs_follow_up: jours.is_some(),
        days_without_answer: jours,
    }
}

/// Le corps d'un `POST` : les champs qui manquent restent vides.
#[derive(Deserialize, Default)]
pub(crate) struct NewCandidature {
    #[serde(default)]
    organization: String,
    #[serde(default)]
    position: String,
    #[serde(default)]
    link: String,
    /// Vide : `to_send`.
    #[serde(default)]
    stage: String,
    #[serde(default)]
    sent_on: String,
    #[serde(default)]
    interview_on: String,
    #[serde(default)]
    interview_at: String,
    #[serde(default)]
    answered_on: String,
    #[serde(default)]
    contact_name: String,
    #[serde(default)]
    contact_email: String,
    #[serde(default)]
    note: String,
}

impl NewCandidature {
    fn saisie(self) -> ApiResult<Saisie> {
        let etape = if self.stage.is_empty() {
            String::new()
        } else {
            stage_in(&self.stage)?
        };
        Ok(Saisie {
            organisme: self.organization,
            poste: self.position,
            lien: self.link,
            etape,
            envoye_le: self.sent_on,
            entretien_le: self.interview_on,
            entretien_a: self.interview_at,
            reponse_le: self.answered_on,
            contact_nom: self.contact_name,
            contact_email: self.contact_email,
            note: self.note,
        })
    }
}

/// Les champs d'un `PATCH` : ceux qui manquent ne changent pas ; une chaîne
/// vide efface un champ facultatif.
#[derive(Deserialize, Default)]
pub(crate) struct Changes {
    organization: Option<String>,
    position: Option<String>,
    link: Option<String>,
    stage: Option<String>,
    sent_on: Option<String>,
    interview_on: Option<String>,
    interview_at: Option<String>,
    answered_on: Option<String>,
    contact_name: Option<String>,
    contact_email: Option<String>,
    note: Option<String>,
}

impl Changes {
    fn appliquer(self, mut s: Saisie) -> ApiResult<Saisie> {
        let mettre = |champ: &mut String, nouveau: Option<String>| {
            if let Some(n) = nouveau {
                *champ = n;
            }
        };
        mettre(&mut s.organisme, self.organization);
        mettre(&mut s.poste, self.position);
        mettre(&mut s.lien, self.link);
        if let Some(stage) = self.stage {
            s.etape = stage_in(&stage)?;
        }
        mettre(&mut s.envoye_le, self.sent_on);
        mettre(&mut s.entretien_le, self.interview_on);
        mettre(&mut s.entretien_a, self.interview_at);
        mettre(&mut s.reponse_le, self.answered_on);
        mettre(&mut s.contact_nom, self.contact_name);
        mettre(&mut s.contact_email, self.contact_email);
        mettre(&mut s.note, self.note);
        Ok(s)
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
pub(crate) async fn list(
    user: ApiUser,
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<CandidatureOut>>> {
    user.open("candidatures")?;
    let toutes = candidatures::toutes(&state.db, user.id).await?;
    Ok(Json(toutes.into_iter().map(sortie).collect()))
}

/// `GET /api/v1/candidatures/{id}`
pub(crate) async fn read(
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

/// `POST /api/v1/candidatures` `{"organization": "Acme", "position": "Alternance", "stage": "sent"}`
pub(crate) async fn create(
    user: ApiUser,
    State(state): State<AppState>,
    payload: Result<Json<NewCandidature>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<CandidatureOut>)> {
    user.open("candidatures")?;
    user.ecriture()?;
    let Json(corps) = payload?;
    let valide = valider(&corps.saisie()?)?;
    let id = candidatures::creer(&state.db, user.id, &valide).await?;
    let c = candidatures::une(&state.db, user.id, id)
        .await?
        .ok_or_else(|| ApiError::not_found("candidature"))?;
    Ok((StatusCode::CREATED, Json(sortie(c))))
}

/// `PATCH /api/v1/candidatures/{id}` `{"stage": "interview", "interview_on": "2026-12-20"}`
pub(crate) async fn update(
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
    let valide = valider(&changes.appliquer(Saisie::de(&actuelle))?)?;
    if !candidatures::remplacer(&state.db, user.id, id, &valide).await? {
        return Err(ApiError::not_found("candidature"));
    }
    let c = candidatures::une(&state.db, user.id, id)
        .await?
        .ok_or_else(|| ApiError::not_found("candidature"))?;
    Ok(Json(sortie(c)))
}

/// `DELETE /api/v1/candidatures/{id}`
pub(crate) async fn remove(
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
