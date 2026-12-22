//! API, lot « révisions » : les paquets, les fiches et la séance du jour, pour
//! l'app iPhone. Mêmes règles, mêmes limites et mêmes refus que les pages
//! (`crate::revisions`) ; un module coupé répond 404 (`ApiUser`), comme un
//! identifiant interdit. Rien ici n'est dans le connecteur Claude (`/mcp`).

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use super::{ApiError, ApiResult, ApiUser};
use crate::AppState;
use crate::revisions::{self, PAR_SEANCE, aujourdhui};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/revisions/paquets", get(list_paquets).post(create_paquet))
        .route(
            "/revisions/paquets/{id}",
            patch(update_paquet).delete(delete_paquet),
        )
        .route(
            "/revisions/paquets/{id}/cartes",
            get(list_cartes).post(create_carte),
        )
        .route(
            "/revisions/cartes/{id}",
            patch(update_carte).delete(delete_carte),
        )
        .route("/revisions/seance", get(seance))
        .route("/revisions/cartes/{id}/reponse", post(repondre))
}

#[derive(Serialize)]
pub(crate) struct PaquetOut {
    id: i64,
    nom: String,
    /// Identifiant court de l'espace (`perso`, `ecole`…).
    space: String,
    /// Fiches du paquet.
    cartes: i64,
    /// Fiches échues pour ce compte.
    dues: i64,
    /// Fiches que ce compte n'a jamais répondues.
    nouvelles: i64,
}

#[derive(Serialize)]
pub(crate) struct CarteOut {
    id: i64,
    paquet: i64,
    question: String,
    reponse: String,
    /// 0 : ratée à la dernière réponse ; 1 à 5 : l'intervalle atteint ;
    /// `null` : jamais répondue par ce compte.
    etape: Option<i64>,
    /// `AAAA-MM-JJ`, ou `null`.
    echeance: Option<String>,
}

impl From<revisions::Carte> for CarteOut {
    fn from(c: revisions::Carte) -> Self {
        Self {
            id: c.id,
            paquet: c.paquet_id,
            question: c.question,
            reponse: c.reponse,
            etape: c.etape,
            echeance: c.echeance,
        }
    }
}

fn paquet_out(user: &ApiUser, p: revisions::Paquet) -> PaquetOut {
    PaquetOut {
        id: p.id,
        nom: p.nom,
        space: user.slug_of(p.space_id),
        cartes: p.total,
        dues: p.dues,
        nouvelles: p.nouvelles,
    }
}

/// Le paquet tel que le compte le voit (ses compteurs à lui).
async fn lire_paquet(state: &AppState, user: &ApiUser, id: i64) -> ApiResult<PaquetOut> {
    let base = revisions::paquet_de(&state.db, user.id, id).await?;
    revisions::paquets(&state.db, user.id, Some(base.space_id), aujourdhui())
        .await?
        .into_iter()
        .find(|p| p.id == id)
        .map(|p| paquet_out(user, p))
        .ok_or_else(|| ApiError::not_found("paquet"))
}

#[derive(Deserialize)]
pub(crate) struct Filtre {
    space: Option<String>,
    limit: Option<usize>,
}

/// `GET /api/v1/revisions/paquets?space=ecole` : sans `space`, les paquets de
/// tous les espaces (hors archivés).
async fn list_paquets(
    user: ApiUser,
    State(state): State<AppState>,
    query: Result<Query<Filtre>, QueryRejection>,
) -> ApiResult<Json<Vec<PaquetOut>>> {
    let Query(query) = query?;
    let scope = user.space_filter(query.space.as_deref())?;
    let liste = revisions::paquets(&state.db, user.id, scope, aujourdhui()).await?;
    Ok(Json(
        liste.into_iter().map(|p| paquet_out(&user, p)).collect(),
    ))
}

#[derive(Deserialize)]
pub(crate) struct NewPaquet {
    space: String,
    nom: String,
}

/// `POST /api/v1/revisions/paquets` `{"space": "ecole", "nom": "Réseaux"}`
async fn create_paquet(
    user: ApiUser,
    State(state): State<AppState>,
    payload: Result<Json<NewPaquet>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<PaquetOut>)> {
    let Json(body) = payload?;
    let espace = user.space(&body.space)?.id;
    let id = revisions::creer_paquet(&state.db, user.id, espace, &body.nom).await?;
    Ok((
        StatusCode::CREATED,
        Json(lire_paquet(&state, &user, id).await?),
    ))
}

#[derive(Deserialize)]
pub(crate) struct PaquetChanges {
    nom: Option<String>,
    /// Déplacer le paquet vers cet espace : c'est ainsi qu'on le partage.
    space: Option<String>,
}

/// `PATCH /api/v1/revisions/paquets/{id}` `{"nom"?: "…", "space"?: "ecole"}`
async fn update_paquet(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    payload: Result<Json<PaquetChanges>, JsonRejection>,
) -> ApiResult<Json<PaquetOut>> {
    let Json(changes) = payload?;
    if changes.nom.is_none() && changes.space.is_none() {
        return Err(ApiError::bad_request("rien à changer : nom ou space"));
    }
    revisions::paquet_de(&state.db, user.id, id).await?;
    if let Some(nom) = changes.nom.as_deref() {
        revisions::renommer_paquet(&state.db, user.id, id, nom).await?;
    }
    if let Some(space) = changes.space.as_deref() {
        let espace = user.space(space)?.id;
        revisions::deplacer_paquet(&state.db, user.id, id, espace).await?;
    }
    Ok(Json(lire_paquet(&state, &user, id).await?))
}

