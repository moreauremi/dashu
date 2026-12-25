//! La page de l'éditeur ouverte par l'app iPhone (`GET /app/notes/{id}`,
//! ios/ARCHITECTURE.md § 3.3). Le billet et la session bridée sont l'affaire
//! de l'appelant (lot S1) : ici, le contenu de la page, une fois `Ctx` admis.

use askama::Template;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, header};
use axum::response::Response;

use crate::AppState;
use crate::auth::session::Ctx;
use crate::web::{self, AppError, AppResult};

/// Plus stricte que celle du site : aucune image distante (elle livrerait à
/// l'auteur l'adresse IP et l'heure de lecture) et aucun formulaire ailleurs.
/// La page d'un tableau (`super::tableaux`) a la même.
pub(super) const CSP: &str = "default-src 'none'; \
    script-src 'self'; \
    style-src 'self'; \
    img-src 'self' data:; \
    font-src 'self'; \
    connect-src 'self'; \
    form-action 'self'; \
    frame-ancestors 'none'; \
    base-uri 'none'";

#[derive(Template)]
#[template(path = "appli/note.html")]
struct PageNote {
    id: i64,
    spellcheck: bool,
}

/// La page ne contient ni le titre ni le texte : ils arrivent par le direct,
/// qui refait son propre contrôle. Le 404 dit à l'app que la note a disparu.
pub async fn page(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    if ctx.lecture_seule {
        return Err(AppError::LectureSeule);
    }
    sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM notes
           WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)"#,
        id,
        ctx.user.id
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or(AppError::NotFound)?;
    state.live.doute(id);

    let mut response = web::html(PageNote {
        id,
        spellcheck: ctx.user.spellcheck,
    });
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CSP),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}
