//! Les pages de Tableaux : la liste de l'espace, et un tableau en plein écran.
//! Les règles et la base sont dans `super`, le direct dans `super::live`.
//!
//! La page d'un tableau est un document à part, sans l'habillage du site ni
//! htmx : Excalidraw (frontend/tableau) n'est chargé que là, et rien n'est à
//! démonter en partant. Un lien `hx-boost` vers elle reçoit `HX-Redirect`.

use askama::Template;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use super::TITRE_MAX;
use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::registry;
use crate::spaces::{Space, SpaceTag};
use crate::time;
use crate::trash::{self, Who};
use crate::verrou::{self, Sorte};
use crate::web::{self, AppResult, see_other};

struct Ligne {
    id: i64,
    titre: String,
    quand: String,
    tag: Option<SpaceTag>,
    /// Faux : le tableau est à un autre membre de l'espace.
    supprimable: bool,
}

#[derive(Template)]
#[template(path = "tableaux/liste.html")]
struct ListePage {
    shell: Shell,
    sous_titre: String,
    tableaux: Vec<Ligne>,
    spaces: Vec<Space>,
    space_id: i64,
}

/// `GET /tableaux`
pub async fn liste(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    if let Some(back) = registry::guard(&ctx, "tableaux").await? {
        return Ok(back);
    }
    let now = time::now();
    let tableaux = super::liste(&state.db, ctx.user.id, ctx.scope(false)).await?;
    let ids: Vec<i64> = tableaux.iter().map(|t| t.id).collect();
    let gardes = verrou::aux_autres(&state.db, ctx.user.id, Sorte::Tableau, &ids).await?;
    let tableaux: Vec<Ligne> = tableaux
        .into_iter()
        .map(|t| Ligne {
            id: t.id,
            titre: t.titre,
            quand: time::ago(t.updated_at, now),
            tag: ctx.tag_of(t.space_id),
            supprimable: !gardes.contains(&t.id),
        })
        .collect();
    Ok(web::html(ListePage {
        sous_titre: match tableaux.len() {
            0 => "Aucun tableau".to_string(),
            1 => "1 tableau".to_string(),
            n => format!("{n} tableaux"),
        },
        tableaux,
        spaces: ctx.spaces.clone(),
        space_id: ctx.active.id,
        shell: ctx.shell("tableaux").await?,
    }))
}

#[derive(Deserialize)]
pub struct Nouveau {
    #[serde(default)]
    titre: String,
    space_id: i64,
}

/// `POST /tableaux` : depuis la liste, une note ou un événement (titre repris).
pub async fn creer(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<Nouveau>,
) -> AppResult<Response> {
    let id = super::creer(&state.db, ctx.user.id, form.space_id, &form.titre).await?;
    Ok(see_other(&format!("/tableaux/{id}")))
}

#[derive(Template)]
#[template(path = "tableaux/tableau.html")]
struct TableauPage {
    shell: Shell,
    id: i64,
    titre: String,
    titre_max: usize,
    space_id: i64,
    retour: String,
}

/// `GET /tableaux/{id}`
pub async fn tableau(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> AppResult<Response> {
    let tableau = super::trouver(&state.db, ctx.user.id, id).await?;
    if headers.contains_key("hx-request") {
        return Ok([("hx-redirect", format!("/tableaux/{id}"))].into_response());
    }
    let slug = ctx
        .space_by_id(tableau.space_id)
        .map_or(&ctx.active.slug, |s| &s.slug);
    Ok(web::html(TableauPage {
        id,
        titre: tableau.titre,
        titre_max: TITRE_MAX,
        space_id: tableau.space_id,
        retour: format!("/e/{slug}/tableaux"),
        shell: ctx.shell("tableaux").await?,
    }))
}

#[derive(Deserialize)]
pub struct Titre {
    titre: String,
}

/// `POST /tableaux/{id}` : renommer. Les pages ouvertes le voient tout de suite.
pub async fn renommer(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<Titre>,
) -> AppResult<Response> {
    let titre = super::renommer(&state.db, ctx.user.id, id, &form.titre).await?;
    state.tableaux.titre(id, &titre);
    Ok(see_other(&format!("/tableaux/{id}")))
}

/// `POST /tableaux/{id}/supprimer` : dans la corbeille de son espace.
pub async fn supprimer(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let space_id = trash::tableau(&state.db, Who::site(ctx.user.id), id).await?;
    let jours = trash::days_of_space(&state.db, space_id).await?;
    ctx.flash_link(
        "ok",
        &format!("Tableau dans la corbeille, effacé dans {jours} jours"),
        trash::page::PLACE,
        "Ouvrir la corbeille",
    )
    .await?;
    Ok(see_other(&format!("/e/{}/tableaux", ctx.active.slug)))
}

/// `GET /tableaux/{id}/export` : le fichier `.excalidraw`. C'est aussi ce que
/// lit la page d'un compte en lecture seule, qui n'ouvre pas le direct.
pub async fn exporter(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let tableau = super::trouver(&state.db, ctx.user.id, id).await?;
    let fichier = super::fichier(&state.db, id).await?;
    Ok(crate::notes::export::download(
        fichier.into_bytes(),
        "application/json",
        &crate::notes::export::file_name(&tableau.titre, "excalidraw"),
    ))
}
