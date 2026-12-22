//! API, lot « révisions » : les paquets (`decks`), les fiches (`cards`) et la
//! séance du jour (`session`), pour l'app iPhone ; chemins et clés JSON en
//! anglais comme le reste de l'API, le site et la base restent en français. Mêmes règles, mêmes limites et mêmes refus que les pages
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
        .route("/revisions/decks", get(list_decks).post(create_deck))
        .route(
            "/revisions/decks/{id}",
            patch(update_deck).delete(delete_deck),
        )
        .route(
            "/revisions/decks/{id}/cards",
            get(list_cards).post(create_card),
        )
        .route(
            "/revisions/cards/{id}",
            patch(update_card).delete(delete_card),
        )
        .route("/revisions/session", get(session))
        .route("/revisions/cards/{id}/answer", post(answer))
}

#[derive(Serialize)]
pub(crate) struct DeckOut {
    id: i64,
    name: String,
    /// Short space identifier (`perso`, `ecole`…).
    space: String,
    /// Cards in the deck.
    cards: i64,
    /// Cards due for this account.
    due: i64,
    /// Cards this account has never answered.
    new: i64,
    /// Whether this account may move or delete the deck (its creator, or the
    /// owner of its space); everyone with access may read it and edit cards.
    can_manage: bool,
}

#[derive(Serialize)]
pub(crate) struct CardOut {
    id: i64,
    deck: i64,
    question: String,
    answer: String,
    /// 0: missed at the last answer; 1 to 5: the interval reached; `null`:
    /// never answered by this account.
    step: Option<i64>,
    /// `YYYY-MM-DD`, or `null`.
    due_on: Option<String>,
}

impl From<revisions::Carte> for CardOut {
    fn from(c: revisions::Carte) -> Self {
        Self {
            id: c.id,
            deck: c.paquet_id,
            question: c.question,
            answer: c.reponse,
            step: c.etape,
            due_on: c.echeance,
        }
    }
}

fn deck_out(user: &ApiUser, p: revisions::Paquet) -> DeckOut {
    DeckOut {
        id: p.id,
        name: p.nom,
        space: user.slug_of(p.space_id),
        cards: p.total,
        due: p.dues,
        new: p.nouvelles,
        can_manage: p.gerable == 1,
    }
}

/// The deck as this account sees it (its own counters).
pub(crate) async fn read_deck(state: &AppState, user: &ApiUser, id: i64) -> ApiResult<DeckOut> {
    let base = revisions::paquet_de(&state.db, user.id, id).await?;
    revisions::paquets(&state.db, user.id, Some(base.space_id), aujourdhui())
        .await?
        .into_iter()
        .find(|p| p.id == id)
        .map(|p| deck_out(user, p))
        .ok_or_else(|| ApiError::not_found("paquet"))
}

#[derive(Deserialize)]
pub(crate) struct Filter {
    space: Option<String>,
    limit: Option<usize>,
}

/// `GET /api/v1/revisions/decks?space=ecole`: without `space`, the decks of
/// every space (archived ones excluded).
pub(crate) async fn list_decks(
    user: ApiUser,
    State(state): State<AppState>,
    query: Result<Query<Filter>, QueryRejection>,
) -> ApiResult<Json<Vec<DeckOut>>> {
    let Query(query) = query?;
    let scope = user.space_filter(query.space.as_deref())?;
    let list = revisions::paquets(&state.db, user.id, scope, aujourdhui()).await?;
    Ok(Json(list.into_iter().map(|p| deck_out(&user, p)).collect()))
}

#[derive(Deserialize)]
pub(crate) struct NewDeck {
    space: String,
    name: String,
}

/// `POST /api/v1/revisions/decks` `{"space": "ecole", "name": "Réseaux"}`
pub(crate) async fn create_deck(
    user: ApiUser,
    State(state): State<AppState>,
    payload: Result<Json<NewDeck>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<DeckOut>)> {
    let Json(body) = payload?;
    let space = user.space(&body.space)?.id;
    let id = revisions::creer_paquet(&state.db, user.id, space, &body.name).await?;
    Ok((
        StatusCode::CREATED,
        Json(read_deck(&state, &user, id).await?),
    ))
}

#[derive(Deserialize)]
pub(crate) struct DeckChanges {
    name: Option<String>,
    /// Move the deck to this space: that is how it is shared.
    space: Option<String>,
}

/// `PATCH /api/v1/revisions/decks/{id}` `{"name"?: "…", "space"?: "ecole"}`
pub(crate) async fn update_deck(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    payload: Result<Json<DeckChanges>, JsonRejection>,
) -> ApiResult<Json<DeckOut>> {
    let Json(changes) = payload?;
    if changes.name.is_none() && changes.space.is_none() {
        return Err(ApiError::bad_request("rien à changer : name ou space"));
    }
    // Moving is checked before anything is written: no half-applied change.
    if changes.space.is_some() {
        revisions::gerer(&state.db, user.id, id).await?;
    } else {
        revisions::paquet_de(&state.db, user.id, id).await?;
    }
    if let Some(name) = changes.name.as_deref() {
        revisions::renommer_paquet(&state.db, user.id, id, name).await?;
    }
    if let Some(space) = changes.space.as_deref() {
        let space = user.space(space)?.id;
        revisions::deplacer_paquet(&state.db, user.id, id, space).await?;
    }
    Ok(Json(read_deck(&state, &user, id).await?))
}

