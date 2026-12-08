//! Fichiers statiques embarqués dans le binaire, servis sous `/static/`.
//!
//! La table `ASSETS` est générée par `build.rs` : chaque fichier y a une URL
//! contenant l'empreinte de son contenu. Les gabarits appellent [`url`] pour
//! obtenir cette URL, et [`serve`] la sert avec un cache d'un an.

use std::path::PathBuf;
use std::sync::LazyLock;

use axum::extract::Path;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

pub struct Asset {
    /// Chemin dans `static/`, par exemple `css/app.css`.
    pub path: &'static str,
    /// URL publique avec empreinte, par exemple `/static/css/app.3fa91c20d4.css`.
    pub url: &'static str,
    pub mime: &'static str,
    pub bytes: &'static [u8],
}

include!(concat!(env!("OUT_DIR"), "/assets.rs"));

/// Classes de la grille de l'agenda (voir build.rs). Déjà ajoutées à app.css
/// dans le binaire ; ne sert qu'au mode développement ci-dessous.
const GRID_CSS: &str = include_str!(concat!(env!("OUT_DIR"), "/grid.css"));

/// Mode développement : si `DASHU_STATIC_DIR` pointe sur le dossier `static/`,
/// les fichiers sont relus sur le disque à chaque requête. On peut ainsi
/// retoucher le CSS sans recompiler. Jamais défini en production.
static DEV_DIR: LazyLock<Option<PathBuf>> =
    LazyLock::new(|| std::env::var_os("DASHU_STATIC_DIR").map(PathBuf::from));

const ONE_YEAR: &str = "public, max-age=31536000, immutable";

/// URL publique (avec empreinte) d'un fichier de `static/`.
pub fn url(path: &str) -> &'static str {
    match ASSETS.iter().find(|a| a.path == path) {
        Some(asset) => asset.url,
        None => {
            tracing::error!(path, "fichier statique inconnu demandé par un gabarit");
            "/static/introuvable"
        }
    }
}

/// Balise SVG d'une icône du sprite (`static/icons.svg`). L'icône est
/// décorative : le texte accessible est porté par le bouton ou le lien parent.
pub fn icon(name: &str) -> String {
    format!(
        r#"<svg class="i" aria-hidden="true" focusable="false"><use href="{}#{name}"/></svg>"#,
        url("icons.svg")
    )
}

/// Nom affiché de l'application. Le projet, le binaire et les commandes
/// gardent leur nom de code, dashu.
pub const APP_NAME: &str = "Dashu";

/// Logo de Dashu, « Morse » (`static/logo.svg`) : le D en morse, un tiret et
/// deux points, qui dessine aussi un petit tableau de bord, puis le mot. Il
/// prend la couleur du texte et porte le nom de l'application.
pub fn logo() -> String {
    logo_complet("logo", "logo-goo", Morph::Ouvre)
}

/// Sens du morphing : le logo qui se déplie (connexion), ou qui se replie
/// sur son symbole (écran de lancement).
pub enum Morph {
    Ouvre,
    Replie,
}

/// Logo complet, morceau par morceau, pour qu'on puisse l'animer : le
/// symbole, puis chaque lettre du mot à part. Le filtre `goo` (flou puis seuil
/// sur l'opacité) fond les formes qui se touchent, comme des gouttes : c'est
/// lui qui donne le morphing des lettres dans le symbole (`.logo-anim` et
/// `.splash` dans app.css). Son flou monte pendant que les lettres fondent
/// puis retombe à zéro (`<animate>` SVG, que la CSP laisse passer) ; il n'est
/// posé par le CSS que pendant l'animation, le logo au repos reste net.
/// `filter_id` doit être unique dans la page.
pub fn logo_complet(class: &str, filter_id: &str, morph: Morph) -> String {
    let file = url("logo.svg");
    let lettres: String = ["d", "a", "s", "h", "u"]
        .iter()
        .map(|l| format!(r#"<use class="logo-l logo-l-{l}" href="{file}#l-{l}"/>"#))
        .collect();
    // Le flou, en unités du logo, au fil de l'animation (mêmes instants que
    // le CSS : les lettres bougent entre 0,25 et 1 s, ou 0,45 et 1,4 s).
    let (blur, flou) = match morph {
        Morph::Replie => (
            0,
            r#"<animate attributeName="stdDeviation" values="0;30;30;0" keyTimes="0;0.35;0.7;1" begin="0.25s" dur="0.8s" fill="freeze"/>"#,
        ),
        Morph::Ouvre => (
            30,
            r#"<animate attributeName="stdDeviation" values="30;30;0" keyTimes="0;0.45;1" begin="0.45s" dur="0.95s" fill="freeze"/>"#,
        ),
    };
    format!(
        r#"<svg class="{class}" viewBox="{LOGO_VIEWBOX}" role="img" aria-label="{APP_NAME}" focusable="false"><defs><filter id="{filter_id}" x="-10%" y="-40%" width="120%" height="180%"><feGaussianBlur stdDeviation="{blur}">{flou}</feGaussianBlur><feColorMatrix values="1 0 0 0 0 0 1 0 0 0 0 0 1 0 0 0 0 0 24 -10"/></filter></defs><g class="logo-tout"><g class="logo-goo"><use href="{file}#tiret"/><use class="logo-points" href="{file}#points"/>{lettres}</g></g></svg>"#
    )
}

/// Cadre du logo complet, dans les unités de `static/logo.svg` (le symbole
/// occupe le carré 0 0 636,2 636,2, le mot dépasse un peu en haut).
pub const LOGO_VIEWBOX: &str = "0 -51.8 3527.7 739.7";

/// Logo en icône : le symbole seul, pour la barre latérale.
pub fn logo_mark() -> String {
    let file = url("logo.svg");
    format!(
        r#"<svg class="logo logo-mark" viewBox="0 0 636.2 636.2" role="img" aria-label="{APP_NAME}" focusable="false"><use href="{file}#tiret"/><use href="{file}#points"/></svg>"#
    )
}

/// `GET /static/{*path}`
pub async fn serve(Path(path): Path<String>) -> Response {
    let requested = format!("/static/{path}");
    // On accepte l'URL avec empreinte (cache d'un an) et le chemin nu (pas de
    // cache : il ne garantit pas la version).
    let found = ASSETS
        .iter()
        .find(|a| a.url == requested)
        .map(|a| (a, true))
        .or_else(|| ASSETS.iter().find(|a| a.path == path).map(|a| (a, false)));

    let Some((asset, fingerprinted)) = found else {
        return StatusCode::NOT_FOUND.into_response();
    };

    if let Some(dir) = DEV_DIR.as_ref()
        && let Ok(mut bytes) = std::fs::read(dir.join(asset.path))
    {
        if asset.path == "css/app.css" {
            bytes.extend_from_slice(GRID_CSS.as_bytes());
        }
        return (
            [
                (header::CONTENT_TYPE, asset.mime),
                (header::CACHE_CONTROL, "no-store"),
            ],
            bytes,
        )
            .into_response();
    }

    let cache = if fingerprinted { ONE_YEAR } else { "no-cache" };
    (
        [
            (header::CONTENT_TYPE, asset.mime),
            (header::CACHE_CONTROL, cache),
        ],
        asset.bytes,
    )
        .into_response()
}
