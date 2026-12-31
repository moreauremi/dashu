//! En-têtes de sécurité ajoutés à toutes les réponses.

use axum::body::HttpBody;
use axum::extract::{Request, State};
use axum::http::header::{self, HeaderName};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};

use crate::AppState;

/// Content-Security-Policy stricte : tout vient de dashu lui-même.
///
///   * `script-src 'self'` : aucun script en ligne, aucun `eval` (htmx est
///     configuré avec `allowEval: false`). Un `<script>` injecté dans une note
///     ne s'exécuterait pas, même si le nettoyage par ammonia échouait.
///   * `style-src 'self'` : aucun attribut `style`, aucune balise `<style>`.
///     L'agenda se place avec des classes (voir build.rs) et CodeMirror pose
///     ses styles via adoptedStyleSheets dans un shadow root.
///   * `img-src … https:` : une note peut afficher une image distante.
///   * `form-action` : hors du site, seuls le départ vers Google et ceux vers
///     Stripe (Checkout, portail client : src/abonnement.rs) sont autorisés.
///   * `frame-ancestors 'none'` : dashu ne peut pas être affiché dans une iframe.
const CSP: &str = "default-src 'self'; \
    script-src 'self'; \
    style-src 'self'; \
    img-src 'self' data: https:; \
    font-src 'self'; \
    connect-src 'self'; \
    form-action 'self' https://accounts.google.com https://checkout.stripe.com https://billing.stripe.com; \
    frame-ancestors 'none'; \
    base-uri 'none'; \
    object-src 'none'";

/// La même CSP, mais dont le formulaire peut partir vers `origin` au lieu
/// de Google : la page « Autoriser » d'OAuth (src/oauth) renvoie le
/// navigateur chez l'application qui demande l'accès, et seulement chez elle.
pub fn csp_with_form_action(origin: &str) -> String {
    CSP.replace(
        "form-action 'self' https://accounts.google.com https://checkout.stripe.com https://billing.stripe.com",
        &format!("form-action 'self' {origin}"),
    )
}

/// La même CSP, dont un formulaire peut aussi partir vers `origin` : les pages
/// qui portent un bouton Microsoft (src/auth/microsoft.rs), et elles seules.
pub fn csp_with_form_origin(origin: &str) -> String {
    CSP.replace(
        "form-action 'self'",
        &format!("form-action 'self' {origin}"),
    )
}

/// La même CSP, où WebAssembly peut tourner (jamais `eval`) : l'outil Réunion
/// (src/reunion.rs), et lui seul.
pub fn csp_with_wasm() -> String {
    CSP.replace("script-src 'self'", "script-src 'self' 'wasm-unsafe-eval'")
}

pub async fn security_headers(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();

    // Une réponse peut poser une CSP plus stricte encore : c'est le cas d'un
    // fichier téléchargé (`sandbox`, voir src/files). On ne la remplace pas.
    if !headers.contains_key(header::CONTENT_SECURITY_POLICY) {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CSP),
        );
    }
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // Une page peut poser une politique plus stricte (`/rejoindre` : no-referrer).
    if !headers.contains_key(header::REFERRER_POLICY) {
        headers.insert(
            header::REFERRER_POLICY,
            HeaderValue::from_static("same-origin"),
        );
    }
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    // Réunion ouvre le micro pour ses pages (src/reunion.rs).
    headers
        .entry(HeaderName::from_static("permissions-policy"))
        .or_insert(HeaderValue::from_static(
            "camera=(), microphone=(), geolocation=(), payment=()",
        ));
    headers.insert(
        HeaderName::from_static("cross-origin-opener-policy"),
        HeaderValue::from_static("same-origin"),
    );
    if state.config.is_https() {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000; includeSubDomains"),
        );
    }
    // Les pages sont personnelles : aucun cache partagé ne doit les garder.
    // Les fichiers statiques posent leur propre Cache-Control (un an).
    if !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-cache"),
        );
        // Au retour arrière, Safari remontre une page `no-cache` de son cache
        // sans la revalider, sauf si le cookie de session a changé.
        headers.append(header::VARY, HeaderValue::from_static("cookie"));
    }
    response
}

/// Vrai si chaque `Set-Cookie` répète un cookie (nom et valeur) que le client vient d'envoyer.
fn only_renews_cookies(sent: &[String], response: &HeaderMap) -> bool {
    response.get_all(header::SET_COOKIE).iter().all(|set| {
        set.to_str()
            .ok()
            .and_then(|v| v.split(';').next())
            .is_some_and(|pair| sent.iter().any(|s| s == pair.trim()))
    })
}

