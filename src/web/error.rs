//! Erreurs applicatives et pages d'erreur.
//!
//! Les handlers renvoient `Result<_, AppError>`. La réponse d'erreur ne porte
//! qu'un marqueur [`ErrorInfo`] ; c'est le middleware [`error_pages`] qui
//! choisit la forme finale, parce que lui seul voit la requête :
//!   * navigation normale ou `hx-boost` -> page d'erreur complète,
//!   * fragment htmx (widget, sauvegarde…) -> une ligne de texte à insérer.

use askama::Template;
use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Response};
use chrono::Timelike;

#[derive(Debug)]
pub enum AppError {
    NotFound,
    Forbidden,
    /// Écriture refusée à un compte dont l'essai est fini (`essai`).
    LectureSeule,
    /// Écriture d'une note ou d'un fichier que son auteur a laissé en lecture
    /// seule aux autres (`verrou`), avec le message à afficher.
    Protege(String),
    BadRequest(String),
    /// Envoi plus gros que la limite (413), avec le message à afficher.
    TooLarge(String),
    /// Service dont dépend la page indisponible pour l'instant (503), avec le
    /// message à afficher : le service de conversion pour le PDF d'une note.
    Unavailable(String),
    Internal(anyhow::Error),
}

/// Toute erreur inattendue (SQL, session, réseau…) devient une erreur 500.
impl<E: Into<anyhow::Error>> From<E> for AppError {
    fn from(error: E) -> Self {
        Self::Internal(error.into())
    }
}

pub type AppResult<T> = Result<T, AppError>;

/// Marqueur posé sur une réponse d'erreur, lu par [`error_pages`].
#[derive(Clone)]
pub struct ErrorInfo {
    pub status: StatusCode,
    pub message: String,
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::NotFound => (
                StatusCode::NOT_FOUND,
                "Cette page n'existe pas, ou plus.".to_string(),
            ),
            Self::Forbidden => (
                StatusCode::FORBIDDEN,
                "La page a expiré. Recharge-la et réessaie.".to_string(),
            ),
            Self::LectureSeule => (StatusCode::FORBIDDEN, crate::essai::MESSAGE.to_string()),
            // 423 et pas 403 : la page de l'éditeur lit un 403 comme une session finie.
            Self::Protege(message) => (StatusCode::LOCKED, message),
            Self::BadRequest(message) => (StatusCode::BAD_REQUEST, message),
            Self::TooLarge(message) => (StatusCode::PAYLOAD_TOO_LARGE, message),
            Self::Unavailable(message) => (StatusCode::SERVICE_UNAVAILABLE, message),
            Self::Internal(error) => {
                // Le détail part dans les logs, jamais dans la page.
                tracing::error!(error = format!("{error:#}"), "erreur interne");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Une erreur est survenue de notre côté. Réessaie dans un instant.".to_string(),
                )
            }
        };
        let mut response = (status, message.clone()).into_response();
        response
            .extensions_mut()
            .insert(ErrorInfo { status, message });
        response
    }
}

#[derive(Template)]
#[template(path = "error.html")]
struct ErrorPage<'a> {
    code: u16,
    title: &'a str,
    message: &'a str,
    /// Le ciel de l'heure ([`ciel`]).
    ciel: &'static str,
    /// L'étape d'après, en plus de l'accueil : adresse et libellé.
    suite: Option<(String, &'static str)>,
}

/// Le ciel de l'heure qu'il est à Paris, pour `_ciel.html`.
pub(crate) fn ciel_du_moment() -> &'static str {
    ciel(crate::time::paris(crate::time::now()).hour())
}

/// Le ciel d'une page d'erreur ou de connexion selon l'heure de Paris
/// (app.css, `data-ciel`). La page hors ligne (`src/push/sw.js`) suit les mêmes heures.
fn ciel(heure: u32) -> &'static str {
    match heure {
        6..=8 => "aube",
        9..=16 => "jour",
        17..=20 => "soir",
        _ => "nuit",
    }
}

/// La page de ce site d'où vient un formulaire refusé (en-tête `Referer`) :
/// seulement son chemin.
fn page_d_avant(headers: &HeaderMap) -> Option<String> {
    let uri: Uri = headers.get(header::REFERER)?.to_str().ok()?.parse().ok()?;
    let hote = headers.get(header::HOST)?.to_str().ok()?;
    if !uri.authority()?.as_str().eq_ignore_ascii_case(hote) {
        return None;
    }
    let chemin = uri.path_and_query()?.as_str();
    (chemin.starts_with('/') && !chemin.starts_with("//") && !chemin.contains('\\'))
        .then(|| chemin.to_string())
}

