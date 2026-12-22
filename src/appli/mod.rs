//! La porte de l'app iPhone (ios/ARCHITECTURE.md § 2 et § 3), pour tout compte,
//! école comprise.
//!
//! * [`connexion`] : la page « Ouvrir Survol sur cet iPhone », qui donne un code.
//! * [`jetons`] : le code contre des jetons, leur renouvellement, leur retrait.
//! * [`garde`] : seul un jeton d'app ouvre `/api/app/v1`, et il n'ouvre rien
//!   d'autre. Les handlers sont ceux de l'API, choisis un à un : ce qui n'est
//!   pas écrit dans [`router`] n'existe pas pour l'app.
//! * [`compte`] : le compte réglé depuis l'app (mot de passe, appareils,
//!   suppression…).
//! * [`editeur`] : la session bridée de l'éditeur, et ses pages ([`note`],
//!   [`tableaux`], qui porte aussi l'API des tableaux).
//!
//! L'app s'ouvre école par école ([`regler`]) ; `APP_IOS=off` la coupe toute
//! entière (503, personne n'est déconnecté).

mod compte;
pub mod connexion;
pub mod editeur;
pub mod jetons;
pub mod note;
mod tableaux;

use std::net::IpAddr;
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::middleware::{Next, from_fn, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use governor::DefaultKeyedRateLimiter;
use serde::Deserialize;
use serde_json::json;
use sqlx::SqlitePool;

use crate::AppState;
use crate::annonces;
use crate::api::{
    self, ApiError, ApiResult, ApiUser, agenda, candidatures, contenu, espaces, messagerie,
    minuteur, revisions, signalements,
};
use crate::auth::ratelimit;
use crate::oauth::no_store;
use crate::registry;
use crate::settings::modules;
use crate::trash::Kind;
use jetons::Acces;

/// Ce que la porte garde en mémoire (dans `AppState`).
pub struct Porte {
    pub(crate) billets: editeur::Billets,
    /// `/app/jeton`, par adresse IP : 600 d'un coup, puis 10 par seconde. Toute
    /// une école ouvre l'app derrière la même adresse.
    echanges: DefaultKeyedRateLimiter<IpAddr>,
    /// Jetons et codes inconnus, par adresse IP : 100 d'un coup, puis un toutes
    /// les 2 secondes. N'arrête jamais un jeton valable.
    echecs: DefaultKeyedRateLimiter<IpAddr>,
    /// `DELETE /appareils/{id}`, par compte : 10 d'un coup, puis un toutes les
    /// 6 minutes.
    retraits: DefaultKeyedRateLimiter<i64>,
}

impl Default for Porte {
    fn default() -> Self {
        let limite = |burst, ms| {
            DefaultKeyedRateLimiter::keyed(ratelimit::quota(burst, Duration::from_millis(ms)))
        };
        Self {
            billets: Default::default(),
            echanges: limite(600, 100),
            echecs: limite(100, 2000),
            retraits: DefaultKeyedRateLimiter::keyed(ratelimit::quota(
                10,
                Duration::from_secs(360),
            )),
        }
    }
}

impl Porte {
    /// Oublie ceux qui ne se sont plus présentés.
    pub fn retain_recent(&self) {
        self.echanges.retain_recent();
        self.echecs.retain_recent();
        self.retraits.retain_recent();
    }
}

/// Qui appelle `/api/app/v1` : déposé par [`garde`] et par lui seul, lu par
/// l'extracteur `ApiUser`.
#[derive(Clone)]
pub(crate) struct Identite {
    pub compte: i64,
    pub autorisation: i64,
    /// « App Survol · iPhone » : la trace dans la corbeille.
    pub nom: String,
}

pub fn router(state: &AppState) -> Router<AppState> {
    let app = Router::new()
        .route("/moi", get(api::moi))
        .route("/tasks", get(api::list_tasks).post(api::create_task))
        .route(
            "/tasks/{id}",
            get(api::get_task)
                .patch(api::update_task)
                .delete(api::delete_task),
        )
        .route("/tasks/{id}/items", post(api::create_item))
        .route(
            "/tasks/{id}/items/{item}",
            patch(api::update_item).delete(api::delete_item),
        )
        .route("/notes", get(api::list_notes).post(api::create_note))
        .route(
            "/notes/{id}",
            get(api::get_note)
                .patch(api::update_note)
                .delete(api::delete_note),
        )
        .route("/notes/{id}/editeur", post(editeur::demander))
        .route("/calendar", get(api::calendar))
        .route("/calendar/refresh", post(api::refresh_calendar))
        .route("/events", post(agenda::create_event))
        .route(
            "/events/{id}",
            get(agenda::get_event)
                .patch(agenda::update_event)
                .delete(agenda::delete_event),
        )
        .route("/files", get(contenu::list_files))
        .route("/files/stockage", get(contenu::storage))
        .route("/files/uploads", post(contenu::start_upload))
        .route(
            "/files/uploads/{id}",
            put(contenu::upload_chunk).delete(contenu::abandon_upload),
        )
        .route(
            "/files/{id}",
            get(contenu::get_file)
                .patch(contenu::update_file)
                .delete(contenu::delete_file),
        )
        .route("/files/{id}/download", get(contenu::download_file))
        .route("/files/{id}/note", post(contenu::file_to_note))
        .route("/files/{id}/thumb", get(contenu::file_thumb))
        .route("/files/{id}/preview", get(contenu::file_preview))
        .route(
            "/folders",
            get(contenu::list_folders).post(contenu::create_folder),
        )
        .route(
            "/folders/{id}",
            patch(contenu::update_folder).delete(contenu::delete_folder),
        )
        // Un module que chaque compte allume : éteint, 404 (`ApiUser`).
        .route("/tableaux", get(tableaux::lister).post(tableaux::creer))
        .route(
            "/tableaux/{id}",
            patch(tableaux::renommer).delete(tableaux::supprimer),
        )
        .route("/tableaux/{id}/editeur", post(tableaux::demander))
        .route("/trash", get(contenu::list_trash))
        .route("/trash/{kind}/{id}/restore", post(restaurer))
        .route("/spaces", get(espaces::list_spaces))
        .route(
            "/spaces/{slug}",
            get(espaces::read_space).patch(espaces::update_space),
        )
        .route("/spaces/{slug}/dashboard", get(espaces::read_dashboard))
        .route("/spaces/{slug}/tools", get(espaces::read_tools))
        .route(
            "/settings",
            get(espaces::read_settings).patch(espaces::update_settings),
        )
        .route(
            "/settings/avatar",
            get(espaces::read_avatar)
                .put(espaces::put_avatar)
                .delete(espaces::delete_avatar),
        )
        // Le compte : ouvert aussi en lecture seule (`compte::Titulaire`).
        .route("/compte", get(compte::lire))
        .route("/compte/nom-utilisateur", put(compte::nommer))
        .route("/compte/visibilite", patch(compte::regler_visibilite))
        .route("/compte/mot-de-passe", post(compte::changer_mot_de_passe))
        .route("/compte/suppression", post(compte::supprimer))
        .route("/appareils", get(compte::lister_appareils))
        .route("/appareils/{id}", delete(compte::retirer_appareil))
        // Annonces de l'administrateur (`crate::annonces`).
        .route("/annonces", get(annonces::app_liste))
        .route("/annonces/{id}/lue", post(annonces::app_lue))
        // Signaler et bloquer (404 tant que c'est éteint).
        .route(
            "/reports",
            get(signalements::list_reports).post(signalements::create_report),
        )
        .route("/reports/reasons", get(signalements::list_reasons))
        .route("/blocks", get(signalements::list_blocks))
        .route(
            "/blocks/{user}",
            get(signalements::preview_block)
                .put(signalements::block)
                .delete(signalements::unblock),
        )
        // La messagerie (404 tant qu'elle est éteinte), comptes d'école compris.
        .route(
            "/messaging/conversations",
            get(messagerie::list::<ApiUser>).post(messagerie::open::<ApiUser>),
        )
        .route(
            "/messaging/conversations/{id}",
            get(messagerie::read::<ApiUser>).patch(messagerie::rename::<ApiUser>),
        )
        .route(
            "/messaging/conversations/{id}/answer",
            post(messagerie::answer::<ApiUser>),
        )
        .route(
            "/messaging/conversations/{id}/leave",
            post(messagerie::leave::<ApiUser>),
        )
        .route(
            "/messaging/conversations/{id}/members",
            post(messagerie::invite::<ApiUser>),
        )
        .route(
            "/messaging/conversations/{id}/members/{user}",
            delete(messagerie::remove::<ApiUser>),
        )
        .route(
            "/messaging/conversations/{id}/messages",
            post(messagerie::send::<ApiUser>),
        )
        .route(
            "/messaging/conversations/{id}/mute",
            post(messagerie::mute::<ApiUser>),
        )
        .route(
            "/messaging/conversations/{id}/read",
            post(messagerie::mark_read::<ApiUser>),
        )
        .route(
            "/messaging/groups",
            post(messagerie::create_group::<ApiUser>),
        )
        .route("/messaging/live", get(messagerie::socket::<ApiUser>))
        .route(
            "/messaging/agreement",
            put(messagerie::agree::<ApiUser>).delete(messagerie::withdraw::<ApiUser>),
        )
        .route(
            "/messaging/messages/{id}",
            patch(messagerie::edit::<ApiUser>).delete(messagerie::erase::<ApiUser>),
        )
        .route(
            "/messaging/messages/{id}/reaction",
            put(messagerie::react::<ApiUser>),
        )
        .route("/messaging/people", get(messagerie::people::<ApiUser>))
        .route("/messaging/requests", post(messagerie::request::<ApiUser>))
        .route(
            "/messaging/requests/{id}/answer",
            post(messagerie::answer_request::<ApiUser>),
        )
        .route(
            "/messaging/settings",
            get(messagerie::settings::<ApiUser>).put(messagerie::set_settings::<ApiUser>),
        )
        // Les modules que chaque compte allume lui-même : éteints, 404 (`ApiUser`).
        .route("/settings/modules/{id}", put(regler_module))
        .route(
            "/revisions/decks",
            get(revisions::list_decks).post(revisions::create_deck),
        )
        .route(
            "/revisions/decks/{id}",
            patch(revisions::update_deck).delete(revisions::delete_deck),
        )
        .route(
            "/revisions/decks/{id}/cards",
            get(revisions::list_cards).post(revisions::create_card),
        )
        .route(
            "/revisions/cards/{id}",
            patch(revisions::update_card).delete(revisions::delete_card),
        )
        .route("/revisions/cards/{id}/answer", post(revisions::answer))
        .route("/revisions/session", get(revisions::session))
        .route(
            "/candidatures",
            get(candidatures::list).post(candidatures::create),
        )
        .route(
            "/candidatures/{id}",
            get(candidatures::read)
                .patch(candidatures::update)
                .delete(candidatures::remove),
        )
        .route("/minuteur", get(minuteur::etat))
        .route("/minuteur/start", post(minuteur::start))
        .route("/minuteur/pause", post(minuteur::pause))
        .route("/minuteur/resume", post(minuteur::resume))
        .route("/minuteur/stop", post(minuteur::stop))
        .route("/minuteur/extend", post(minuteur::extend))
        .route("/minuteur/done", post(minuteur::done))
        .route("/minuteur/week", get(minuteur::week))
        .fallback(api::unknown_route)
        // Aucune route après cette ligne : elle échapperait au garde.
        .layer(from_fn_with_state(state.clone(), garde))
        .layer(from_fn(api::json_errors));
    Router::new()
        .nest("/api/app/v1", app)
        .route("/app/jeton", post(jeton))
        .route("/app/revoquer", post(revoquer))
}

/// Couper n'est pas refuser : l'app reste connectée et réessaie.
fn coupee() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "L'app est fermée pour l'instant. Réessaie plus tard.",
    )
}