/// Au-delà, une page n'est pas hachée (la Notes complète d'un compte très
/// chargé reste sous cette taille ; un flux ou un export passe tel quel).
const ETAG_MAX: u64 = 4 * 1024 * 1024;

/// `ETag` faible et `304 Not Modified` pour les pages HTML d'un compte.
///
/// Placée **sous** la compression (elle hache le HTML, pas le gzip) et
/// **au-dessus** de `security_headers` (qui a déjà posé `private, no-cache`).
/// Le hachage porte sur la page que cette session vient de recevoir, rendue
/// pour elle : l'`ETag` d'un autre compte ne correspond jamais (un 304 ne dit
/// rien qu'il ne sache déjà). La page est rendue dans tous les cas : on
/// économise les octets, pas le calcul.
///
/// Jamais d'`ETag` : hors GET, hors 200 HTML, pour un fragment htmx, quand la
/// réponse pose un cookie que le client n'a pas déjà (nouvelle session,
/// connexion, déconnexion), ou son propre `Cache-Control` (fichier, export,
/// page publique) ou n'a pas de taille connue (flux). Le renouvellement
/// glissant de la session (même cookie, nouvelle échéance, sur chaque page)
/// n'en est pas un : le 304 garde son `Set-Cookie`, la session se prolonge.
pub async fn etag(request: Request, next: Next) -> Response {
    let eligible =
        request.method() == Method::GET && !crate::web::is_fragment_request(request.headers());
    let if_none_match: Vec<HeaderValue> = request
        .headers()
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .cloned()
        .collect();
    let sent_cookies: Vec<String> = request
        .headers()
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .map(|pair| pair.trim().to_string())
        .collect();
    let response = next.run(request).await;
    let is_page = response.status() == StatusCode::OK
        && only_renews_cookies(&sent_cookies, response.headers())
        && !response.headers().contains_key(header::ETAG)
        && response
            .headers()
            .get(header::CACHE_CONTROL)
            .map(HeaderValue::as_bytes)
            == Some(b"private, no-cache".as_slice())
        && response
            .headers()
            .get(header::CONTENT_TYPE)
            .is_some_and(|t| t.as_bytes().starts_with(b"text/html"));
    if !eligible || !is_page {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    if HttpBody::size_hint(&body)
        .exact()
        .is_none_or(|n| n > ETAG_MAX)
    {
        return Response::from_parts(parts, body);
    }
    let Ok(bytes) = axum::body::to_bytes(body, ETAG_MAX as usize).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let digest = Sha256::digest(&bytes);
    let tag = format!("W/\"{}\"", crate::files::to_hex(&digest[..16]));
    let quoted = &tag[2..];
    let matches = if_none_match.iter().any(|value| {
        value.to_str().is_ok_and(|list| {
            list.split(',')
                .map(str::trim)
                .any(|candidate| candidate == "*" || candidate.trim_start_matches("W/") == quoted)
        })
    });
    parts.headers.insert(
        header::ETAG,
        HeaderValue::from_str(&tag).expect("hexadécimal"),
    );
    if matches {
        parts.status = StatusCode::NOT_MODIFIED;
        parts.headers.remove(header::CONTENT_TYPE);
        parts.headers.remove(header::CONTENT_LENGTH);
        return Response::from_parts(parts, axum::body::Body::empty());
    }
    Response::from_parts(parts, axum::body::Body::from(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn avec_cookie(set: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::SET_COOKIE, HeaderValue::from_str(set).unwrap());
        h
    }

    #[test]
    fn seul_le_renouvellement_du_cookie_envoye_permet_un_etag() {
        let sent = vec!["theme=sombre".to_string(), "dashu=abc".to_string()];
        assert!(only_renews_cookies(&sent, &HeaderMap::new()));
        assert!(only_renews_cookies(
            &sent,
            &avec_cookie("dashu=abc; HttpOnly; Max-Age=60")
        ));
        // autre valeur (connexion, nouvelle session), cookie absent, déconnexion
        assert!(!only_renews_cookies(
            &sent,
            &avec_cookie("dashu=xyz; HttpOnly")
        ));
        assert!(!only_renews_cookies(
            &[],
            &avec_cookie("dashu=abc; HttpOnly")
        ));
        assert!(!only_renews_cookies(
            &sent,
            &avec_cookie("dashu=; Max-Age=0")
        ));
    }
}
