//! Réunion : outil réservé, à l'essai (`dashu tools grant <email> reunion`).
//!
//! Le navigateur transcrit et reconnaît les voix lui-même : aucun son n'arrive
//! ici. Le serveur donne la page, ses scripts et le moteur (TinyASR, Nemotron 3
//! Diarization, ONNX Runtime Web : 156 Mo posés hors du binaire par
//! `dashu-reunion`), puis range la note. Comme 1Life, toutes ces adresses
//! répondent 404 à un compte non autorisé, scripts compris : ils ne sont pas dans
//! `static/`.

use askama::Template;
use axum::Form;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;

use crate::auth::session::{Ctx, Shell};
use crate::spaces::Space;
use crate::web::{self, AppError, AppResult};
use crate::{AppState, notes, registry, time};

/// Identifiant de l'outil dans le registre.
pub const TOOL: &str = "reunion";

/// Nos scripts et notre style, dans le binaire.
const APP: &[(&str, &str)] = &[
    (
        "reunion.css",
        include_str!("../frontend/reunion/reunion.css"),
    ),
    (
        "reunion.mjs",
        include_str!("../frontend/reunion/reunion.mjs"),
    ),
    ("fusion.mjs", include_str!("../frontend/reunion/fusion.mjs")),
    ("capture.js", include_str!("../frontend/reunion/capture.js")),
    (
        "texte-worker.js",
        include_str!("../frontend/reunion/texte-worker.js"),
    ),
    (
        "voix-worker.mjs",
        include_str!("../frontend/reunion/voix-worker.mjs"),
    ),
    ("voix.mjs", include_str!("../frontend/reunion/voix.mjs")),
];

/// Le moteur, sous les noms que pose `deploy/lxc/dashu-reunion`. Un fichier qui
/// change de contenu demande `moteur-2` : le navigateur garde ceux-ci un mois.
const MOTEUR: &[&str] = &[
    "ort.wasm.min.mjs",
    "ort-wasm-simd-threaded.mjs",
    "ort-wasm-simd-threaded.wasm",
    "tinyasr.wasm",
    "tinyasr-relaxed.wasm",
    "fr-de.tzf.gz",
    "silero_vad.onnx.gz",
    "tinypar.tpar.gz",
    "nemotron.onnx",
];

fn mime(nom: &str) -> &'static str {
    match nom.rsplit('.').next() {
        Some("css") => "text/css; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("wasm") => "application/wasm",
        _ => "application/octet-stream",
    }
}

/// Le compte a l'outil, sinon 404 (sans session aussi).
fn autorise(ctx: Result<Ctx, Response>) -> AppResult<Ctx> {
    let ctx = ctx.map_err(|_| AppError::NotFound)?;
    if ctx.tools.tool(TOOL).is_none() {
        return Err(AppError::NotFound);
    }
    Ok(ctx)
}

/// Ce que ces pages permettent en plus, et elles seules : WebAssembly, le micro,
/// le son d'un onglet. L'isolation donne plusieurs fils au moteur des voix. Les
/// scripts des workers portent aussi ces en-têtes : un worker suit les siens.
fn ouvrir(mut reponse: Response) -> Response {
    let h = reponse.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_str(&web::headers::csp_with_wasm()).expect("ASCII"),
    );
    h.insert(
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static(
            "camera=(), microphone=(self), display-capture=(self), geolocation=(), payment=()",
        ),
    );
    h.insert(
        HeaderName::from_static("cross-origin-embedder-policy"),
        HeaderValue::from_static("require-corp"),
    );
    reponse
}

#[derive(Template)]
#[template(path = "reunion.html")]
struct Page {
    shell: Shell,
    spaces: Vec<Space>,
    retour: String,
}