/// Un jeton inconnu entame le compteur de son adresse IP.
fn echec(state: &AppState, parts: &Parts) -> Result<(), ApiError> {
    let ip = ratelimit::adresse(&parts.headers, &parts.extensions);
    ratelimit::passer(&state.porte.echecs, &ip).map_err(ApiError::trop_d_appels)
}

async fn garde(State(state): State<AppState>, request: Request, next: Next) -> Response {
    if !state.config.app_ios {
        return coupee().into_response();
    }
    let (mut parts, body) = request.into_parts();
    let refus = ApiError::new(StatusCode::UNAUTHORIZED, "jeton de l'app absent ou expiré");
    let identite = match api::bearer(&parts) {
        None => return refus.into_response(),
        Some(presente) => match jetons::identifier(&state, presente).await {
            Ok(Acces::Valable(identite)) => identite,
            Ok(Acces::Perime) => return refus.into_response(),
            Ok(Acces::Inconnu) => {
                return echec(&state, &parts).err().unwrap_or(refus).into_response();
            }
            Err(error) => return ApiError::from(error).into_response(),
        },
    };
    parts.extensions.insert(identite);
    next.run(Request::from_parts(parts, body)).await
}

#[derive(Deserialize)]
#[serde(tag = "sorte", rename_all = "lowercase")]
enum Echange {
    Code { code: String, verificateur: String },
    Renouvellement { jeton: String },
}

