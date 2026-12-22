//! La messagerie en JSON, une seule fois pour les deux entrées :
//! `/messages/api` (le site : session et jeton CSRF) et `/api/app/v1/messaging`
//! (l'app : `appli::garde`). `/api/v1`, fermé aux comptes d'école, n'en a pas.
//! Droits et règles : `crate::messagerie`.

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{FromRequestParts, Path, Query, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, ApiResult, ApiUser};
use crate::AppState;
use crate::appli::Identite;
use crate::auth::session::Ctx;
use crate::messagerie::accord::{self, Ouverture};
use crate::messagerie::demandes;
use crate::messagerie::live::{self, Preuve};
use crate::messagerie::{self, Conversation, Message, Personne};
use crate::web::AppError;

/// Qui fait la requête, et ce qui le prouve pendant la vie du canal en direct.
pub(crate) trait Qui: FromRequestParts<AppState> + Send + 'static {
    fn id(&self) -> i64;
    fn preuve(
        &self,
        state: &AppState,
        headers: &HeaderMap,
        app: Option<&Identite>,
    ) -> Option<Preuve>;
}

impl Qui for Ctx {
    fn id(&self) -> i64 {
        self.user.id
    }

    /// Une page d'un autre site pourrait ouvrir un canal avec le cookie :
    /// l'origine doit être Survol.
    fn preuve(
        &self,
        state: &AppState,
        headers: &HeaderMap,
        _: Option<&Identite>,
    ) -> Option<Preuve> {
        if !crate::notes::live::same_origin(headers, &state.config.base_url) {
            return None;
        }
        self.session.id().map(Preuve::Session)
    }
}

impl Qui for ApiUser {
    fn id(&self) -> i64 {
        self.id
    }

    /// Le téléphone connecté, posé par `appli::garde` et par lui seul.
    fn preuve(&self, _: &AppState, _: &HeaderMap, app: Option<&Identite>) -> Option<Preuve> {
        app.map(|app| Preuve::App(app.autorisation))
    }
}

pub(crate) type Corps<T> = Result<Json<T>, JsonRejection>;

/// `GET /conversations` : mes conversations et invitations, et la pastille.
/// Sans accord : la pastille seule (on peut déjà être joignable), et dans
/// `agreement` ce qu'il faut lire avant d'entrer.
/// 200 et non 404, qui retirerait l'onglet de l'app.
pub(crate) async fn list<Q: Qui>(qui: Q, State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let ouverture = accord::ouverture(&state, qui.id()).await?;
    // Messages fermé : pas de pastille qu'on ne pourrait pas effacer.
    let unread = if ouverture.refusee() {
        0
    } else {
        messagerie::non_lus(&state, qui.id()).await?
    };
    if matches!(ouverture, Ouverture::AAccepter(_) | Ouverture::Retiree(_)) {
        let conditions = accord::conditions(&state, ouverture);
        return Ok(Json(
            json!({ "conversations": [], "unread": unread, "agreement": conditions }),
        ));
    }
    let conversations = messagerie::lister(&state, qui.id()).await?;
    let demandes = demandes::lister(&state, qui.id()).await?;
    Ok(Json(
        json!({ "conversations": conversations, "unread": unread, "requests": demandes }),
    ))
}

#[derive(Deserialize)]
pub(crate) struct Request {
    username: String,
}

/// `POST /requests` `{"username"}` : demande à écrire à ce `@nom`. Toujours
/// `{"conversation": null}`, que la demande arrive ou non ; un numéro si on
/// pouvait déjà lui écrire.
pub(crate) async fn request<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    corps: Corps<Request>,
) -> ApiResult<Json<Value>> {
    let Json(corps) = corps?;
    let conversation = demandes::demander(&state, qui.id(), &corps.username).await?;
    Ok(Json(json!({ "conversation": conversation })))
}

/// `POST /requests/{id}/answer` `{"accept"}` : la conversation ouverte, ou `null`
/// après un refus.
pub(crate) async fn answer_request<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    corps: Corps<Answer>,
) -> ApiResult<Json<Value>> {
    let Json(corps) = corps?;
    let conversation = demandes::repondre(&state, qui.id(), id, corps.accept).await?;
    Ok(Json(json!({ "conversation": conversation })))
}