/// `DELETE /api/v1/revisions/paquets/{id}` : définitif (ses fiches et la
/// progression de tous ses membres partent avec).
async fn delete_paquet(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    revisions::supprimer_paquet(&state.db, user.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/v1/revisions/paquets/{id}/cartes`
async fn list_cartes(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<Vec<CarteOut>>> {
    revisions::paquet_de(&state.db, user.id, id).await?;
    let cartes = revisions::cartes_du_paquet(&state.db, user.id, id).await?;
    Ok(Json(cartes.into_iter().map(CarteOut::from).collect()))
}

#[derive(Deserialize)]
pub(crate) struct NewCarte {
    question: String,
    reponse: String,
}

/// `POST /api/v1/revisions/paquets/{id}/cartes` `{"question": "…", "reponse": "…"}`
async fn create_carte(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    payload: Result<Json<NewCarte>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<CarteOut>)> {
    let Json(body) = payload?;
    let carte =
        revisions::ajouter_carte(&state.db, user.id, id, &body.question, &body.reponse).await?;
    let carte = revisions::carte_de(&state.db, user.id, carte).await?;
    Ok((StatusCode::CREATED, Json(carte.into())))
}

#[derive(Deserialize)]
pub(crate) struct CarteChanges {
    question: Option<String>,
    reponse: Option<String>,
}

/// `PATCH /api/v1/revisions/cartes/{id}` `{"question"?: "…", "reponse"?: "…"}`
async fn update_carte(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    payload: Result<Json<CarteChanges>, JsonRejection>,
) -> ApiResult<Json<CarteOut>> {
    let Json(changes) = payload?;
    if changes.question.is_none() && changes.reponse.is_none() {
        return Err(ApiError::bad_request(
            "rien à changer : question ou reponse",
        ));
    }
    let carte = revisions::carte_de(&state.db, user.id, id).await?;
    let question = changes.question.as_deref().unwrap_or(&carte.question);
    let reponse = changes.reponse.as_deref().unwrap_or(&carte.reponse);
    revisions::modifier_carte(&state.db, user.id, id, question, reponse).await?;
    Ok(Json(
        revisions::carte_de(&state.db, user.id, id).await?.into(),
    ))
}

/// `DELETE /api/v1/revisions/cartes/{id}` : définitif.
async fn delete_carte(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    revisions::supprimer_carte(&state.db, user.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
pub(crate) struct SeanceCarte {
    id: i64,
    /// Nom du paquet.
    paquet: String,
    question: String,
    reponse: String,
    /// À renvoyer tel quel avec la réponse : un double appui n'avance la
    /// fiche qu'une fois.
    vu: i64,
}

#[derive(Serialize)]
pub(crate) struct SeanceOut {
    /// Fiches échues, et nouvelles qu'on proposera aujourd'hui (20 au plus
    /// par jour) : ce qu'il reste à faire.
    echues: i64,
    nouvelles: i64,
    /// Les prochaines fiches dans l'ordre de la séance, 50 au plus.
    cartes: Vec<SeanceCarte>,
}

/// `GET /api/v1/revisions/seance?space=ecole&limit=10` : sans `space`, tous
/// les espaces (hors archivés). La séance ne change rien : seules les
/// réponses écrivent.
async fn seance(
    user: ApiUser,
    State(state): State<AppState>,
    query: Result<Query<Filtre>, QueryRejection>,
) -> ApiResult<Json<SeanceOut>> {
    let Query(query) = query?;
    let scope = user.space_filter(query.space.as_deref())?;
    let s = revisions::seance(&state.db, user.id, scope, aujourdhui()).await?;
    let limite = query.limit.unwrap_or(PAR_SEANCE).min(PAR_SEANCE);
    Ok(Json(SeanceOut {
        echues: s.dues,
        nouvelles: s.nouvelles,
        cartes: s
            .file
            .into_iter()
            .take(limite)
            .map(|c| SeanceCarte {
                id: c.id,
                paquet: c.paquet,
                question: c.question,
                reponse: c.reponse,
                vu: c.vu,
            })
            .collect(),
    }))
}

#[derive(Deserialize)]
pub(crate) struct ReponseBody {
    /// `true` : « Je savais » ; `false` : « À revoir ».
    sait: bool,
    /// Le `vu` de la fiche dans la séance (0 si absent).
    #[serde(default)]
    vu: i64,
}

#[derive(Serialize)]
pub(crate) struct ReponseOut {
    /// `false` : la fiche avait déjà été répondue depuis ce `vu`, rien n'a changé.
    enregistree: bool,
}

/// `POST /api/v1/revisions/cartes/{id}/reponse` `{"sait": true, "vu": 0}`
async fn repondre(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    payload: Result<Json<ReponseBody>, JsonRejection>,
) -> ApiResult<Json<ReponseOut>> {
    let Json(body) = payload?;
    let enregistree = revisions::repondre(
        &state.db,
        user.id,
        id,
        body.sait,
        body.vu,
        aujourdhui(),
        crate::time::now(),
    )
    .await?;
    Ok(Json(ReponseOut { enregistree }))
}