/// `POST /app/jeton` : un code ou un jeton de renouvellement contre deux
/// jetons neufs. Seul `invalid_grant` déconnecte l'app.
async fn jeton(State(state): State<AppState>, parts: Parts, body: Bytes) -> Response {
    no_store(match echanger(&state, &parts, &body).await {
        Ok(reponse) => reponse,
        Err(error) => error.into_response(),
    })
}

async fn echanger(state: &AppState, parts: &Parts, body: &Bytes) -> ApiResult<Response> {
    if !state.config.app_ios {
        return Err(coupee());
    }
    let ip = ratelimit::adresse(&parts.headers, &parts.extensions);
    ratelimit::passer(&state.porte.echanges, &ip).map_err(ApiError::trop_d_appels)?;
    let echange = serde_json::from_slice::<Echange>(body)
        .map_err(|_| ApiError::bad_request("demande illisible"))?;
    let paire = match &echange {
        Echange::Code { code, verificateur } => {
            jetons::echanger_code(state, code, verificateur).await?
        }
        Echange::Renouvellement { jeton } => jetons::renouveler(state, jeton).await?,
    };
    let Some(paire) = paire else {
        echec(state, parts)?;
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "invalid_grant" })),
        )
            .into_response());
    };
    Ok(rendre(paire))
}

