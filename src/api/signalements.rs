//! `/api/v1/reports` et `/api/v1/blocks` : signaler et bloquer (SPEC,
//! « Signaler et bloquer »). Mêmes fonctions que le site ; les décisions, elles,
//! ne se prennent que sur le site. L'app les sert aussi, sous `/api/app/v1`
//! (`crate::appli::router`).

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use super::{ApiError, ApiResult, ApiUser};
use crate::AppState;
use crate::signalements::{self, Communs, Signalement, Suivi};
use crate::web::AppError;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/reports", get(list_reports).post(create_report))
        .route("/reports/reasons", get(list_reasons))
        .route("/blocks", get(list_blocks))
        .route(
            "/blocks/{user}",
            get(preview_block).put(block).delete(unblock),
        )
}

/// 404 si le signalement est éteint (`SIGNALEMENT_ACTIF`) : l'app monte ces
/// routes d'office, l'API seulement quand il est allumé.
fn allume(state: &AppState) -> ApiResult<()> {
    if state.config.signalement {
        Ok(())
    } else {
        Err(AppError::NotFound.into())
    }
}

#[derive(Serialize)]
pub(crate) struct Reason {
    id: &'static str,
    label: &'static str,
}

/// `GET /api/v1/reports/reasons` : les motifs, dans l'ordre d'affichage.
pub(crate) async fn list_reasons(
    _user: ApiUser,
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<Reason>>> {
    allume(&state)?;
    Ok(Json(
        signalements::MOTIFS
            .iter()
            .map(|&(id, label)| Reason { id, label })
            .collect(),
    ))
}

/// `GET /api/v1/reports` : mes signalements et leur état.
pub(crate) async fn list_reports(
    user: ApiUser,
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<Suivi>>> {
    allume(&state)?;
    Ok(Json(
        signalements::mes_signalements(&state.db, user.id).await?,
    ))
}

#[derive(Deserialize)]
pub(crate) struct NewReport {
    /// `note`, `space`, `person`, `message` ou `conversation`.
    #[serde(rename = "type")]
    kind: String,
    id: i64,
    reason: String,
    #[serde(default)]
    excerpt: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    notify_school: bool,
    /// Accord pour que le référent de l'école lise `text`.
    #[serde(default)]
    school_reads: bool,
}

/// `POST /api/v1/reports` : 201, même si la chose était déjà signalée. Contre
/// un administrateur de Survol : 400 sans `school_reads`, avec dans
/// `school_reads` le texte à montrer avant de redemander.
pub(crate) async fn create_report(
    user: ApiUser,
    State(state): State<AppState>,
    payload: Result<Json<NewReport>, JsonRejection>,
) -> ApiResult<StatusCode> {
    allume(&state)?;
    let Json(new) = payload?;
    let genre = match new.kind.as_str() {
        "note" => "note",
        "space" => "espace",
        "person" => "profil",
        "message" => "message",
        "conversation" => "conversation",
        _ => {
            return Err(ApiError::bad_request(
                "type : note, space, person, message ou conversation",
            ));
        }
    };
    let form = Signalement {
        motif: new.reason,
        passage: new.excerpt,
        texte: new.text,
        ecole: new.notify_school.then(String::new),
        accord: new.school_reads.then(String::new),
    };
    signalements::signaler(&state, user.id, genre, new.id, &form).await??;
    Ok(StatusCode::CREATED)
}

#[derive(Serialize)]
pub(crate) struct Blocked {
    id: i64,
    name: String,
}

/// `GET /api/v1/blocks` : les personnes que j'ai bloquées.
pub(crate) async fn list_blocks(
    user: ApiUser,
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<Blocked>>> {
    allume(&state)?;
    Ok(Json(
        signalements::bloques(&state.db, user.id)
            .await?
            .into_iter()
            .map(|(id, name)| Blocked { id, name })
            .collect(),
    ))
}

#[derive(Serialize)]
pub(crate) struct Preview {
    name: String,
    spaces: Communs,
}

/// `GET /api/v1/blocks/{user}` : ce que le blocage changerait, à montrer
/// avant de confirmer.
pub(crate) async fn preview_block(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<Preview>> {
    allume(&state)?;
    let (name, spaces) = signalements::avant_blocage(&state.db, user.id, id).await?;
    Ok(Json(Preview { name, spaces }))
}

/// `PUT /api/v1/blocks/{user}`
pub(crate) async fn block(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    allume(&state)?;
    signalements::bloquer(&state.db, user.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /api/v1/blocks/{user}`
pub(crate) async fn unblock(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    allume(&state)?;
    signalements::debloquer(&state.db, user.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
