//! Fichiers statiques embarqués dans le binaire, servis sous `/static/`.
//!
//! La table `ASSETS` est générée par `build.rs` : chaque fichier y a une URL
//! contenant l'empreinte de son contenu. Les gabarits appellent [`url`] pour
//! obtenir cette URL, et [`serve`] la sert avec un cache d'un an.

use std::io::Read as _;
use std::path::PathBuf;
use std::sync::LazyLock;

use axum::extract::Path;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};

pub struct Asset {
    /// Chemin dans `static/`, par exemple `css/app.css`.
    pub path: &'static str,
    /// URL publique avec empreinte, par exemple `/static/css/app.3fa91c20d4.css`.
    pub url: &'static str,
    pub mime: &'static str,
    /// `bytes` est compressé en gzip, et `br` en brotli (textes seulement,
    /// voir build.rs ; `br` est vide sinon).
    pub gzip: bool,
    pub br: &'static [u8],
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
pub const APP_NAME: &str = "Survol";

/// Logo de Survol (`static/logo.svg`) : l'aile, puis le mot en Sora. Il prend
/// la couleur du texte et porte le nom de l'application.
pub fn logo() -> String {
    let file = url("logo.svg");
    format!(
        r#"<svg class="logo" viewBox="0 0 526.2 180.8" role="img" aria-label="{APP_NAME}" focusable="false"><use href="{file}#aile"/><use href="{file}#mot"/></svg>"#
    )
}

/// Logo en icône : l'aile seule, pour la barre latérale.
pub fn logo_mark() -> String {
    let file = url("logo.svg");
    format!(
        r#"<svg class="logo logo-mark" viewBox="0 0 256 256" role="img" aria-label="{APP_NAME}" focusable="false"><use href="{file}#symbole"/></svg>"#
    )
}

/// `GET /static/{*path}`
pub async fn serve(headers: HeaderMap, Path(path): Path<String>) -> Response {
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
    let common = [
        (header::CONTENT_TYPE, asset.mime),
        (header::CACHE_CONTROL, cache),
    ];
    if !asset.gzip {
        return (common, asset.bytes).into_response();
    }
    // Tel quel pour un navigateur (brotli, sinon gzip) ; décompressé pour qui
    // n'accepte ni l'un ni l'autre.
    let vary = [(header::VARY, "accept-encoding")];
    if accepts(&headers, "br") {
        let encoding = [(header::CONTENT_ENCODING, "br")];
        return (common, vary, encoding, asset.br).into_response();
    }
    if accepts(&headers, "gzip") {
        let encoding = [(header::CONTENT_ENCODING, "gzip")];
        return (common, vary, encoding, asset.bytes).into_response();
    }
    let mut plain = Vec::new();
    match flate2::read::GzDecoder::new(asset.bytes).read_to_end(&mut plain) {
        Ok(_) => (common, vary, plain).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// `Accept-Encoding` cite ce codage (`gzip`, `br`), sans le refuser (`gzip;q=0`).
fn accepts(headers: &HeaderMap, coding: &str) -> bool {
    headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|item| {
            let mut parts = item.split(';').map(str::trim);
            let refused = |q: &str| {
                q.strip_prefix("q=")
                    .and_then(|q| q.parse::<f32>().ok())
                    .is_some_and(|q| q <= 0.0)
            };
            parts.next() == Some(coding) && !parts.any(refused)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_codage_seulement_pour_qui_l_accepte() {
        let accepts = |value: &str, coding| {
            let mut headers = HeaderMap::new();
            headers.insert(header::ACCEPT_ENCODING, value.parse().unwrap());
            super::accepts(&headers, coding)
        };
        assert!(accepts("gzip, deflate, br", "gzip"));
        assert!(accepts("gzip, deflate, br", "br"));
        assert!(accepts("br, gzip;q=0.5", "gzip"));
        assert!(!accepts("br, gzip;q=0", "gzip"));
        assert!(!accepts("gzip, br;q=0", "br"));
        assert!(!accepts("gzip", "br"));
        assert!(!accepts("identity", "gzip"));
        assert!(!super::accepts(&HeaderMap::new(), "gzip"));
    }

    #[test]
    fn les_textes_embarques_se_decompressent() {
        for asset in ASSETS.iter().filter(|a| a.gzip) {
            let mut plain = String::new();
            flate2::read::GzDecoder::new(asset.bytes)
                .read_to_string(&mut plain)
                .unwrap_or_else(|e| panic!("{} : {e}", asset.path));
            assert!(plain.len() > asset.bytes.len() / 2, "{}", asset.path);
            // Même texte en brotli, plus court que le texte.
            let mut from_br = Vec::new();
            brotli_decompressor::BrotliDecompress(&mut &asset.br[..], &mut from_br)
                .unwrap_or_else(|e| panic!("{} : {e}", asset.path));
            assert_eq!(from_br, plain.as_bytes(), "{}", asset.path);
            assert!(asset.br.len() < plain.len(), "{}", asset.path);
        }
    }
}