#[derive(Deserialize)]
pub(crate) struct Agreement {
    /// La version lue.
    version: String,
    /// La réponse à la question des demandes par `@nom`, facultative.
    requests: Option<bool>,
}

/// `PUT /agreement` : j'accepte ces conditions. 409 si elles ont changé depuis.
pub(crate) async fn agree<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    corps: Corps<Agreement>,
) -> ApiResult<StatusCode> {
    let Json(corps) = corps?;
    accord::accepter(&state, qui.id(), &corps.version)
        .await
        .map_err(|refus| match refus {
            AppError::BadRequest(message) => ApiError::new(StatusCode::CONFLICT, message),
            autre => autre.into(),
        })?;
    if let Some(oui) = corps.requests {
        demandes::regler(&state, qui.id(), oui).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /agreement` : je refuse, ou je retire mon accord.
pub(crate) async fn withdraw<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
) -> ApiResult<StatusCode> {
    accord::retirer(&state, qui.id()).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(crate) struct Before {
    before: Option<i64>,
}

/// `GET /conversations/{id}?before=` : 50 messages, du plus ancien au plus récent.
pub(crate) async fn read<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    query: Result<Query<Before>, QueryRejection>,
) -> ApiResult<Json<Conversation>> {
    let Query(query) = query?;
    Ok(Json(
        messagerie::ouvrir(&state, qui.id(), id, query.before).await?,
    ))
}

#[derive(Deserialize)]
pub(crate) struct Search {
    #[serde(default)]
    q: String,
}

/// `GET /people?q=` : à qui je peux écrire.
pub(crate) async fn people<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    query: Result<Query<Search>, QueryRejection>,
) -> ApiResult<Json<Vec<Personne>>> {
    let Query(query) = query?;
    Ok(Json(
        messagerie::personnes(&state, qui.id(), &query.q).await?,
    ))
}

/// Un champ absent ne change rien.
#[derive(Deserialize)]
pub(crate) struct Settings {
    /// « Lu », coupé dans les deux sens : le compte ne le montre plus et ne
    /// voit plus celui des autres.
    read_receipts: Option<bool>,
    /// Recevoir des demandes par `@nom` (comptes personnels).
    requests: Option<bool>,
}

pub(crate) async fn settings<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    // Compte d'école : pas de demandes, donc pas de réglage.
    let requests = match messagerie::moi(&state, qui.id()).await? {
        Some(_) => None,
        None => Some(demandes::recevoir(&state.db, qui.id()).await? == Some(true)),
    };
    let (accepted_at, ..) = accord::trace(&state.db, qui.id()).await?;
    Ok(Json(json!({
        "read_receipts": messagerie::lus_montres(&state.db, qui.id()).await?,
        "requests": requests,
        "agreement": { "accepted_at": accepted_at, "withdraw": accord::RETRAIT },
    })))
}

pub(crate) async fn set_settings<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    corps: Corps<Settings>,
) -> ApiResult<StatusCode> {
    let Json(corps) = corps?;
    messagerie::moi(&state, qui.id()).await?;
    // Ce qui peut être refusé d'abord : une demande refusée ne change rien.
    if let Some(oui) = corps.requests {
        demandes::regler(&state, qui.id(), oui).await?;
    }
    if let Some(oui) = corps.read_receipts {
        messagerie::regler_lus(&state, qui.id(), oui).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /live` : le canal en direct.
pub(crate) async fn socket<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    headers: HeaderMap,
    app: Option<Extension<Identite>>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    let user = qui.id();
    messagerie::moi(&state, user).await?;
    let preuve = qui
        .preuve(&state, &headers, app.as_ref().map(|app| &app.0))
        .ok_or(AppError::Forbidden)?;
    Ok(ws
        .max_message_size(live::MESSAGE_MAX)
        .on_upgrade(move |socket| live::suivre(socket, state, user, preuve)))
}

#[derive(Deserialize)]
pub(crate) struct Open {
    user: i64,
}

/// `POST /conversations` : la conversation avec cette personne.
pub(crate) async fn open<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    corps: Corps<Open>,
) -> ApiResult<Json<Value>> {
    let Json(corps) = corps?;
    let id = messagerie::a_deux(&state, qui.id(), corps.user).await?;
    Ok(Json(json!({ "id": id })))
}

