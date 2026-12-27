//! Page « Plus » du téléphone : l'onglet fixe de la barre du bas, qui remplace
//! le tiroir de la barre latérale. Une liste groupée : Messages et les outils
//! du compte, le compte, l'espace actif, Réglages et Aide, la déconnexion.
//!
//! Seulement ce que la barre du bas, réglable, n'a pas déjà. Les outils viennent
//! de `Shell::tools`, la même liste que la barre latérale (modules masqués,
//! droits, outils réservés) : aucune seconde liste.

use askama::Template;
use axum::response::Response;

use crate::auth::session::{Ctx, Shell};
use crate::registry::{self, Tool};
use crate::web::{self, AppResult};

#[derive(Template)]
#[template(path = "plus.html")]
struct PlusPage {
    shell: Shell,
    /// Les outils sans raccourci dans la barre du bas.
    outils: Vec<&'static Tool>,
}

impl PlusPage {
    /// Cette entrée est déjà dans la barre du bas.
    fn en_bas(&self, cle: &str) -> bool {
        self.shell.tabs.iter().any(|tab| tab.key == cle)
    }
}

/// `GET /plus`
pub async fn page(ctx: Ctx) -> AppResult<Response> {
    let mut page = PlusPage {
        shell: ctx.shell("plus").await?,
        outils: Vec::new(),
    };
    page.outils = registry::lignes(&page.shell.tools)
        .filter(|tool| !page.en_bas(tool.id))
        .collect();
    Ok(web::html(page))
}
