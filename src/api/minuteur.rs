//! API, lot « minuteur » (SPEC, « Minuteur de travail ») : l'état de la
//! séance, démarrer, pause, reprendre, arrêter, prolonger, « fait », et le
//! bilan de la semaine. Mêmes fonctions que le site (`crate::minuteur`),
//! mêmes refus. Le module est celui du compte : coupé, ces routes répondent
//! 404 (`module_of_path`). Le reste de la séance est calculé par le serveur ;
//! l'app n'a qu'à le décompter. Absent du connecteur Claude.

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;

use super::{ApiError, ApiResult, ApiUser};
use crate::AppState;
use crate::minuteur::{self, Bilan, Depart, EtatOut, Refus};
use crate::time;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/minuteur", get(etat))
        .route("/minuteur/start", post(start))
        .route("/minuteur/pause", post(pause))
        .route("/minuteur/resume", post(resume))
        .route("/minuteur/stop", post(stop))
        .route("/minuteur/extend", post(extend))
        .route("/minuteur/done", post(done))
        .route("/minuteur/week", get(week))
}

fn api(refus: Refus) -> ApiError {
    match refus {
        Refus::Introuvable => ApiError::not_found("séance ou tâche"),
        Refus::Invalide(m) => ApiError::bad_request(m),
        Refus::Conflit(m) => ApiError::new(StatusCode::CONFLICT, m),
        Refus::Interne(e) => ApiError::internal(e),
    }
}

async fn courant(state: &AppState, user: &ApiUser) -> ApiResult<Json<EtatOut>> {
    Ok(Json(minuteur::etat(&state.db, user.id).await?))
}

/// `GET /api/v1/minuteur` : la séance en cours (`session`), ou `null`.
pub(crate) async fn etat(user: ApiUser, State(state): State<AppState>) -> ApiResult<Json<EtatOut>> {
    courant(&state, &user).await
}

#[derive(Deserialize)]
pub(crate) struct StartBody {
    /// Une tâche du compte. Absent : une séance sans tâche.
    task_id: Option<i64>,
    /// Espace d'une séance sans tâche (`perso`, `ecole`…) ; absent : le premier.
    space: Option<String>,
    /// 25 par défaut, de 1 à 180.
    minutes: Option<i64>,
    /// Pause qui suit : 5 par défaut, de 1 à 30.
    break_minutes: Option<i64>,
}

/// `POST /api/v1/minuteur/start` `{"task_id"?, "space"?, "minutes"?, "break_minutes"?}`
pub(crate) async fn start(
    user: ApiUser,
    State(state): State<AppState>,
    payload: Result<Json<StartBody>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<EtatOut>)> {
    let Json(body) = payload?;
    let space_id = match (body.task_id, body.space.as_deref()) {
        (Some(_), _) => None,
        (None, Some(slug)) => Some(user.space(slug)?.id),
        (None, None) => user.spaces.first().map(|s| s.id),
    };
    let depart = Depart {
        task_id: body.task_id,
        space_id,
        minutes: body.minutes.unwrap_or(minuteur::DUREE_DEFAUT),
        pause_min: body.break_minutes.unwrap_or(minuteur::PAUSE_DEFAUT),
    };
    minuteur::demarrer(&state.db, user.id, &depart, time::now())
        .await
        .map_err(api)?;
    Ok((StatusCode::CREATED, courant(&state, &user).await?))
}

/// `POST /api/v1/minuteur/pause` : suspend (sans effet si elle l'est déjà).
pub(crate) async fn pause(
    user: ApiUser,
    State(state): State<AppState>,
) -> ApiResult<Json<EtatOut>> {
    minuteur::pauser(&state.db, user.id, time::now())
        .await
        .map_err(api)?;
    courant(&state, &user).await
}

/// `POST /api/v1/minuteur/resume`
pub(crate) async fn resume(
    user: ApiUser,
    State(state): State<AppState>,
) -> ApiResult<Json<EtatOut>> {
    minuteur::reprendre(&state.db, user.id, time::now())
        .await
        .map_err(api)?;
    courant(&state, &user).await
}

/// `POST /api/v1/minuteur/stop` : arrête (le travail fait est gardé s'il dure
/// au moins 60 s) ou passe la pause.
pub(crate) async fn stop(user: ApiUser, State(state): State<AppState>) -> ApiResult<Json<EtatOut>> {
    minuteur::arreter(&state.db, user.id, time::now())
        .await
        .map_err(api)?;
    courant(&state, &user).await
}

#[derive(Deserialize)]
pub(crate) struct ExtendQuery {
    /// 5 par défaut, de 1 à 60.
    minutes: Option<i64>,
}

/// `POST /api/v1/minuteur/extend?minutes=5` : prolonge, ou reprend le travail
/// pendant la pause.
pub(crate) async fn extend(
    user: ApiUser,
    State(state): State<AppState>,
    query: Result<Query<ExtendQuery>, QueryRejection>,
) -> ApiResult<Json<EtatOut>> {
    let Query(query) = query?;
    minuteur::prolonger(&state.db, user.id, time::now(), query.minutes.unwrap_or(5))
        .await
        .map_err(api)?;
    courant(&state, &user).await
}

/// `POST /api/v1/minuteur/done` : « Fait ? », oui. Coche la tâche de la séance.
pub(crate) async fn done(user: ApiUser, State(state): State<AppState>) -> ApiResult<Json<EtatOut>> {
    minuteur::fait(&state.db, user.id, time::now())
        .await
        .map_err(api)?;
    courant(&state, &user).await
}

#[derive(Deserialize)]
pub(crate) struct WeekQuery {
    /// Un jour `AAAA-MM-JJ` de la semaine voulue ; absent : cette semaine.
    date: Option<String>,
}

/// `GET /api/v1/minuteur/week?date=` : le temps par tâche et par espace, du
/// lundi au dimanche (heure de Paris).
pub(crate) async fn week(
    user: ApiUser,
    State(state): State<AppState>,
    query: Result<Query<WeekQuery>, QueryRejection>,
) -> ApiResult<Json<Bilan>> {
    let Query(query) = query?;
    let lundi = minuteur::lundi_de(query.date.as_deref()).map_err(api)?;
    Ok(Json(minuteur::bilan(&state.db, user.id, lundi).await?))
}