/// `DELETE /api/v1/revisions/decks/{id}`: permanent (its cards and every
/// member's progress go with it).
pub(crate) async fn delete_deck(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    revisions::supprimer_paquet(&state.db, user.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/v1/revisions/decks/{id}/cards`
pub(crate) async fn list_cards(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<Vec<CardOut>>> {
    revisions::paquet_de(&state.db, user.id, id).await?;
    let cards = revisions::cartes_du_paquet(&state.db, user.id, id).await?;
    Ok(Json(cards.into_iter().map(CardOut::from).collect()))
}

#[derive(Deserialize)]
pub(crate) struct NewCard {
    question: String,
    answer: String,
}

/// `POST /api/v1/revisions/decks/{id}/cards` `{"question": "…", "answer": "…"}`
pub(crate) async fn create_card(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    payload: Result<Json<NewCard>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<CardOut>)> {
    let Json(body) = payload?;
    let card =
        revisions::ajouter_carte(&state.db, user.id, id, &body.question, &body.answer).await?;
    let card = revisions::carte_de(&state.db, user.id, card).await?;
    Ok((StatusCode::CREATED, Json(card.into())))
}

#[derive(Deserialize)]
pub(crate) struct CardChanges {
    question: Option<String>,
    answer: Option<String>,
}

/// `PATCH /api/v1/revisions/cards/{id}` `{"question"?: "…", "answer"?: "…"}`
pub(crate) async fn update_card(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    payload: Result<Json<CardChanges>, JsonRejection>,
) -> ApiResult<Json<CardOut>> {
    let Json(changes) = payload?;
    if changes.question.is_none() && changes.answer.is_none() {
        return Err(ApiError::bad_request("rien à changer : question ou answer"));
    }
    let card = revisions::carte_de(&state.db, user.id, id).await?;
    let question = changes.question.as_deref().unwrap_or(&card.question);
    let answer = changes.answer.as_deref().unwrap_or(&card.reponse);
    revisions::modifier_carte(&state.db, user.id, id, question, answer).await?;
    Ok(Json(
        revisions::carte_de(&state.db, user.id, id).await?.into(),
    ))
}

/// `DELETE /api/v1/revisions/cards/{id}`: permanent.
pub(crate) async fn delete_card(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    revisions::supprimer_carte(&state.db, user.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
pub(crate) struct SessionCard {
    id: i64,
    /// Name of the deck.
    deck: String,
    question: String,
    answer: String,
    /// Send it back as is with the answer: a double tap advances the card
    /// only once.
    seen_at: i64,
}

#[derive(Serialize)]
pub(crate) struct SessionOut {
    /// Due cards, and new cards that will be offered today (20 a day at
    /// most): what is left to do.
    due: i64,
    new: i64,
    /// The next cards in session order, 50 at most.
    cards: Vec<SessionCard>,
}

/// `GET /api/v1/revisions/session?space=ecole&limit=10`: without `space`,
/// every space (archived ones excluded). The session changes nothing; only
/// answers write.
pub(crate) async fn session(
    user: ApiUser,
    State(state): State<AppState>,
    query: Result<Query<Filter>, QueryRejection>,
) -> ApiResult<Json<SessionOut>> {
    let Query(query) = query?;
    let scope = user.space_filter(query.space.as_deref())?;
    let s = revisions::seance(&state.db, user.id, scope, aujourdhui()).await?;
    let limit = query.limit.unwrap_or(PAR_SEANCE).min(PAR_SEANCE);
    Ok(Json(SessionOut {
        due: s.dues,
        new: s.nouvelles,
        cards: s
            .file
            .into_iter()
            .take(limit)
            .map(|c| SessionCard {
                id: c.id,
                deck: c.paquet,
                question: c.question,
                answer: c.reponse,
                seen_at: c.vu,
            })
            .collect(),
    }))
}

#[derive(Deserialize)]
pub(crate) struct AnswerBody {
    /// `true`: "Je savais"; `false`: "À revoir".
    known: bool,
    /// The card's `seen_at` in the session (0 if absent).
    #[serde(default)]
    seen_at: i64,
}

#[derive(Serialize)]
pub(crate) struct AnswerOut {
    /// `false`: the card had already been answered since this `seen_at`,
    /// nothing changed.
    recorded: bool,
}

/// `POST /api/v1/revisions/cards/{id}/answer` `{"known": true, "seen_at": 0}`
pub(crate) async fn answer(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    payload: Result<Json<AnswerBody>, JsonRejection>,
) -> ApiResult<Json<AnswerOut>> {
    let Json(body) = payload?;
    let recorded = revisions::repondre(
        &state.db,
        user.id,
        id,
        body.known,
        body.seen_at,
        aujourdhui(),
        crate::time::now(),
    )
    .await?;
    Ok(Json(AnswerOut { recorded }))
}
