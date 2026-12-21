//! Page « Plus » du téléphone : l'onglet fixe de la barre du bas, qui remplace
//! le tiroir de la barre latérale. Une liste groupée : le compte, l'espace
//! actif, les outils du compte, Réglages et Aide, la déconnexion.
//!
//! Les outils viennent de `Shell::tools`, la même liste que la barre latérale
//! (modules masqués, droits, outils réservés) : aucune seconde liste.

use askama::Template;
use axum::response::Response;

use crate::auth::session::{Ctx, Shell};
use crate::web::{self, AppResult};

#[derive(Template)]
#[template(path = "plus.html")]
struct PlusPage {
    shell: Shell,
}

/// `GET /plus`
pub async fn page(ctx: Ctx) -> AppResult<Response> {
    Ok(web::html(PlusPage {
        shell: ctx.shell("plus").await?,
    }))
}
