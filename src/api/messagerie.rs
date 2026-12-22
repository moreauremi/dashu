//! La messagerie en JSON, une seule fois pour les deux entrées :
//! `/messages/api` (le site : session et jeton CSRF) et `/api/v1/messaging`
//! (l'app : jeton `Bearer`). Droits et règles : `crate::messagerie`.

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{FromRequestParts, Path, Query, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{ApiResult, ApiUser};
use crate::AppState;
use crate::auth::session::Ctx;
use crate::messagerie::live::{self, Preuve};
use crate::messagerie::{self, Conversation, Message, Personne};
use crate::web::AppError;

/// Qui fait la requête, et ce qui le prouve pendant la vie du canal en direct.
pub trait Qui: FromRequestParts<AppState> + Send + 'static {
    fn id(&self) -> i64;
    fn preuve(&self, state: &AppState, headers: &HeaderMap) -> Option<Preuve>;
}

impl Qui for Ctx {
    fn id(&self) -> i64 {
        self.user.id
    }

    /// Une page d'un autre site pourrait ouvrir un canal avec le cookie :
    /// l'origine doit être Survol.
    fn preuve(&self, state: &AppState, headers: &HeaderMap) -> Option<Preuve> {
        if !crate::notes::live::same_origin(headers, &state.config.base_url) {
            return None;
        }
        Some(Preuve::Session {
            id: self.session.id()?.to_string(),
            epoch: self.user.session_epoch,
        })
    }
}

impl Qui for ApiUser {
    fn id(&self) -> i64 {
        self.id
    }

    fn preuve(&self, _: &AppState, headers: &HeaderMap) -> Option<Preuve> {
        let jeton = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
        Some(Preuve::Jeton(
            jeton.strip_prefix("Bearer ")?.trim().to_string(),
        ))
    }
}

pub fn routes<Q: Qui>() -> Router<AppState> {
    Router::new()
        .route("/conversations", get(list::<Q>).post(open::<Q>))
        .route("/groups", post(create_group::<Q>))
        .route("/conversations/{id}", get(read::<Q>).patch(rename::<Q>))
        .route("/conversations/{id}/messages", post(send::<Q>))
        .route("/conversations/{id}/read", post(mark_read::<Q>))
        .route("/conversations/{id}/mute", post(mute::<Q>))
        .route("/conversations/{id}/answer", post(answer::<Q>))
        .route("/conversations/{id}/leave", post(leave::<Q>))
        .route("/conversations/{id}/members", post(invite::<Q>))
        .route("/conversations/{id}/members/{user}", delete(remove::<Q>))
        .route("/messages/{id}", patch(edit::<Q>).delete(erase::<Q>))
        .route("/messages/{id}/reaction", put(react::<Q>))
        .route("/people", get(people::<Q>))
        .route("/settings", get(settings::<Q>).put(set_settings::<Q>))
        .route("/live", get(socket::<Q>))
}

type Corps<T> = Result<Json<T>, JsonRejection>;

/// `GET /conversations` : mes conversations et invitations, et la pastille.
async fn list<Q: Qui>(qui: Q, State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let conversations = messagerie::lister(&state, qui.id()).await?;
    let unread = messagerie::non_lus(&state.db, qui.id()).await?;
    Ok(Json(
        json!({ "conversations": conversations, "unread": unread }),
    ))
}

#[derive(Deserialize)]
struct Before {
    before: Option<i64>,
}

/// `GET /conversations/{id}?before=` : 50 messages, du plus ancien au plus récent.
async fn read<Q: Qui>(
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
struct Search {
    #[serde(default)]
    q: String,
}

/// `GET /people?q=` : à qui je peux écrire.
async fn people<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    query: Result<Query<Search>, QueryRejection>,
) -> ApiResult<Json<Vec<Personne>>> {
    let Query(query) = query?;
    Ok(Json(
        messagerie::personnes(&state, qui.id(), &query.q).await?,
    ))
}

#[derive(Serialize, Deserialize)]
struct Settings {
    /// « Lu », coupé dans les deux sens : le compte ne le montre plus et ne
    /// voit plus celui des autres.
    read_receipts: bool,
}

async fn settings<Q: Qui>(qui: Q, State(state): State<AppState>) -> ApiResult<Json<Settings>> {
    messagerie::moi(&state, qui.id()).await?;
    Ok(Json(Settings {
        read_receipts: messagerie::lus_montres(&state.db, qui.id()).await?,
    }))
}

async fn set_settings<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    corps: Corps<Settings>,
) -> ApiResult<StatusCode> {
    let Json(corps) = corps?;
    messagerie::regler_lus(&state, qui.id(), corps.read_receipts).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /live` : le canal en direct.
async fn socket<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    let user = qui.id();
    messagerie::moi(&state, user).await?;
    let preuve = qui.preuve(&state, &headers).ok_or(AppError::Forbidden)?;
    Ok(ws
        .max_message_size(live::MESSAGE_MAX)
        .on_upgrade(move |socket| live::suivre(socket, state, user, preuve)))
}

#[derive(Deserialize)]
struct Open {
    user: i64,
}

/// `POST /conversations` : la conversation avec cette personne.
async fn open<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    corps: Corps<Open>,
) -> ApiResult<Json<Value>> {
    let Json(corps) = corps?;
    let id = messagerie::a_deux(&state, qui.id(), corps.user).await?;
    Ok(Json(json!({ "id": id })))
}

#[derive(Deserialize)]
struct NewGroup {
    title: String,
    users: Vec<i64>,
}

/// `POST /groups` : chacun reçoit une invitation à accepter.
async fn create_group<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    corps: Corps<NewGroup>,
) -> ApiResult<Json<Value>> {
    let Json(corps) = corps?;
    let id = messagerie::creer_groupe(&state, qui.id(), &corps.title, &corps.users).await?;
    Ok(Json(json!({ "id": id })))
}

#[derive(Deserialize)]
struct Title {
    title: String,
}

async fn rename<Q: Qui>(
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
struct NewMessage {
    text: String,
    /// Au hasard, 8 à 64 lettres, chiffres ou tirets ; la même pour un renvoi.
    key: String,
    reply_to: Option<i64>,
}

/// `POST /conversations/{id}/messages` : le message, le même si `key` est déjà passée.
async fn send<Q: Qui>(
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
struct ReadUpTo {
    up_to: i64,
}

async fn mark_read<Q: Qui>(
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
struct Mute {
    muted: bool,
}

async fn mute<Q: Qui>(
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
struct Answer {
    accept: bool,
}

async fn answer<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    corps: Corps<Answer>,
) -> ApiResult<StatusCode> {
    let Json(corps) = corps?;
    messagerie::repondre(&state, qui.id(), id, corps.accept).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn leave<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    messagerie::quitter(&state, qui.id(), id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Invite {
    users: Vec<i64>,
}

async fn invite<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    corps: Corps<Invite>,
) -> ApiResult<StatusCode> {
    let Json(corps) = corps?;
    messagerie::inviter_au_groupe(&state, qui.id(), id, &corps.users).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    Path((id, user)): Path<(i64, i64)>,
) -> ApiResult<StatusCode> {
    messagerie::retirer(&state, qui.id(), id, user).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Text {
    text: String,
}

async fn edit<Q: Qui>(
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

async fn erase<Q: Qui>(
    qui: Q,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<Message>> {
    Ok(Json(messagerie::supprimer(&state, qui.id(), id).await?))
}

#[derive(Deserialize)]
struct React {
    /// `null` : retire la mienne.
    emoji: Option<String>,
}

async fn react<Q: Qui>(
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