/// Deux jetons neufs, en clair une seule fois.
fn rendre(paire: jetons::Paire) -> Response {
    no_store(
        Json(json!({
            "acces": paire.acces,
            "renouvellement": paire.renouvellement,
            "expire_dans": jetons::ACCES_SECONDES,
        }))
        .into_response(),
    )
}

/// `POST /app/revoquer` : « Se déconnecter » dans l'app. 200 que le jeton soit
/// connu ou non, même app coupée ou compte en lecture seule ; une panne de la
/// base rend 500, pour que l'app réessaie.
async fn revoquer(State(state): State<AppState>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Demande {
        jeton: String,
    }
    if let Ok(demande) = serde_json::from_slice::<Demande>(&body)
        && let Err(error) = jetons::revoquer(&state.db, &demande.jeton).await
    {
        return ApiError::from(error).into_response();
    }
    no_store(Json(json!({})).into_response())
}

/// Corbeille : comme l'API, sauf un espace, que l'app ne gère pas.
async fn restaurer(
    user: ApiUser,
    state: State<AppState>,
    Path((kind, id)): Path<(String, i64)>,
) -> ApiResult<Json<serde_json::Value>> {
    if kind == Kind::Space.key() {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "un espace se restaure sur le site",
        ));
    }
    contenu::restore(user, state, Path((kind, id))).await
}

#[derive(Deserialize)]
struct Module {
    enabled: bool,
}

/// `PUT /settings/modules/{id}` `{"enabled": true}` : l'interrupteur de
/// Réglages › Modules. Un outil réservé (Mémoire, 1Life) ou absent du serveur
/// répond comme un outil inconnu.
async fn regler_module(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    payload: Result<Json<Module>, JsonRejection>,
) -> ApiResult<Json<serde_json::Value>> {
    let Json(corps) = payload?;
    let tool = registry::get(&id)
        .filter(|t| {
            t.acces == registry::Acces::Tous && t.maskable && modules::installe(&state, t.id)
        })
        .ok_or_else(|| ApiError::not_found("module"))?;
    registry::set_enabled(&state.db, user.id, tool, corps.enabled).await?;
    let coupes = registry::cut(&state.db, user.id).await?;
    Ok(Json(json!({ "modules_coupes": coupes })))
}

/// L'app est-elle ouverte aux comptes de cette école ? (Faux si elle est fermée.)
pub(crate) async fn ouverte(db: &SqlitePool, organisation_id: i64) -> sqlx::Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT app_ouverte FROM organisations WHERE id = ? AND closed_at IS NULL",
    )
    .bind(organisation_id)
    .fetch_optional(db)
    .await?
    .unwrap_or(false))
}

/// Ouvre ou ferme l'app pour une école (console). Fermer retire ses téléphones :
/// rouvrir n'en ranime aucun.
pub async fn regler(db: &SqlitePool, organisation_id: i64, ouvrir: bool) -> anyhow::Result<()> {
    let mut tx = db.begin().await?;
    let fait = sqlx::query("UPDATE organisations SET app_ouverte = ? WHERE id = ?")
        .bind(ouvrir)
        .bind(organisation_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    anyhow::ensure!(fait == 1, "aucune organisation n° {organisation_id}");
    if !ouvrir {
        sqlx::query(
            "DELETE FROM app_autorisations
              WHERE user_id IN (SELECT id FROM users WHERE organisation_id = ?)",
        )
        .bind(organisation_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}