/// Middleware : met en forme les réponses d'erreur selon le type de requête.
pub async fn error_pages(request: Request, next: Next) -> Response {
    let fragment = super::is_fragment_request(request.headers());
    let is_get = request.method() == axum::http::Method::GET;
    let avant = page_d_avant(request.headers());
    let response = next.run(request).await;

    let info = match response.extensions().get::<ErrorInfo>().cloned() {
        Some(info) => info,
        // Refus venant d'axum lui-même (identifiant non numérique dans l'URL,
        // formulaire incomplet…) : il répond en texte brut et en anglais.
        None if response.status().is_client_error() && is_plain_text(&response) => {
            // Une adresse comme /notes/abc ne désigne aucune page : 404, pas 400.
            let status = match response.status() {
                StatusCode::BAD_REQUEST if is_get => StatusCode::NOT_FOUND,
                other => other,
            };
            let message = match status {
                StatusCode::NOT_FOUND => "Cette page n'existe pas, ou plus.",
                StatusCode::METHOD_NOT_ALLOWED => "Cette action n'est pas possible ici.",
                StatusCode::PAYLOAD_TOO_LARGE => {
                    "Ce contenu est trop volumineux : raccourcis-le et réessaie."
                }
                _ => "Cette demande n'a pas abouti. Recharge la page et réessaie.",
            };
            ErrorInfo {
                status,
                message: message.to_string(),
            }
        }
        None => return response,
    };

    if fragment {
        let body = format!(
            r#"<p class="frag-error" role="alert">{}</p>"#,
            super::escape(&info.message)
        );
        return (info.status, Html(body)).into_response();
    }

    let title = match info.status {
        StatusCode::NOT_FOUND => "Page introuvable",
        StatusCode::FORBIDDEN => "Action refusée",
        StatusCode::LOCKED => "Lecture seule",
        StatusCode::BAD_REQUEST => "Requête invalide",
        StatusCode::TOO_MANY_REQUESTS => "Trop de tentatives",
        StatusCode::PAYLOAD_TOO_LARGE => "Trop volumineux",
        StatusCode::SERVICE_UNAVAILABLE => "Indisponible pour l'instant",
        StatusCode::INTERNAL_SERVER_ERROR => "Ça vient de nous",
        _ => "Erreur",
    };
    // Une page qui n'a pas pu s'ouvrir se recharge (`href` vide : la même
    // adresse) ; un envoi refusé ramène au formulaire.
    let suite = if !is_get {
        avant.map(|page| (page, "Revenir à la page"))
    } else if info.status.is_server_error() || info.status == StatusCode::TOO_MANY_REQUESTS {
        Some((String::new(), "Réessayer"))
    } else {
        None
    };
    let page = ErrorPage {
        code: info.status.as_u16(),
        title,
        message: &info.message,
        ciel: ciel_du_moment(),
        suite,
    };
    match page.render() {
        Ok(html) => (info.status, Html(html)).into_response(),
        Err(_) => (info.status, info.message).into_response(),
    }
}

fn is_plain_text(response: &Response) -> bool {
    response
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/plain"))
}

/// Route de repli : toute URL inconnue.
pub async fn not_found() -> AppError {
    AppError::NotFound
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn le_retour_reste_sur_ce_site() {
        let avant = |referer: &'static str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::HOST, HeaderValue::from_static("app.exemple.fr"));
            headers.insert(header::REFERER, HeaderValue::from_static(referer));
            page_d_avant(&headers)
        };
        assert_eq!(page_d_avant(&HeaderMap::new()), None);
        assert_eq!(
            avant("https://app.exemple.fr/e/ecole/tasks?colonne=todo").as_deref(),
            Some("/e/ecole/tasks?colonne=todo")
        );
        assert_eq!(avant("https://autre.exemple/x"), None);
        assert_eq!(avant("https://app.exemple.fr//evil.exemple"), None);
    }

    #[test]
    fn un_ciel_par_moment_de_la_journee() {
        let jour: Vec<_> = [0, 5, 6, 8, 9, 16, 17, 20, 21, 23].map(ciel).into();
        assert_eq!(
            jour,
            [
                "nuit", "nuit", "aube", "aube", "jour", "jour", "soir", "soir", "nuit", "nuit"
            ]
        );
    }
}
