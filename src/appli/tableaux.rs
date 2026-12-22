//! Les tableaux dans l'app iPhone (ios/ARCHITECTURE.md § 3.6) : leur API, sous
//! `/api/app/v1` seulement (ni `/api/v1`, ni connecteur Claude), et la page
//! qu'ouvre la vue web. Règles et base : `crate::tableaux` ; billet et session :
//! `super::editeur`. Module éteint : 404 par `ApiUser`, sauf la page, dont
//! l'adresse ne dit pas le module.

use askama::Template;
use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Extension, Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use serde::{Deserialize, Serialize};

use super::Identite;
use super::editeur::{self, Cible};
use super::note::CSP;
use crate::AppState;
use crate::api::{ApiResult, ApiUser, iso};
use crate::auth::session::Ctx;
use crate::tableaux::{self, Tableau};
use crate::trash;
use crate::web::{self, AppError, AppResult};

#[derive(Serialize)]
pub(super) struct TableauOut {
    id: i64,
    /// Jamais vide : « Sans titre ».
    title: String,
    space: String,
    updated_at: String,
}

fn rendre(user: &ApiUser, t: Tableau) -> TableauOut {
    TableauOut {
        id: t.id,
        title: t.titre,
        space: user.slug_of(t.space_id),
        updated_at: iso(t.updated_at),
    }
}

#[derive(Deserialize)]
pub(super) struct Filtre {
    space: Option<String>,
}

/// `GET /tableaux?space=ecole` : sans `space`, ceux de tous les espaces, hors
/// archives ; le dernier modifié en premier.
pub(super) async fn lister(
    user: ApiUser,
    State(state): State<AppState>,
    query: Result<Query<Filtre>, QueryRejection>,
) -> ApiResult<Json<Vec<TableauOut>>> {
    let Query(filtre) = query?;
    let scope = user.space_filter(filtre.space.as_deref())?;
    let liste = tableaux::liste(&state.db, user.id, scope).await?;
    Ok(Json(liste.into_iter().map(|t| rendre(&user, t)).collect()))
}

#[derive(Deserialize)]
pub(super) struct Nouveau {
    #[serde(default)]
    title: String,
    space: String,
}

/// `POST /tableaux` `{"title": "Plan", "space": "ecole"}`
pub(super) async fn creer(
    user: ApiUser,
    State(state): State<AppState>,
    payload: Result<Json<Nouveau>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<TableauOut>)> {
    let Json(corps) = payload?;
    let espace = user.space(&corps.space)?.id;
    let id = tableaux::creer(&state.db, user.id, espace, &corps.title).await?;
    let tableau = tableaux::trouver(&state.db, user.id, id).await?;
    Ok((StatusCode::CREATED, Json(rendre(&user, tableau))))
}

#[derive(Deserialize)]
pub(super) struct Titre {
    title: String,
}

/// `PATCH /tableaux/{id}` `{"title": "VLAN 10"}`
pub(super) async fn renommer(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    payload: Result<Json<Titre>, JsonRejection>,
) -> ApiResult<Json<TableauOut>> {
    let Json(corps) = payload?;
    let titre = tableaux::renommer(&state.db, user.id, id, &corps.title).await?;
    state.tableaux.titre(id, &titre);
    let tableau = tableaux::trouver(&state.db, user.id, id).await?;
    Ok(Json(rendre(&user, tableau)))
}

/// `DELETE /tableaux/{id}` : dans la corbeille de son espace.
pub(super) async fn supprimer(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    trash::tableau(&state.db, user.who(), id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /tableaux/{id}/editeur` : un billet pour ouvrir le tableau, en lecture
/// seule aussi (la page n'a alors ni outils ni canal).
pub(super) async fn demander(
    user: ApiUser,
    Extension(qui): Extension<Identite>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    tableaux::trouver(&state.db, user.id, id).await?;
    Ok(editeur::donner(&state, &qui, Cible::Tableau(id)))
}

#[derive(Template)]
#[template(path = "appli/tableau.html")]
struct PageTableau {
    id: i64,
    lecture_seule: bool,
}

/// La page, une fois `Ctx` admis (`editeur::ouvrir_tableau`). Elle ne contient
/// ni titre ni dessin : ils arrivent par le direct, qui refait son contrôle.
pub(super) async fn page(ctx: Ctx, state: &AppState, id: i64) -> AppResult<Response> {
    if ctx.tools.is_cut("tableaux") {
        return Err(AppError::NotFound);
    }
    tableaux::trouver(&state.db, ctx.user.id, id).await?;
    let mut response = web::html(PageTableau {
        id,
        lecture_seule: ctx.lecture_seule,
    });
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CSP),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}
