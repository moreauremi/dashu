//! Les deux routes publiques de la validation : `GET` et `POST
//! /validation/<id>`. Sans session, sans cookie, sans jeton CSRF : la
//! sécurité vient de la signature, que l'hôte vérifie (SPEC, « dashu :
//! relais et notifications »). Hors de la couche des pages d'erreur : une
//! erreur reste une ligne de texte, avec son en-tête CORS, pour que la page
//! (autre origine) puisse la lire.

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use tower_governor::GovernorError;

use super::{Issue, MAX_REPONSE, ORIGIN, Reponse, id_valide, repondre};
use crate::AppState;
use crate::time;

pub fn router() -> Router<AppState> {
    Router::new().route("/validation/{id}", get(lire).post(repondre_page))
}

/// Une réponse que la page de validation peut lire (CORS), jamais gardée en
/// cache.
fn reponse(status: StatusCode, content_type: &'static str, body: impl Into<Body>) -> Response {
    let mut response = (status, body.into()).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static(ORIGIN),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn texte(status: StatusCode, message: &'static str) -> Response {
    reponse(status, "text/plain; charset=utf-8", message)
}

/// 429 : le même en-tête CORS, pour que la page le lise.
pub fn too_many_requests(_: GovernorError) -> Response {
    texte(
        StatusCode::TOO_MANY_REQUESTS,
        "Trop de requêtes, réessaie dans une minute.",
    )
}

/// `GET /validation/<id>` : les octets déposés, exactement. 404 pour un id
/// inconnu, annulé ou expiré.
async fn lire(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    let introuvable = || texte(StatusCode::NOT_FOUND, "Demande introuvable.");
    if !id_valide(&id) {
        return introuvable();
    }
    let now = time::now();
    match sqlx::query_scalar!(
        "SELECT octets FROM validations
         WHERE id = ? AND statut NOT IN ('annulee', 'expiree') AND expire_le > ?",
        id,
        now
    )
    .fetch_optional(&state.db)
    .await
    {
        Ok(Some(octets)) => reponse(StatusCode::OK, "application/json", octets),
        Ok(None) => introuvable(),
        Err(error) => {
            tracing::error!("validation : lecture impossible ({error})");
            texte(StatusCode::INTERNAL_SERVER_ERROR, "Erreur du serveur.")
        }
    }
}

/// `POST /validation/<id>` : la réponse de la page, `text/plain` (une requête
/// « simple » : pas de pré-vol). 8 Kio au plus, une seule réponse par demande.
async fn repondre_page(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Body,
) -> Response {
    if !id_valide(&id) {
        return texte(StatusCode::NOT_FOUND, "Demande introuvable.");
    }
    let Ok(octets) = axum::body::to_bytes(body, MAX_REPONSE).await else {
        return texte(StatusCode::PAYLOAD_TOO_LARGE, "Réponse trop grosse.");
    };
    let Ok(parsed) = serde_json::from_slice::<Reponse>(&octets) else {
        return texte(StatusCode::BAD_REQUEST, "Réponse illisible.");
    };
    match repondre(&state.db, &id, &parsed, time::now()).await {
        Ok(Issue::Acceptee) => reponse(StatusCode::NO_CONTENT, "text/plain", Body::empty()),
        Ok(Issue::Introuvable) => texte(StatusCode::NOT_FOUND, "Demande introuvable."),
        Ok(Issue::Deja) => texte(
            StatusCode::CONFLICT,
            "Cette demande a déjà reçu sa réponse.",
        ),
        Ok(Issue::MauvaisGenre) => texte(StatusCode::BAD_REQUEST, "Réponse d'un autre genre."),
        Ok(Issue::Invalide(pourquoi)) => texte(StatusCode::BAD_REQUEST, pourquoi),
        Err(error) => {
            tracing::error!("validation : réponse impossible ({error:#})");
            texte(StatusCode::INTERNAL_SERVER_ERROR, "Erreur du serveur.")
        }
    }
}