/// `GET /reunion` : un document à part, comme un tableau (`tableaux::pages`), car
/// sa CSP est celle du document.
pub async fn page(ctx: Result<Ctx, Response>, headers: HeaderMap) -> AppResult<Response> {
    let ctx = autorise(ctx)?;
    if let Some(back) = registry::guard(&ctx, TOOL).await? {
        return Ok(back);
    }
    let base = format!("/e/{}", ctx.active.slug);
    if headers.contains_key("hx-request") {
        return Ok([("hx-redirect", format!("{base}/reunion"))].into_response());
    }
    Ok(ouvrir(web::html(Page {
        shell: ctx.shell(TOOL).await?,
        spaces: ctx.spaces.clone(),
        retour: format!("{base}/"),
    })))
}

/// `GET /reunion/app/{nom}`
pub async fn app(ctx: Result<Ctx, Response>, Path(nom): Path<String>) -> AppResult<Response> {
    autorise(ctx)?;
    let (_, texte) = APP
        .iter()
        .find(|(n, _)| *n == nom)
        .ok_or(AppError::NotFound)?;
    Ok(ouvrir(
        ([(header::CONTENT_TYPE, mime(&nom))], *texte).into_response(),
    ))
}

/// `GET /reunion/moteur-1/{nom}` : seulement un nom de la liste, donc jamais un
/// autre fichier du disque.
pub async fn moteur(
    ctx: Result<Ctx, Response>,
    State(state): State<AppState>,
    Path(nom): Path<String>,
) -> AppResult<Response> {
    autorise(ctx)?;
    if !MOTEUR.contains(&nom.as_str()) {
        return Err(AppError::NotFound);
    }
    let fichier = match tokio::fs::File::open(state.config.reunion_dir.join(&nom)).await {
        Ok(fichier) => fichier,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(AppError::NotFound),
        Err(e) => return Err(e.into()),
    };
    let taille = fichier.metadata().await?.len();
    let corps = axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(fichier));
    Ok(ouvrir(
        (
            [
                (header::CONTENT_TYPE, mime(&nom).to_string()),
                (header::CONTENT_LENGTH, taille.to_string()),
                (header::CACHE_CONTROL, "private, max-age=2592000".into()),
                // Pas recompressé (`not_a_download`) : 100 Mo coûteraient trop au serveur.
                (header::CONTENT_DISPOSITION, "inline".into()),
            ],
            corps,
        )
            .into_response(),
    ))
}

#[derive(Deserialize)]
pub struct NouvelleNote {
    titre: String,
    texte: String,
    space_id: i64,
}

/// `POST /reunion/note` : le texte relu devient une note ; la page l'ouvre.
pub async fn note(
    ctx: Result<Ctx, Response>,
    State(state): State<AppState>,
    Form(form): Form<NouvelleNote>,
) -> AppResult<Response> {
    let ctx = autorise(ctx)?;
    let espace = ctx
        .spaces
        .iter()
        .find(|s| s.id == form.space_id)
        .ok_or(AppError::NotFound)?;
    let texte = notes::normalize_newlines(&form.texte);
    if texte.trim().is_empty() || texte.chars().count() > crate::api::BODY_MAX_CHARS {
        return Ok((
            StatusCode::UNPROCESSABLE_ENTITY,
            axum::Json(json!({ "erreur": "Texte vide, ou trop long pour une seule note : copie-le en plusieurs parties." })),
        )
            .into_response());
    }
    let titre: String = form
        .titre
        .trim()
        .chars()
        .take(notes::TITLE_MAX_CHARS)
        .collect();
    let now = time::now();
    let mut tx = state.db.begin().await?;
    let id = sqlx::query!(
        "INSERT INTO notes (user_id, space_id, created_at, updated_at) VALUES (?, ?, ?, ?)",
        ctx.user.id,
        espace.id,
        now,
        now
    )
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    notes::cle::ecrire(&mut tx, id, &titre, &texte).await?;
    tx.commit().await?;
    notes::attach_tag(&state.db, ctx.user.id, id, "reunion").await?;
    Ok(axum::Json(json!({ "url": format!("/e/{}/notes/{id}", espace.slug) })).into_response())
}