#[derive(Deserialize)]
pub(crate) struct NewGroup {
    title: String,
    users: Vec<i64>,
}

/// `POST /groups` : chacun reçoit une invitation à accepter.
pub(crate) async fn create_group<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    corps: Corps<NewGroup>,
) -> ApiResult<Json<Value>> {
    let Json(corps) = corps?;
    let id = messagerie::creer_groupe(&state, qui.id(), &corps.title, &corps.users).await?;
    Ok(Json(json!({ "id": id })))
}

#[derive(Deserialize)]
pub(crate) struct Title {
    title: String,
}

pub(crate) async fn rename<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    corps: Corps<Title>,
) -> ApiResult<StatusCode> {
    let Json(corps) = corps?;
    messagerie::renommer(&state, qui.id(), id, &corps.title).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(crate) struct NewMessage {
    text: String,
    /// Au hasard, 8 à 64 lettres, chiffres ou tirets ; la même pour un renvoi.
    key: String,
    reply_to: Option<i64>,
}

/// `POST /conversations/{id}/messages` : le message, le même si `key` est déjà passée.
pub(crate) async fn send<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    corps: Corps<NewMessage>,
) -> ApiResult<Json<Message>> {
    let Json(corps) = corps?;
    Ok(Json(
        messagerie::envoyer(
            &state,
            qui.id(),
            id,
            &corps.text,
            &corps.key,
            corps.reply_to,
        )
        .await?,
    ))
}

#[derive(Deserialize)]
pub(crate) struct ReadUpTo {
    up_to: i64,
}

pub(crate) async fn mark_read<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    corps: Corps<ReadUpTo>,
) -> ApiResult<StatusCode> {
    let Json(corps) = corps?;
    messagerie::lire(&state, qui.id(), id, corps.up_to).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(crate) struct Mute {
    muted: bool,
}

pub(crate) async fn mute<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    corps: Corps<Mute>,
) -> ApiResult<StatusCode> {
    let Json(corps) = corps?;
    messagerie::taire(&state, qui.id(), id, corps.muted).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(crate) struct Answer {
    accept: bool,
}

pub(crate) async fn answer<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    corps: Corps<Answer>,
) -> ApiResult<StatusCode> {
    let Json(corps) = corps?;
    messagerie::repondre(&state, qui.id(), id, corps.accept).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn leave<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    messagerie::quitter(&state, qui.id(), id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(crate) struct Invite {
    users: Vec<i64>,
}

pub(crate) async fn invite<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    corps: Corps<Invite>,
) -> ApiResult<StatusCode> {
    let Json(corps) = corps?;
    messagerie::inviter_au_groupe(&state, qui.id(), id, &corps.users).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn remove<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    Path((id, user)): Path<(i64, i64)>,
) -> ApiResult<StatusCode> {
    messagerie::retirer(&state, qui.id(), id, user).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(crate) struct Text {
    text: String,
}

pub(crate) async fn edit<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    corps: Corps<Text>,
) -> ApiResult<Json<Message>> {
    let Json(corps) = corps?;
    Ok(Json(
        messagerie::modifier(&state, qui.id(), id, &corps.text).await?,
    ))
}

pub(crate) async fn erase<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<Message>> {
    Ok(Json(messagerie::supprimer(&state, qui.id(), id).await?))
}

#[derive(Deserialize)]
pub(crate) struct React {
    /// `null` : retire la mienne.
    emoji: Option<String>,
}

pub(crate) async fn react<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    corps: Corps<React>,
) -> ApiResult<Json<Message>> {
    let Json(corps) = corps?;
    Ok(Json(
        messagerie::reagir(&state, qui.id(), id, corps.emoji.as_deref()).await?,
    ))
}
