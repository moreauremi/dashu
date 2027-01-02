//! Outils (v2) : compression d'un fichier en une copie plus légère, et
//! conversions du menu « Convertir » (photo en JPEG, PNG ou WebP, vidéo en
//! MP4, son en MP3, pages d'un PDF). L'original est toujours gardé. L'onglet
//! Outils reçoit en plus des fichiers pas encore rangés (voir [`page`]).
//!
//! dashu ne lance aucune conversion lui-même : il est limité à 512 Mo et n'a
//! aucun droit. Le travail passe par un dossier partagé `WORK_DIR/jobs/<id>/` :
//!   1. dashu y copie le fichier (`input.<ext>`) et écrit `job.json` en
//!      dernier : le dossier n'est visible qu'une fois prêt ;
//!   2. le service `dashu-worker` ([`worker`]), sans réseau et sans accès à
//!      la base ni aux fichiers rangés, produit `output.<ext>`, écrit
//!      `progress` au fil de l'eau, puis `done` ou `error` ;
//!   3. dashu relève le résultat ([`spawn_collector`] : quatre fois par seconde
//!      tant qu'une tâche est en cours, toutes les 2 secondes sinon), le range
//!      parmi les fichiers de l'espace et efface le dossier.

pub mod telechargeur;
pub mod worker;

use std::path::{Path as FsPath, PathBuf};

use anyhow::Context as _;
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::config::FilesConfig;
use crate::files::{self, human_size};
use crate::time;
use crate::verrou::{self, Element, Sorte};
use crate::web::{self, AppError, AppResult, see_other};

/// Une tâche sans résultat au bout de ce délai est déclarée en échec : le
/// service de conversion ne tourne sans doute pas.
const STALE_JOB_SECONDS: i64 = 24 * 3600;
/// Délai laissé à une tâche inscrite pour avoir son dossier de travail.
const DOSSIER_ATTENDU_SECONDES: i64 = 5;
/// Les tâches terminées restent affichées ce temps-là.
const RECENT_JOB_SECONDS: i64 = 10 * 60;

/// Ce que le service de conversion doit faire : le contenu de `job.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobSpec {
    #[serde(default)]
    pub task: Task,
    pub media: Media,
    /// Nom du fichier d'entrée dans le dossier de la tâche.
    pub input: String,
    /// Nom du fichier à produire.
    pub output: String,
    /// Vignette : grand aperçu à produire en plus (photo HEIC, PDF, vidéo).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    /// Conversion : la sortie choisie dans le menu « Convertir ».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Conversion>,
    /// PDF : première et dernière page à garder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<(u32, u32)>,
}

/// Sorte de tâche.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Task {
    /// Copie plus légère du fichier (bouton « Compresser »).
    #[default]
    Compress,
    /// Vignette de la liste et grand aperçu, faits à l'arrivée du fichier.
    Thumbnail,
    /// Conversion choisie dans le menu « Convertir » (voir [`Conversion`]).
    Convert,
}

/// Famille de fichier, qui décide de la façon de compresser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Media {
    /// MP4 H.264, 1080p au plus, qualité CRF 23, son AAC 128 kb/s.
    Video,
    /// JPEG, 2560 px au plus sur le grand côté, qualité 82.
    Image,
    /// Photo d'iPhone : décodée par libheif, puis comme `Image`.
    Heic,
    /// Ghostscript, réglage « ebook » (images à 150 dpi).
    Pdf,
    /// Son : lu par ffmpeg (conversion en MP3 seulement).
    Audio,
    /// Markdown ou texte : lu par pandoc (conversion en PDF, HTML ou DOCX
    /// seulement ; pas de compression ni de vignette).
    Document,
}

impl Media {
    /// Compression possible pour ce type MIME, ou `None`.
    pub fn for_mime(mime: &str) -> Option<Self> {
        match mime {
            "application/pdf" => Some(Self::Pdf),
            "image/heic" | "image/heif" => Some(Self::Heic),
            // Pas le GIF : il perdrait son animation.
            "image/jpeg" | "image/png" | "image/webp" => Some(Self::Image),
            m if m.starts_with("video/") => Some(Self::Video),
            _ => None,
        }
    }

    /// Façon de lire un fichier à convertir, ou `None`.
    pub fn for_input(mime: &str) -> Option<Self> {
        match mime {
            "image/gif" => Some(Self::Image),
            m if m.starts_with("audio/") => Some(Self::Audio),
            "text/markdown" | "text/plain" => Some(Self::Document),
            _ => Self::for_mime(mime),
        }
    }

    /// Vignette possible pour ce type MIME (le GIF compris : sa première image).
    pub fn for_thumbnail(mime: &str) -> Option<Self> {
        match mime {
            "image/gif" => Some(Self::Image),
            _ => Self::for_mime(mime),
        }
    }

    /// Un grand aperçu est fait en plus de la vignette : les navigateurs
    /// n'affichent pas le HEIC ni (dans dashu) le PDF, et une vidéo a besoin
    /// d'une image avant sa lecture.
    pub fn wants_preview(self) -> bool {
        matches!(self, Self::Heic | Self::Pdf | Self::Video)
    }

    pub fn output_ext(self) -> &'static str {
        match self {
            Self::Video => "mp4",
            Self::Image | Self::Heic => "jpg",
            Self::Pdf | Self::Document => "pdf",
            Self::Audio => "mp3",
        }
    }
}

/// Ce que propose le menu « Convertir » d'un fichier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Conversion {
    /// Copie plus légère (réglages par famille, voir [`Media`]).
    Compress,
    Jpg,
    Png,
    /// WebP sans perte : l'encodeur de la crate `image` ne fait que ça.
    Webp,
    /// Vidéo en MP4 (H.264 et AAC), dans sa définition d'origine.
    Mp4,
    /// Le son d'une vidéo ou d'un fichier audio, en MP3.
    Mp3,
    /// Une plage de pages d'un PDF, dans un nouveau PDF.
    Pages,
    /// Un document (Markdown, texte) en PDF, par pandoc et Typst.
    Pdf,
    /// Un document en page HTML autonome (servie en téléchargement).
    Html,
    /// Un document en DOCX (Word, LibreOffice).
    Docx,
}

impl Conversion {
    pub const ALL: [Self; 10] = [
        Self::Compress,
        Self::Jpg,
        Self::Png,
        Self::Webp,
        Self::Mp4,
        Self::Mp3,
        Self::Pages,
        Self::Pdf,
        Self::Html,
        Self::Docx,
    ];

    /// Valeur envoyée par le formulaire (et rangée dans `jobs.target`).
    pub fn key(self) -> &'static str {
        match self {
            Self::Compress => "compress",
            Self::Jpg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Mp4 => "mp4",
            Self::Mp3 => "mp3",
            Self::Pages => "pages",
            Self::Pdf => "pdf",
            Self::Html => "html",
            Self::Docx => "docx",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.key() == key)
    }

    /// Libellé du menu.
    pub fn label(self) -> &'static str {
        match self {
            Self::Compress => "Compresser",
            Self::Jpg => "En JPEG",
            Self::Png => "En PNG",
            Self::Webp => "En WebP",
            Self::Mp4 => "En MP4",
            Self::Mp3 => "Le son en MP3",
            Self::Pages => "Extraire des pages",
            Self::Pdf => "En PDF",
            Self::Html => "En page web (HTML)",
            Self::Docx => "En Word (DOCX)",
        }
    }

    /// Extension du fichier produit (la compression garde celle de sa famille).
    fn ext(self, media: Media) -> &'static str {
        match self {
            Self::Compress => media.output_ext(),
            Self::Jpg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Mp4 => "mp4",
            Self::Mp3 => "mp3",
            Self::Pages | Self::Pdf => "pdf",
            Self::Html => "html",
            Self::Docx => "docx",
        }
    }
}

/// Conversions possibles pour un type MIME, dans l'ordre du menu : celles
/// des outils installés sur le serveur (ffmpeg, Ghostscript, libheif, pandoc
/// et Typst).
pub fn conversions_for(mime: &str) -> Vec<Conversion> {
    use Conversion::*;
    let mut out = Vec::new();
    if Media::for_mime(mime).is_some() {
        out.push(Compress);
    }
    match mime {
        "image/jpeg" => out.extend([Png, Webp]),
        "image/png" => out.extend([Jpg, Webp]),
        "image/webp" => out.extend([Jpg, Png]),
        "image/gif" | "image/heic" | "image/heif" => out.extend([Jpg, Png, Webp]),
        "video/mp4" => out.push(Mp3),
        m if m.starts_with("video/") => out.extend([Mp4, Mp3]),
        "audio/mpeg" => {}
        m if m.starts_with("audio/") => out.push(Mp3),
        "application/pdf" => out.push(Pages),
        "text/markdown" | "text/plain" => out.extend([Pdf, Html, Docx]),
        _ => {}
    }
    out
}

/// Plage de pages tapée dans le menu : « 2-4 », « 2 – 4 » ou « 3 ». Deux
/// nombres de 1 à 9999 dans l'ordre, rien d'autre : la valeur ne part jamais
/// telle quelle vers Ghostscript.
pub fn parse_pages(text: &str) -> Option<(u32, u32)> {
    let page = |s: &str| {
        s.trim()
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=9999).contains(n))
    };
    let text = text.trim();
    let (first, last) = match text.split_once(['-', '–']) {
        Some((a, b)) => (page(a)?, page(b)?),
        None => (page(text)?, page(text)?),
    };
    (first <= last).then_some((first, last))
}

/// Partie du nom avant l'extension.
fn stem(source: &str) -> &str {
    match source.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => source,
    }
}

/// Nom du fichier produit : « photo.heic » -> « photo.jpg », « cours.pdf »
/// -> « cours (pages 2-4).pdf », compression -> « … (compressé).… ».
pub fn result_name(source: &str, spec: &JobSpec) -> String {
    let stem = stem(source);
    match (spec.to, spec.pages) {
        (Some(Conversion::Pages), Some((a, b))) if a == b => {
            files::clean_name(&format!("{stem} (page {a}).pdf"))
        }
        (Some(Conversion::Pages), Some((a, b))) => {
            files::clean_name(&format!("{stem} (pages {a}-{b}).pdf"))
        }
        (Some(to), _) if to != Conversion::Compress => {
            files::clean_name(&format!("{stem}.{}", to.ext(spec.media)))
        }
        _ => compressed_name(source, spec.media),
    }
}

/// Nom de la copie compressée : « IMG_1234.MOV » -> « IMG_1234 (compressé).mp4 ».
pub fn compressed_name(source: &str, media: Media) -> String {
    let stem = stem(source);
    files::clean_name(&format!("{stem} (compressé).{}", media.output_ext()))
}

/// Dossier de travail d'une tâche.
pub fn job_dir(work_dir: &FsPath, id: i64) -> PathBuf {
    work_dir.join("jobs").join(id.to_string())
}

// ---------------------------------------------------------------------
// Lancer une compression
// ---------------------------------------------------------------------

/// `POST /files/{id}/compress` : lance la compression d'un fichier. Le
/// résultat ira dans le même espace que l'original.
pub async fn compress(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<CompressForm>,
) -> AppResult<Response> {
    start(&ctx, &state, id, Conversion::Compress, None).await?;
    ctx.flash_ok("Compression lancée : la copie apparaîtra dans la liste")
        .await?;
    // Retour à la page d'où l'on vient, comme après une conversion.
    Ok(see_other(match form.next.as_deref() {
        Some(next) => web::local_path(Some(next)),
        None => "/files",
    }))
}

#[derive(Deserialize, Default)]
pub struct CompressForm {
    /// Page où revenir ; la liste des fichiers sans précision.
    next: Option<String>,
}

#[derive(Deserialize)]
pub struct ConvertForm {
    pub(crate) to: String,
    /// PDF : « 2-4 », ou « 3 ».
    pub(crate) pages: Option<String>,
    /// Page où revenir : la liste, l'aperçu du fichier, l'onglet Outils.
    pub(crate) next: Option<String>,
}

pub(crate) const IMPOSSIBLE: &str = "Cette conversion n'est pas possible pour ce fichier.";

/// `POST /files/{id}/convert` : lance une conversion du menu « Convertir ».
/// Le résultat ira dans le même espace que l'original.
pub async fn convert(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<ConvertForm>,
) -> AppResult<Response> {
    let to =
        Conversion::from_key(&form.to).ok_or_else(|| AppError::BadRequest(IMPOSSIBLE.into()))?;
    let pages = match to {
        Conversion::Pages => Some(
            parse_pages(form.pages.as_deref().unwrap_or_default()).ok_or_else(|| {
                AppError::BadRequest("Pages à extraire : par exemple 2-4.".into())
            })?,
        ),
        _ => None,
    };
    start(&ctx, &state, id, to, pages).await?;
    ctx.flash_ok(match to {
        Conversion::Compress => "Compression lancée : la copie apparaîtra dans la liste",
        _ => "Conversion lancée : le résultat apparaîtra dans la liste",
    })
    .await?;
    Ok(see_other(match form.next.as_deref() {
        Some(next) => web::local_path(Some(next)),
        None => "/files",
    }))
}

/// Prépare la tâche d'une compression ou d'une conversion, pour un fichier de
/// l'utilisateur et une sortie que son type permet.
async fn start(
    ctx: &Ctx,
    state: &AppState,
    id: i64,
    to: Conversion,
    pages: Option<(u32, u32)>,
) -> AppResult<()> {
    queue(state, ctx.user.id, id, to, pages, Copie::DeSuite)
        .await
        .map(|_| ())
}

/// Règles automatiques de l'espace d'un fichier qui vient d'arriver : vidéo
/// convertie en MP4, photo HEIC doublée d'un JPEG. N'attend pas la copie du
/// fichier : l'envoi n'a plus qu'à répondre.
pub async fn apply_rules(state: &AppState, user_id: i64, file_id: i64) -> AppResult<()> {
    if state.config.work_dir.is_none() {
        return Ok(());
    }
    let Some(row) = sqlx::query!(
        r#"SELECT f.mime, s.auto_mp4 AS "auto_mp4!: bool", s.auto_heic_jpeg AS "auto_heic_jpeg!: bool"
           FROM files f JOIN spaces s ON s.id = f.space_id
           WHERE f.id = ?2 AND f.expires_at IS NULL
             AND f.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)"#,
        user_id,
        file_id
    )
    .fetch_optional(&state.db)
    .await?
    else {
        return Ok(());
    };
    let wanted = conversions_for(&row.mime);
    if row.auto_mp4 && wanted.contains(&Conversion::Mp4) {
        queue(
            state,
            user_id,
            file_id,
            Conversion::Mp4,
            None,
            Copie::Ensuite,
        )
        .await?;
    }
    if row.auto_heic_jpeg
        && matches!(row.mime.as_str(), "image/heic" | "image/heif")
        && wanted.contains(&Conversion::Jpg)
    {
        queue(
            state,
            user_id,
            file_id,
            Conversion::Jpg,
            None,
            Copie::Ensuite,
        )
        .await?;
    }
    Ok(())
}

/// Met en file la conversion `to` d'un fichier accessible à `user_id` (dans un
/// de ses espaces, ou son Temporaire). Rend le numéro de la tâche. Aussi
/// pour l'API.
pub(crate) async fn queue(
    state: &AppState,
    user_id: i64,
    id: i64,
    to: Conversion,
    pages: Option<(u32, u32)>,
    copie: Copie,
) -> AppResult<i64> {
    let (Some(files), Some(work_dir)) = (&state.config.files, &state.config.work_dir) else {
        return Err(AppError::NotFound);
    };
    let file = files::voir(&state.db, user_id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    let refused = || {
        AppError::BadRequest(match to {
            Conversion::Compress => "Ce type de fichier ne se compresse pas.".into(),
            _ => IMPOSSIBLE.into(),
        })
    };
    if !conversions_for(&file.mime).contains(&to) {
        return Err(refused());
    }
    let media = match to {
        Conversion::Compress => Media::for_mime(&file.mime),
        _ => Media::for_input(&file.mime),
    }
    .ok_or_else(refused)?;
    let (kind, task) = match to {
        Conversion::Compress => ("compress", Task::Compress),
        _ => ("convert", Task::Convert),
    };
    let target = to.key();

    let now = time::now();
    let job_id = sqlx::query!(
        "INSERT INTO jobs (user_id, space_id, kind, target, source_name, source_size, file_id, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        user_id,
        file.space_id,
        kind,
        target,
        file.name,
        file.size,
        id,
        now,
        now
    )
    .execute(&state.db)
    .await?
    .last_insert_rowid();

    let source = file.contenu.chemin(files);
    let spec = JobSpec {
        task,
        media,
        input: format!("input.{}", safe_ext(&file.name)),
        output: format!("output.{}", to.ext(media)),
        preview: None,
        to: (to != Conversion::Compress).then_some(to),
        pages,
    };
    confier(state, work_dir, job_id, &source, &spec, copie).await?;
    Ok(job_id)
}

/// Quand copier le fichier d'une tâche dans son dossier de travail.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Copie {
    /// Avant de rendre la main : une erreur se dit tout de suite.
    DeSuite,
    /// Après la réponse, pour un envoi que quelqu'un attend ([`deposer`]).
    Ensuite,
}

/// Prépare une tâche déjà inscrite dans `jobs`. En cas d'échec, rien n'en reste.
async fn confier(
    state: &AppState,
    work_dir: &FsPath,
    job_id: i64,
    source: &FsPath,
    spec: &JobSpec,
    copie: Copie,
) -> anyhow::Result<()> {
    let prete = match copie {
        Copie::DeSuite => prepare_job(work_dir, job_id, source, spec).await,
        Copie::Ensuite => annoncer_job(work_dir, job_id, spec).await,
    };
    if let Err(error) = prete {
        effacer_job(state, work_dir, job_id).await?;
        return Err(error);
    }
    if copie == Copie::Ensuite {
        deposer_ensuite(state, job_id);
    }
    reveiller();
    Ok(())
}

async fn effacer_job(state: &AppState, work_dir: &FsPath, job_id: i64) -> sqlx::Result<()> {
    let _ = tokio::fs::remove_dir_all(job_dir(work_dir, job_id)).await;
    sqlx::query!("DELETE FROM jobs WHERE id = ?", job_id)
        .execute(&state.db)
        .await?;
    Ok(())
}

/// Ce que demande une tâche dont le fichier n'est pas encore copié. Le service
/// ne lit que `job.json` ; au démarrage, [`reprendre_copies`] lit celui-ci.
const ANNONCE: &str = ".job.json";

/// Dossier d'une tâche dont le fichier sera copié plus tard.
async fn annoncer_job(work_dir: &FsPath, job_id: i64, spec: &JobSpec) -> anyhow::Result<()> {
    let dir = nouveau_dossier(work_dir, job_id).await?;
    tokio::fs::write(dir.join(ANNONCE), serde_json::to_vec_pretty(spec)?).await?;
    Ok(())
}

/// Lance [`deposer`] en tâche de fond, une copie à la fois : vingt photos
/// envoyées d'affilée ne remplissent pas la mémoire (voir [`copy_file`]).
fn deposer_ensuite(state: &AppState, job_id: i64) {
    let state = state.clone();
    tokio::spawn(async move {
        let _seule = state.copies.lock().await;
        if let Err(error) = deposer(&state, job_id).await {
            tracing::warn!(error = format!("{error:#}"), "copie pour une conversion");
        }
    });
}

/// Copie le fichier d'une tâche annoncée, puis la donne au service. Une base
/// fermée (arrêt du serveur) laisse tout en place pour [`reprendre_copies`] ;
/// une copie impossible efface la tâche.
async fn deposer(state: &AppState, job_id: i64) -> anyhow::Result<()> {
    let (Some(files), Some(work_dir)) = (&state.config.files, &state.config.work_dir) else {
        return Ok(());
    };
    let dir = job_dir(work_dir, job_id);
    let Ok(annonce) = tokio::fs::read(dir.join(ANNONCE)).await else {
        return Ok(()); // déjà déposée, ou effacée avec son compte
    };
    let contenu = async || -> sqlx::Result<Option<PathBuf>> {
        let file_id: Option<i64> = sqlx::query_scalar("SELECT file_id FROM jobs WHERE id = ?")
            .bind(job_id)
            .fetch_optional(&state.db)
            .await?
            .flatten();
        Ok(match file_id {
            Some(id) => files::pour_vignette(&state.db, id).await?,
            None => None,
        }
        .map(|file| file.contenu.chemin(files)))
    };
    let Some(source) = contenu().await? else {
        // Fichier effacé depuis : sa tâche est partie avec lui.
        let _ = tokio::fs::remove_dir_all(&dir).await;
        return Ok(());
    };
    let spec = serde_json::from_slice::<JobSpec>(&annonce);
    let copie = match &spec {
        Ok(spec) => {
            // Reste d'une copie coupée par l'arrêt du serveur.
            let _ = tokio::fs::remove_file(dir.join(&spec.input)).await;
            copier_entree(&dir, &source, spec).await
        }
        Err(_) => Ok(()),
    };
    // Effacé pendant la copie, le fichier rend le numéro de sa tâche : ce dossier est
    // peut-être déjà celui d'une autre, à qui on ne touche pas. Sans elle, le ménage passera.
    if contenu().await?.as_ref() != Some(&source) {
        return Ok(());
    }
    let prete = async {
        copie?;
        let spec = spec?;
        publish_job(&dir, &[&dir.join(&spec.input)], &spec).await
    }
    .await;
    if prete.is_err() {
        effacer_job(state, work_dir, job_id).await?;
    }
    prete
}

/// Au démarrage : reprend les copies que l'arrêt du serveur a coupées. Une
/// vignette sans rien à reprendre perd sa tâche : [`backfill_thumbnails`] la
/// redemande.
async fn reprendre_copies(state: &AppState, work_dir: &FsPath) -> anyhow::Result<()> {
    let jobs: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, kind FROM jobs WHERE status = 'queued' AND kind <> 'download' ORDER BY id",
    )
    .fetch_all(&state.db)
    .await?;
    for (id, kind) in jobs {
        let dir = job_dir(work_dir, id);
        if dir.join("job.json").exists() {
            continue;
        }
        if dir.join(ANNONCE).exists() {
            deposer_ensuite(state, id);
        } else if kind == "thumbnail" {
            effacer_job(state, work_dir, id).await?;
        }
    }
    Ok(())
}

/// Prépare le dossier d'une tâche : copie du fichier, puis `job.json`.
async fn prepare_job(
    work_dir: &FsPath,
    job_id: i64,
    source: &FsPath,
    spec: &JobSpec,
) -> anyhow::Result<()> {
    let dir = nouveau_dossier(work_dir, job_id).await?;
    copier_entree(&dir, source, spec).await?;
    publish_job(&dir, &[&dir.join(&spec.input)], spec).await
}

async fn nouveau_dossier(work_dir: &FsPath, job_id: i64) -> anyhow::Result<PathBuf> {
    let dir = job_dir(work_dir, job_id);
    // SQLite redonne le numéro d'une tâche effacée : un ancien `done` ferait
    // passer la nouvelle pour finie.
    let _ = tokio::fs::remove_dir_all(&dir).await;
    tokio::fs::create_dir_all(&dir)
        .await
        .context("dossier de travail d'une tâche")?;
    Ok(dir)
}

async fn copier_entree(dir: &FsPath, source: &FsPath, spec: &JobSpec) -> anyhow::Result<()> {
    // Une copie, pas un lien : le service de conversion n'a aucun droit sur
    // les fichiers rangés.
    copy_new_file(source, &dir.join(&spec.input))
        .await
        .context("copie du fichier à traiter")?;
    Ok(())
}

/// Dernière étape de la préparation d'une tâche, tous ses `files` déjà dans son
/// dossier : les droits du service, une seule fois, puis `job.json`. Avant, le
/// service ne peut rien y écrire ; après, un fichier créé n'aurait plus le
/// groupe du service (voir [`share_with_worker`]).
async fn publish_job(dir: &FsPath, files: &[&FsPath], spec: &JobSpec) -> anyhow::Result<()> {
    let tmp = dir.join(ANNONCE);
    tokio::fs::write(&tmp, serde_json::to_vec_pretty(spec)?).await?;
    let files = [files, &[tmp.as_path()]].concat();
    share_with_worker(dir, &files).context("droits du dossier de travail")?;
    // En dernier : le service ne prend la tâche qu'une fois `job.json` là.
    tokio::fs::rename(&tmp, dir.join("job.json")).await?;
    Ok(())
}

// ---------------------------------------------------------------------
// PDF à la demande (téléchargement d'une note)
// ---------------------------------------------------------------------

/// Numéro du premier dossier des PDF faits à la demande. Ces tâches n'ont pas
/// de ligne dans `jobs` (rien à montrer ni à ranger : dashu attend le
/// résultat et l'envoie) ; leur numéro, tiré au hasard au-dessus de ce seuil,
/// ne croise jamais ceux de la table. Le service de conversion les prend
/// avant les autres ([`worker`]), et le ménage des dossiers orphelins efface
/// ceux qu'une coupure aurait laissés.
pub const EXPORT_BASE: i64 = 1 << 50;
/// Le service doit avoir pris la tâche dans ce délai : il passe cinq fois par
/// seconde, mais peut finir deux autres conversions avant.
const EXPORT_START: std::time::Duration = std::time::Duration::from_secs(30);
/// Durée maximale d'attente du PDF, au total.
const EXPORT_TOTAL: std::time::Duration = std::time::Duration::from_secs(120);

/// Fin de l'attente d'un résultat, quand ce n'est pas le fichier attendu.
#[derive(Debug, PartialEq, Eq)]
pub enum NoResult {
    /// Le service a échoué ; son message, lisible.
    Failed(String),
    /// Le service n'a pas pris la tâche à temps (arrêté, ou occupé).
    NotStarted,
    /// Prise, mais pas finie à temps.
    TooLong,
}

/// Nom du document de référence Word dans le dossier d'une tâche : toujours
/// celui-ci. Le service le passe à pandoc (`--reference-doc`) quand il le
/// trouve à côté d'un document à mettre en Word (SPEC, « 1Life — Audit en
/// Word ») ; seul dashu écrit dans ce dossier.
pub const REFERENCE_DOCX: &str = "reference.docx";

/// Fabrique le PDF d'un document Markdown avec le service de conversion
/// (pandoc et Typst, comme « Convertir › En PDF ») et renvoie son contenu.
/// Le dossier de la tâche est effacé dans tous les cas, même si la personne
/// a quitté la page entre-temps : l'attente tourne dans sa propre tâche.
pub async fn export_pdf(state: &AppState, markdown: String) -> AppResult<Vec<u8>> {
    export_document(state, markdown, Conversion::Pdf, None).await
}

/// Fabrique un document (PDF ou Word) à partir de Markdown, comme
/// [`export_pdf`]. `reference` : le document de référence Word, copié dans
/// le dossier de la tâche (le service ne voit que ce dossier).
pub async fn export_document(
    state: &AppState,
    markdown: String,
    to: Conversion,
    reference: Option<Vec<u8>>,
) -> AppResult<Vec<u8>> {
    export_avec_photos(state, markdown, to, reference, Vec::new(), EXPORT_TOTAL)
        .await?
        .map_err(|raison| document_refuse(to, raison))
}

/// Ce que la personne lit quand son document n'a pas pu être fait.
pub fn document_refuse(to: Conversion, raison: NoResult) -> AppError {
    let what = if to == Conversion::Pdf {
        "Le PDF"
    } else {
        "Le fichier Word"
    };
    AppError::Unavailable(match raison {
        NoResult::Failed(message) => format!("{what} n'a pas pu être préparé. {message}"),
        NoResult::NotStarted => "Le service de conversion ne répond pas : il est occupé ou \
                                 arrêté. Réessaie dans un moment ; le Markdown, lui, se \
                                 télécharge toujours."
            .into(),
        NoResult::TooLong => {
            format!("{what} prend trop de temps à préparer. Réessaie dans un moment.")
        }
    })
}

/// Début du nom d'une photo dans le dossier d'une tâche : le service la réduit
/// (`worker::poser_photos`) et le filtre `images.lua` la place dans le document.
pub const PHOTO: &str = "photo-";

/// Comme [`export_document`], avec des `photos` : le nom écrit dans le
/// Markdown (il commence par [`PHOTO`]) et le fichier à copier sous ce nom.
/// dashu ne les lit jamais en mémoire. `total` : l'attente la plus longue. La
/// raison d'un échec revient telle quelle, pour refaire le document sans elles.
pub async fn export_avec_photos(
    state: &AppState,
    markdown: String,
    to: Conversion,
    reference: Option<Vec<u8>>,
    photos: Vec<(String, PathBuf)>,
    total: std::time::Duration,
) -> AppResult<Result<Vec<u8>, NoResult>> {
    let work_dir = state.config.work_dir.clone().ok_or(AppError::NotFound)?;
    let dir = new_export_dir(&work_dir).await?;
    let spec = JobSpec {
        task: Task::Convert,
        media: Media::Document,
        input: "input.md".into(),
        output: format!("output.{}", to.key()),
        preview: None,
        to: Some(to),
        pages: None,
    };
    // Préparation comprise : si la personne quitte la page, la requête s'arrête,
    // pas cette tâche, et le dossier est effacé.
    let fini = tokio::spawn(async move {
        let fini = match prepare_export(&dir, &spec, markdown, reference, photos).await {
            Ok(()) => Ok(wait_for_output(&dir, &spec.output, EXPORT_START, total).await),
            Err(error) => Err(error),
        };
        let _ = tokio::fs::remove_dir_all(&dir).await;
        fini
    })
    .await
    .context("attente du document")?;
    Ok(fini?)
}

/// Dépose un document et ses photos dans le dossier neuf de sa tâche, puis la
/// donne au service.
async fn prepare_export(
    dir: &FsPath,
    spec: &JobSpec,
    markdown: String,
    reference: Option<Vec<u8>>,
    photos: Vec<(String, PathBuf)>,
) -> anyhow::Result<()> {
    if let Some(reference) = reference.filter(|_| spec.to == Some(Conversion::Docx)) {
        tokio::fs::write(dir.join(REFERENCE_DOCX), reference).await?;
    }
    let input = dir.join(&spec.input);
    tokio::fs::write(&input, markdown).await?;
    let mut files = vec![input];
    for (nom, source) in photos {
        let photo = dir.join(nom);
        copy_new_file(&source, &photo)
            .await
            .context("copie d'une photo")?;
        files.push(photo);
    }
    let files: Vec<&FsPath> = files.iter().map(PathBuf::as_path).collect();
    publish_job(dir, &files, spec).await
}

/// Crée le dossier d'une tâche faite à la demande, sous un numéro libre.
async fn new_export_dir(work_dir: &FsPath) -> anyhow::Result<PathBuf> {
    let jobs = work_dir.join("jobs");
    tokio::fs::create_dir_all(&jobs)
        .await
        .with_context(|| format!("dossier de travail {}", jobs.display()))?;
    loop {
        let dir = job_dir(work_dir, EXPORT_BASE + i64::from(rand::random::<u32>()));
        match tokio::fs::create_dir(&dir).await {
            Ok(()) => return Ok(dir),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => {
                return Err(error).context("dossier de travail d'une tâche");
            }
        }
    }
}

/// Attend la fin d'une tâche et lit son résultat `output`. `start` : délai
/// pour que le service la prenne ; `total` : délai pour qu'il la finisse.
pub async fn wait_for_output(
    dir: &FsPath,
    output: &str,
    start: std::time::Duration,
    total: std::time::Duration,
) -> Result<Vec<u8>, NoResult> {
    let begin = tokio::time::Instant::now();
    loop {
        if let Some(message) = read_small(&dir.join("error")).await {
            return Err(NoResult::Failed(message));
        }
        if tokio::fs::try_exists(dir.join("done"))
            .await
            .unwrap_or(false)
        {
            return tokio::fs::read(dir.join(output))
                .await
                .map_err(|_| NoResult::Failed("Le résultat est introuvable.".into()));
        }
        let waited = begin.elapsed();
        if waited >= total {
            return Err(NoResult::TooLong);
        }
        if waited >= start
            && !tokio::fs::try_exists(dir.join("started"))
                .await
                .unwrap_or(false)
        {
            return Err(NoResult::NotStarted);
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

/// Demande la vignette d'un fichier (à son arrivée). Sans outils, ou pour un
/// type sans vignette, le fichier est marqué « pas de vignette » (-1) et la
/// liste affiche une icône.
pub async fn enqueue_thumbnail(state: &AppState, file_id: i64, copie: Copie) -> anyhow::Result<()> {
    let (Some(files), Some(work_dir)) = (&state.config.files, &state.config.work_dir) else {
        return Ok(());
    };
    let Some(file) = files::pour_vignette(&state.db, file_id).await? else {
        return Ok(());
    };
    let Some(media) = Media::for_thumbnail(&file.mime) else {
        sqlx::query!("UPDATE files SET thumb = -1 WHERE id = ?", file_id)
            .execute(&state.db)
            .await?;
        return Ok(());
    };

    let now = time::now();
    let job_id = sqlx::query!(
        "INSERT INTO jobs (user_id, space_id, kind, source_name, source_size, file_id, created_at, updated_at)
         VALUES (?, ?, 'thumbnail', ?, ?, ?, ?, ?)",
        file.user_id,
        file.space_id,
        file.name,
        file.size,
        file_id,
        now,
        now
    )
    .execute(&state.db)
    .await?
    .last_insert_rowid();
    let spec = JobSpec {
        task: Task::Thumbnail,
        media,
        input: format!("input.{}", safe_ext(&file.name)),
        output: "thumb.jpg".into(),
        preview: media.wants_preview().then(|| "preview.jpg".into()),
        to: None,
        pages: None,
    };
    let source = file.contenu.chemin(files);
    confier(state, work_dir, job_id, &source, &spec, copie).await
}

/// Ce que l'arrêt du serveur a coupé ou que les outils éteints ont manqué.
pub async fn rattraper(state: &AppState) -> anyhow::Result<()> {
    if let Some(work_dir) = &state.config.work_dir {
        reprendre_copies(state, work_dir).await?;
    }
    backfill_thumbnails(state).await
}

/// Fichiers arrivés avant les vignettes, ou pendant que les outils étaient
/// éteints : on leur en demande une (au démarrage, 200 à la fois au plus).
async fn backfill_thumbnails(state: &AppState) -> anyhow::Result<()> {
    let ids = sqlx::query_scalar!(
        r#"SELECT f.id AS "id!" FROM files f
           WHERE f.thumb = 0
             AND NOT EXISTS (SELECT 1 FROM jobs j WHERE j.file_id = f.id AND j.kind = 'thumbnail')
           LIMIT 200"#
    )
    .fetch_all(&state.db)
    .await?;
    for id in ids {
        enqueue_thumbnail(state, id, Copie::DeSuite).await?;
    }
    Ok(())
}

/// Efface les dossiers de travail qu'aucune tâche en cours ne référence plus
/// (fichier supprimé pendant sa vignette, par exemple), au bout d'une heure.
async fn remove_orphan_dirs(state: &AppState, work_dir: &FsPath) -> anyhow::Result<()> {
    let live: std::collections::HashSet<i64> = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM jobs WHERE status IN ('queued', 'running')"#
    )
    .fetch_all(&state.db)
    .await?
    .into_iter()
    .collect();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    // Les conversions, puis les téléchargements de liens.
    for sub in ["jobs", telechargeur::DIR] {
        let Ok(mut entries) = tokio::fs::read_dir(work_dir.join(sub)).await else {
            continue;
        };
        while let Some(entry) = entries.next_entry().await? {
            let Some(id) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<i64>().ok())
            else {
                continue;
            };
            let aged = entry
                .metadata()
                .await
                .and_then(|m| m.modified())
                .is_ok_and(|modified| modified < old);
            if !live.contains(&id) && aged {
                let _ = tokio::fs::remove_dir_all(entry.path()).await;
            }
        }
    }
    Ok(())
}

/// Ouvre le dossier d'une tâche au service de conversion (groupe
/// `dashu-jobs` en production) : `770` pour le dossier, où il écrit, `640`
/// pour les fichiers déposés par dashu, qu'il lit.
///
/// Le groupe vient du dossier `jobs/`, en `2770` (bit setgid) : ce qui s'y
/// crée en hérite. Le dossier de la tâche hérite aussi du bit, mais le `chmod`
/// ci-dessous l'efface : c'est pourquoi les fichiers sont créés avant. Ne
/// jamais demander `2770` ici : dashu tourne avec `RestrictSUIDSGID=yes`
/// (`deploy/lxc/hardening.conf`), qui refuse (EPERM) tout `chmod` posant le
/// bit setgid. Le service de conversion, lui, a `dashu-jobs` pour groupe
/// principal : ce qu'il crée prend ce groupe sans le bit.
fn share_with_worker(dir: &FsPath, files: &[&FsPath]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for file in files {
            std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o640))?;
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o770))?;
    }
    #[cfg(not(unix))]
    let _ = (dir, files);
    Ok(())
}

/// Range un fichier produit par le service de conversion.
///
/// En production, le dossier de travail et celui des fichiers sont deux
/// points de montage distincts (systemd en crée un par `ReadWritePaths=`) :
/// `rename` y échoue (EXDEV), même sur le même disque. On copie alors, puis
/// on efface l'original.
async fn move_file(from: &FsPath, to: &FsPath) -> std::io::Result<()> {
    let Err(error) = tokio::fs::rename(from, to).await else {
        return Ok(());
    };
    if error.kind() == std::io::ErrorKind::NotFound {
        return Err(error);
    }
    if let Err(error) = copy_file(from, to).await {
        let _ = tokio::fs::remove_file(to).await;
        return Err(error);
    }
    let _ = tokio::fs::remove_file(from).await;
    Ok(())
}

/// Taille des morceaux d'une copie.
const COPY_CHUNK: usize = 1 << 20;
/// Écriture forcée sur le disque tous les tant d'octets copiés.
const COPY_SYNC_EVERY: u64 = 32 << 20;

/// Copie un fichier par morceaux de 1 Mo, en forçant l'écriture sur le disque
/// tous les 32 Mo.
///
/// dashu est limité à 512 Mo de mémoire (`MemoryMax`), et les pages écrites
/// mais pas encore parties sur le disque comptent dedans. Le 25 novembre 2026,
/// une vidéo de 160 Mo venue du téléchargeur de liens, copiée d'un coup vers
/// les fichiers puis vers le dossier de sa vignette, a fait tuer dashu par le
/// noyau (« oom-kill »). Écrites au fur et à mesure, ces pages deviennent
/// récupérables, et la mémoire de dashu ne dépend plus de la taille du fichier.
pub(crate) async fn copy_file(from: &FsPath, to: &FsPath) -> std::io::Result<u64> {
    copy_with(from, to, false).await
}

/// Comme [`copy_file`], vers un fichier créé neuf : ne suit jamais un lien
/// posé à sa place et n'écrase rien (erreur `AlreadyExists`).
async fn copy_new_file(from: &FsPath, to: &FsPath) -> std::io::Result<u64> {
    copy_with(from, to, true).await
}

async fn copy_with(from: &FsPath, to: &FsPath, new: bool) -> std::io::Result<u64> {
    let (from, to) = (from.to_path_buf(), to.to_path_buf());
    tokio::task::spawn_blocking(move || copy_file_blocking(&from, &to, new))
        .await
        .map_err(std::io::Error::other)?
}

fn copy_file_blocking(from: &FsPath, to: &FsPath, new: bool) -> std::io::Result<u64> {
    use std::io::{Read, Write};
    let mut source = std::fs::File::open(from)?;
    let mut dest = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .create_new(new)
        .open(to)?;
    let mut buffer = vec![0u8; COPY_CHUNK];
    let (mut total, mut unsynced) = (0u64, 0u64);
    loop {
        let read = match source.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        dest.write_all(&buffer[..read])?;
        let read = read as u64;
        total += read;
        unsynced += read;
        if unsynced >= COPY_SYNC_EVERY {
            dest.sync_data()?;
            unsynced = 0;
        }
    }
    dest.sync_data()?;
    Ok(total)
}

/// Extension du fichier d'entrée, réduite à des lettres et chiffres : elle
/// aide les outils à reconnaître le format, sans jamais former un chemin.
fn safe_ext(name: &str) -> String {
    let ext: String = name
        .rsplit_once('.')
        .map(|(_, ext)| ext)
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(8)
        .collect::<String>()
        .to_ascii_lowercase();
    if ext.is_empty() { "bin".into() } else { ext }
}

// ---------------------------------------------------------------------
// Relever les résultats
// ---------------------------------------------------------------------

/// Attente du relevé quand une tâche est en cours : le service de conversion
/// regarde son dossier cinq fois par seconde ([`worker::POLL`]).
const RELEVE_ACTIF: std::time::Duration = std::time::Duration::from_millis(250);
/// Attente du relevé quand rien n'est en cours (une tâche qui part le réveille).
const RELEVE_AU_REPOS: std::time::Duration = std::time::Duration::from_secs(2);

static REVEIL: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// Une tâche de conversion est prête dans son dossier : le relevé ne dort plus.
fn reveiller() {
    REVEIL.notify_one();
}

/// Relève les tâches en cours : toutes les 250 ms tant qu'il y en a, sinon
/// toutes les 2 secondes ([`reveiller`] y met fin). Un seul passage à la fois :
/// le suivant attend la fin d'un import.
pub fn spawn_collector(state: AppState) {
    if state.config.work_dir.is_none() {
        return;
    }
    tokio::spawn(async move {
        if let Err(error) = rattraper(&state).await {
            tracing::warn!(error = format!("{error:#}"), "rattrapage des vignettes");
        }
        // Ménage des dossiers orphelins : au démarrage, puis toutes les heures.
        let mut menage: Option<std::time::Instant> = None;
        loop {
            let attente = match collect(&state).await {
                Ok(0) => RELEVE_AU_REPOS,
                Ok(_) => RELEVE_ACTIF,
                Err(error) => {
                    tracing::warn!(error = format!("{error:#}"), "relevé des conversions");
                    RELEVE_AU_REPOS
                }
            };
            if menage.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(3600))
                && let Some(work_dir) = &state.config.work_dir
            {
                menage = Some(std::time::Instant::now());
                if let Err(error) = remove_orphan_dirs(&state, work_dir).await {
                    tracing::warn!(error = format!("{error:#}"), "ménage du dossier de travail");
                }
            }
            tokio::select! {
                () = tokio::time::sleep(attente) => {}
                () = REVEIL.notified() => {}
            }
        }
    });
}

/// Un passage du relevé : progression, résultats, échecs. Rend le nombre de
/// conversions encore en file ou en cours (les téléchargements, longs, ne
/// comptent pas : ils n'accélèrent pas le relevé).
pub async fn collect(state: &AppState) -> anyhow::Result<usize> {
    let (Some(files), Some(work_dir)) = (&state.config.files, &state.config.work_dir) else {
        return Ok(0);
    };
    let mut restantes = 0;
    let jobs = sqlx::query!(
        r#"SELECT id AS "id!", user_id, space_id, kind, target, file_id, source_name, source_size, status, progress, created_at
           FROM jobs WHERE status IN ('queued', 'running')"#
    )
    .fetch_all(&state.db)
    .await?;

    for job in jobs {
        let download = job.kind == "download";
        let dir = if download {
            telechargeur::job_dir(work_dir, job.id)
        } else {
            job_dir(work_dir, job.id)
        };
        let pending = Pending {
            id: job.id,
            user_id: job.user_id,
            space_id: job.space_id,
            source_name: job.source_name,
            source_size: job.source_size,
            file_id: job.file_id,
        };
        let thumbnail = job.kind == "thumbnail";
        if let Some(message) = read_small(&dir.join("error")).await {
            fail(state, job.id, &message).await?;
            if thumbnail && let Some(file_id) = job.file_id {
                sqlx::query!("UPDATE files SET thumb = -1 WHERE id = ?", file_id)
                    .execute(&state.db)
                    .await?;
            }
            let _ = tokio::fs::remove_dir_all(&dir).await;
        } else if thumbnail && dir.join("done").exists() {
            if let Some(file_id) = job.file_id
                && let Err(error) = import_thumbnail(state, files, &dir, job.id, file_id).await
            {
                tracing::warn!(error = format!("{error:#}"), "import d'une vignette");
                fail(state, job.id, "La vignette n'a pas pu être rangée.").await?;
            }
            let _ = tokio::fs::remove_dir_all(&dir).await;
        } else if download && dir.join("done").exists() {
            if let Err(error) = telechargeur::import(
                state,
                files,
                work_dir,
                &dir,
                &pending,
                job.target.as_deref(),
            )
            .await
            {
                tracing::warn!(error = format!("{error:#}"), "import d'un téléchargement");
                fail(
                    state,
                    job.id,
                    "Le fichier téléchargé n'a pas pu être rangé.",
                )
                .await?;
            }
            let _ = tokio::fs::remove_dir_all(&dir).await;
        } else if dir.join("done").exists() {
            if let Err(error) = import(state, files, &dir, &pending).await {
                tracing::warn!(error = format!("{error:#}"), "import d'une conversion");
                fail(state, job.id, "Le résultat n'a pas pu être rangé.").await?;
            }
            let _ = tokio::fs::remove_dir_all(&dir).await;
        } else if !dir.exists() {
            // Une tâche qui vient d'être inscrite n'a pas encore son dossier.
            if time::now() - job.created_at <= DOSSIER_ATTENDU_SECONDES {
                restantes += usize::from(!download);
                continue;
            }
            fail(state, job.id, "Dossier de travail introuvable.").await?;
        } else if time::now() - job.created_at > STALE_JOB_SECONDS {
            let silent = if download {
                "Le service de téléchargement n'a pas répondu."
            } else {
                "Le service de conversion n'a pas répondu."
            };
            fail(state, job.id, silent).await?;
            let _ = tokio::fs::remove_dir_all(&dir).await;
        } else if dir.join("started").exists() {
            // Toujours en cours : rien à notifier.
            let progress = read_small(&dir.join("progress"))
                .await
                .and_then(|p| p.parse::<i64>().ok())
                .unwrap_or(0)
                .clamp(0, 99);
            if job.status != "running" || progress != job.progress {
                let now = time::now();
                sqlx::query!(
                    "UPDATE jobs SET status = 'running', progress = ?, updated_at = ? WHERE id = ?",
                    progress,
                    now,
                    job.id
                )
                .execute(&state.db)
                .await?;
            }
            restantes += usize::from(!download);
            continue;
        } else {
            // En attente de son tour : rien de neuf.
            restantes += usize::from(!download);
            continue;
        }
        // La tâche vient de finir ou d'échouer : sa notification, si elle en
        // mérite une (`push::job_finished`).
        if !thumbnail {
            crate::push::job_finished_later(state, job.id);
        }
    }
    Ok(restantes)
}

struct Pending {
    id: i64,
    user_id: i64,
    space_id: i64,
    source_name: String,
    source_size: i64,
    /// Fichier de départ (compression, conversion), s'il existe encore.
    file_id: Option<i64>,
}

/// Range le résultat d'une tâche réussie parmi les fichiers de l'espace.
async fn import(
    state: &AppState,
    files: &FilesConfig,
    dir: &FsPath,
    job: &Pending,
) -> anyhow::Result<()> {
    let spec: JobSpec = serde_json::from_slice(&tokio::fs::read(dir.join("job.json")).await?)?;
    let output = dir.join(&spec.output);
    let size = tokio::fs::metadata(&output).await?.len() as i64;
    if spec.task == Task::Compress && size >= job.source_size {
        fail(
            state,
            job.id,
            "Pas de gain : ce fichier est déjà bien compressé.",
        )
        .await?;
        return Ok(());
    }

    let sha256 = files::hash_file(output.clone()).await?;
    let contenu = files::Contenu::nouveau();
    let key = contenu.cle();
    let dest = contenu.chemin(files);
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    move_file(&output, &dest)
        .await
        .context("rangement de la copie compressée")?;

    let name = result_name(&job.source_name, &spec);
    let mime = files::mime_for(&name);
    let now = time::now();
    // Quota : un résultat compte comme un envoi, rangé ou dans Temporaire
    // (`quota::reserved`), vérifié dans la transaction qui l'enregistre.
    let saved: anyhow::Result<Result<i64, String>> = async {
        let mut tx = files::quota::begin(&state.db).await?;
        // Le résultat d'un fichier de l'onglet Outils reste dans l'onglet Outils,
        // avec la même échéance ; celui d'un fichier rangé va dans son dossier
        // (s'il est toujours dans l'espace de la conversion).
        let source = match job.file_id {
            Some(source) => {
                sqlx::query!(
                    r#"SELECT expires_at, space_id, folder_id, from_link AS "from_link!: bool"
                   FROM files WHERE id = ?"#,
                    source
                )
                .fetch_optional(&mut *tx)
                .await?
            }
            None => None,
        };
        let expires_at = source.as_ref().and_then(|s| s.expires_at);
        // La conversion d'un fichier venu du téléchargeur de liens en hérite la
        // marque : elle ne se partage pas non plus.
        let from_link = source.as_ref().is_some_and(|s| s.from_link);
        // L'espace a pu changer, ou être quitté, depuis le relevé de la tâche.
        let space_id: i64 = sqlx::query_scalar("SELECT space_id FROM jobs WHERE id = ?")
            .bind(job.id)
            .fetch_one(&mut *tx)
            .await?;
        if expires_at.is_none() {
            match crate::folders::target(&mut *tx, job.user_id, space_id, None).await {
                Ok(_) => {}
                Err(AppError::NotFound) => {
                    return Ok(Err("Tu n'as plus accès à l'espace de ce fichier.".into()));
                }
                Err(error) => anyhow::bail!("espace d'une conversion : {error:?}"),
            }
            match files::quota::arrivee(&mut tx, job.user_id, space_id, files.default_quota_bytes)
                .await
            {
                Ok(()) => {}
                Err(AppError::TooLarge(message)) => return Ok(Err(message)),
                Err(error) => anyhow::bail!("place d'une conversion : {error:?}"),
            }
        }
        let folder_id = source
            .as_ref()
            .filter(|s| s.space_id == space_id)
            .and_then(|s| s.folder_id);
        let usage =
            files::quota::reserved(&mut *tx, job.user_id, files.default_quota_bytes).await?;
        if !usage.fits(size) {
            return Ok(Err(usage.full_message()));
        }
        let file_id = sqlx::query!(
            "INSERT INTO files (user_id, space_id, folder_id, name, mime, size, sha256, storage_key, expires_at, from_link, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            job.user_id,
            space_id,
            folder_id,
            name,
            mime,
            size,
            sha256,
            key,
            expires_at,
            from_link,
            now,
            now
        )
        .execute(&mut *tx)
        .await?
        .last_insert_rowid();
        sqlx::query!(
            "UPDATE jobs SET status = 'done', progress = 100, result_file_id = ?, updated_at = ? WHERE id = ?",
            file_id,
            now,
            job.id
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Ok(file_id))
    }
    .await;
    match saved {
        Ok(Err(message)) => {
            let _ = tokio::fs::remove_file(&dest).await;
            fail(state, job.id, &message).await
        }
        Ok(Ok(file_id)) => {
            if let Err(error) = enqueue_thumbnail(state, file_id, Copie::DeSuite).await {
                tracing::warn!(
                    error = format!("{error:#}"),
                    "vignette d'une copie compressée"
                );
            }
            Ok(())
        }
        Err(error) => {
            let _ = tokio::fs::remove_file(&dest).await;
            Err(error)
        }
    }
}

/// Range la vignette (et le grand aperçu) d'un fichier, à côté de lui.
async fn import_thumbnail(
    state: &AppState,
    files: &FilesConfig,
    dir: &FsPath,
    job_id: i64,
    file_id: i64,
) -> anyhow::Result<()> {
    let Some(file) = files::pour_vignette(&state.db, file_id).await? else {
        return Ok(());
    };
    move_file(&dir.join("thumb.jpg"), &file.contenu.vignette(files))
        .await
        .context("rangement de la vignette")?;
    let preview = move_file(&dir.join("preview.jpg"), &file.contenu.apercu(files))
        .await
        .is_ok();
    let preview = i64::from(preview);
    let now = time::now();
    sqlx::query!(
        "UPDATE files SET thumb = 1, preview = ? WHERE id = ?",
        preview,
        file_id
    )
    .execute(&state.db)
    .await?;
    sqlx::query!(
        "UPDATE jobs SET status = 'done', progress = 100, updated_at = ? WHERE id = ?",
        now,
        job_id
    )
    .execute(&state.db)
    .await?;
    Ok(())
}

async fn fail(state: &AppState, id: i64, message: &str) -> anyhow::Result<()> {
    let now = time::now();
    sqlx::query!(
        "UPDATE jobs SET status = 'failed', error = ?, updated_at = ? WHERE id = ?",
        message,
        now,
        id
    )
    .execute(&state.db)
    .await?;
    Ok(())
}

/// Contenu d'un petit fichier texte (500 caractères au plus), ou `None`.
async fn read_small(path: &FsPath) -> Option<String> {
    let text = tokio::fs::read_to_string(path).await.ok()?;
    Some(text.trim().chars().take(500).collect())
}

// ---------------------------------------------------------------------
// Suivi dans la page Fichiers
// ---------------------------------------------------------------------

#[derive(Hash)]
pub struct JobItem {
    pub name: String,
    /// « Compression », « En JPEG »…
    pub what: &'static str,
    /// `queued`, `running`, `done` ou `failed`.
    pub state: String,
    /// Texte affiché à droite : « 47 % », « 120 Mo → 18 Mo »…
    pub status: String,
    /// Barre de progression : `Some(n)` pour une valeur, `None` sans barre.
    pub progress: Option<i64>,
    /// Barre sans valeur (en attente, ou photo et PDF en cours).
    pub busy: bool,
    /// Résultat rangé : lien vers son aperçu.
    pub result_id: Option<i64>,
    pub job_id: i64,
    /// Terminée, résultat et original encore là : « Remplacer l'original ».
    pub can_replace: bool,
}

/// Tâches affichées au-dessus de la liste : celles en cours, et celles
/// terminées depuis moins de 10 minutes.
#[derive(Default)]
pub struct JobsPanel {
    pub items: Vec<JobItem>,
    /// Nombre de tâches en cours : tant qu'il y en a, la page se rafraîchit.
    pub active: usize,
    /// Tous les espaces (onglet Outils) plutôt que l'espace actif.
    pub all: bool,
}

impl JobsPanel {
    /// Empreinte de ce que le suivi affiche. La page la renvoie à chaque
    /// demande : si elle n'a pas changé, le serveur répond 204 et la page
    /// garde son bloc (ni annonce répétée, ni focus perdu).
    pub fn empreinte(&self) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::hash::DefaultHasher::new();
        self.items.hash(&mut hasher);
        hasher.finish()
    }
}

/// Libellé d'une tâche d'après sa sorte et sa cible.
pub(crate) fn job_label(kind: &str, target: Option<&str>) -> &'static str {
    match (kind, target) {
        ("download", Some(target)) => telechargeur::Format::from_key(target)
            .map_or("Téléchargement", telechargeur::Format::label),
        ("convert", Some(target)) => {
            Conversion::from_key(target).map_or("Conversion", Conversion::label)
        }
        _ => "Compression",
    }
}

/// Tâches de l'espace `space`, ou de tous les espaces si `None`.
pub async fn panel(state: &AppState, user_id: i64, space: Option<i64>) -> AppResult<JobsPanel> {
    if state.config.work_dir.is_none() {
        return Ok(JobsPanel::default());
    }
    let since = time::now() - RECENT_JOB_SECONDS;
    let rows = sqlx::query!(
        r#"SELECT j.id AS "id!", j.kind, j.target, j.source_name, j.source_size, j.status, j.progress, j.error,
                  j.result_file_id, j.file_id, f.size AS "result_size?: i64"
           FROM jobs j
           LEFT JOIN files f ON f.id = j.result_file_id
           WHERE j.user_id = ?1 AND (?2 IS NULL AND j.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR j.space_id = ?2)
             AND j.kind IN ('compress', 'convert', 'download')
             AND (j.status IN ('queued', 'running') OR j.updated_at > ?3)
           ORDER BY j.id DESC
           LIMIT 20"#,
        user_id,
        space,
        since
    )
    .fetch_all(&state.db)
    .await?;

    let sources: Vec<i64> = rows.iter().filter_map(|row| row.file_id).collect();
    let verrous = verrou::fichiers(&state.db, user_id, &sources).await?;

    let mut panel = JobsPanel {
        all: space.is_none(),
        ..JobsPanel::default()
    };
    for row in rows {
        let (status, progress, busy) = match row.status.as_str() {
            "queued" => ("En attente".to_string(), None, true),
            "running" if row.progress > 0 => {
                (format!("{} %", row.progress), Some(row.progress), false)
            }
            "running" => ("En cours".to_string(), None, true),
            // Sans fichier de sortie (supprimé depuis), la taille est inconnue : pas de « 0 o ».
            "done" if row.kind != "compress" => (
                row.result_size.map_or("Prêt".into(), |size| {
                    format!("Prêt · {}", human_size(size))
                }),
                None,
                false,
            ),
            "done" => (
                row.result_size.map_or("Terminé".into(), |size| {
                    format!("{} → {}", human_size(row.source_size), human_size(size))
                }),
                None,
                false,
            ),
            _ => (
                row.error
                    .unwrap_or_else(|| "Échec de la conversion.".into()),
                None,
                false,
            ),
        };
        if matches!(row.status.as_str(), "queued" | "running") {
            panel.active += 1;
        }
        // `file_id` s'efface avec l'original (ON DELETE CASCADE sur la tâche).
        // L'original d'un autre membre reste.
        let can_replace = row.status == "done"
            && row.result_file_id.is_some()
            && row
                .file_id
                .is_some_and(|id| verrous.get(&id).is_none_or(|v| v.supprimable()));
        panel.items.push(JobItem {
            name: row.source_name,
            what: job_label(&row.kind, row.target.as_deref()),
            state: row.status,
            status,
            progress,
            busy,
            can_replace,
            result_id: row.result_file_id,
            job_id: row.id,
        });
    }
    Ok(panel)
}

#[derive(Template)]
#[template(path = "files/_jobs.html")]
struct JobsFragment {
    jobs: JobsPanel,
}

#[derive(Deserialize)]
pub struct JobsQuery {
    /// Tâches en cours au passage précédent.
    #[serde(default)]
    active: usize,
    /// `1` : tous les espaces (onglet Outils).
    #[serde(default)]
    all: u8,
    /// Empreinte du suivi que la page affiche (`JobsPanel::empreinte`).
    v: Option<u64>,
}

/// `GET /files/jobs?active=…` : le suivi, redemandé chaque seconde par la
/// page tant qu'une tâche tourne (204 quand rien n'a changé). Quand une tâche
/// s'est terminée depuis, l'en-tête `HX-Trigger` fait recharger la liste des
/// fichiers.
pub async fn jobs_fragment(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(query): Query<JobsQuery>,
) -> AppResult<Response> {
    let space = (query.all == 0).then_some(ctx.active.id);
    let jobs = panel(&state, ctx.user.id, space).await?;
    if query.v == Some(jobs.empreinte()) {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    let finished = jobs.active < query.active;
    let mut response = web::html(JobsFragment { jobs });
    if finished {
        response
            .headers_mut()
            .insert("hx-trigger", HeaderValue::from_static("files-changed"));
    }
    Ok(response.into_response())
}

#[derive(Deserialize)]
pub struct ReplaceForm {
    /// Page où revenir ; l'aperçu du résultat sans précision.
    next: Option<String>,
}

/// `POST /files/jobs/{id}/replace` : après une compression ou une
/// conversion, l'original est supprimé et la copie prend son nom (avec sa
/// propre extension : « IMG_1.HEIC » -> « IMG_1.jpg »).
pub async fn replace_original(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    axum::Form(form): axum::Form<ReplaceForm>,
) -> AppResult<Response> {
    let replaced = replace_with_result(&state, crate::trash::Who::site(ctx.user.id), id).await?;
    let name = &replaced.name;
    ctx.flash_ok(if replaced.original_in_trash {
        format!("Original remplacé : il reste « {name} », l'original est dans la corbeille")
    } else {
        format!("Original remplacé : il reste « {name} »")
    })
    .await?;
    // Retour à la page d'où vient le clic (la liste des fichiers, l'onglet
    // Outils…), que htmx nomme dans HX-Current-URL ; sinon l'aperçu de la copie.
    let back = form
        .next
        .as_deref()
        .map(|next| web::local_path(Some(next)).to_string())
        .or_else(|| current_path(&headers))
        .unwrap_or_else(|| format!("/files/{}", replaced.file));
    Ok(see_other(&back))
}

/// Ce qu'a donné « Remplacer l'original ».
pub(crate) struct Replaced {
    /// Le fichier qui reste (l'ancienne copie), et son nouveau nom.
    pub file: i64,
    pub name: String,
    /// L'original est parti dans la corbeille (sinon, il était dans
    /// Temporaire et il est effacé).
    pub original_in_trash: bool,
}

/// Remplace l'original d'une conversion terminée par son résultat : la copie
/// prend la place, le dossier et le nom de l'original (avec sa nouvelle
/// extension). Un original rangé part dans la corbeille. 404 si la tâche
/// n'est pas au compte, pas terminée, ou si l'original n'est plus
/// accessible. Aussi pour l'API.
pub(crate) async fn replace_with_result(
    state: &AppState,
    who: crate::trash::Who<'_>,
    id: i64,
) -> AppResult<Replaced> {
    let files = state.config.files.as_ref().ok_or(AppError::NotFound)?;
    // Verrou d'écriture pris d'entrée : ni l'original ni la copie ne peuvent
    // changer d'espace entre le contrôle et le remplacement.
    let mut tx = files::quota::begin(&state.db).await?;
    let (source_id, result_id): (i64, i64) = sqlx::query_as(
        "SELECT file_id, result_file_id FROM jobs
         WHERE id = ? AND user_id = ? AND status = 'done'
           AND file_id IS NOT NULL AND result_file_id IS NOT NULL",
    )
    .bind(id)
    .bind(who.user)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(AppError::NotFound)?;
    for fichier in [source_id, result_id] {
        verrou::verifier(&mut *tx, who.user, Element::Fichier(fichier)).await?;
    }
    verrou::retirer(&mut *tx, who.user, Sorte::Fichier, source_id, None).await?;
    // Les deux : le résultat a pu être rangé ailleurs depuis.
    let source = files::voir(&mut *tx, who.user, source_id)
        .await?
        .ok_or(AppError::NotFound)?;
    let result = files::voir(&mut *tx, who.user, result_id)
        .await?
        .ok_or(AppError::NotFound)?;
    // La copie rejoint l'original : elle quitte peut-être un autre groupe.
    verrou::retirer(
        &mut *tx,
        who.user,
        Sorte::Fichier,
        result_id,
        Some(source.space_id),
    )
    .await?;

    let ext = result
        .name
        .rsplit_once('.')
        .map(|(_, ext)| ext)
        .unwrap_or_default();
    let name = files::clean_name(&format!("{}.{ext}", stem(&source.name)));
    let mime = files::mime_for(&name);
    let now = time::now();
    // Un original rangé part dans la corbeille ; un original de Temporaire
    // (effacé de toute façon au bout de 24 heures) est effacé.
    let to_trash = source.expires_at.is_none();
    if to_trash {
        // La copie se range à côté de l'original : la place se vérifie comme pour
        // tout fichier rangé.
        let defaut = files.default_quota_bytes;
        files::quota::deplacement(&mut tx, who.user, &[result_id], source.space_id, defaut).await?;
        // La copie prend aussi son réglage « Lecture seule ».
        sqlx::query(
            "UPDATE files SET lecture_seule = (SELECT lecture_seule FROM files WHERE id = ?)
              WHERE id = ?",
        )
        .bind(source_id)
        .bind(result_id)
        .execute(&mut *tx)
        .await?;
        // La tâche disparaît, et le bouton « Remplacer l'original » avec elle.
        sqlx::query!("DELETE FROM jobs WHERE id = ?", id)
            .execute(&mut *tx)
            .await?;
    } else {
        // La tâche part avec l'original (ON DELETE CASCADE).
        sqlx::query!("DELETE FROM files WHERE id = ?", source_id)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query!(
        "UPDATE files SET name = ?, mime = ?, space_id = ?, folder_id = ?, expires_at = ?, updated_at = ?
         WHERE id = ?",
        name,
        mime,
        source.space_id,
        source.folder_id,
        source.expires_at,
        now,
        result_id
    )
    .execute(&mut *tx)
    .await?;
    files::conversions_suivent(&mut *tx, result_id, source.space_id).await?;
    if to_trash {
        crate::trash::file_in(&mut tx, who, source_id, source.space_id).await?;
    }
    tx.commit().await?;
    if !to_trash {
        files::remove_stored(files, source.contenu.cle()).await;
    }
    Ok(Replaced {
        file: result_id,
        name,
        original_in_trash: to_trash,
    })
}

/// Chemin de la page d'où vient une requête htmx (`HX-Current-URL`, une
/// adresse complète), s'il reste dans le site.
fn current_path(headers: &HeaderMap) -> Option<String> {
    let url = headers.get("hx-current-url")?.to_str().ok()?;
    let path = match url.split_once("://") {
        Some((_, rest)) => &rest[rest.find('/')?..],
        None => url,
    };
    let path = path.split('#').next().unwrap_or(path);
    // Même règle que web::local_path : pas d'autre domaine, pas de « \ ».
    (path.starts_with('/') && !path.starts_with("//") && !path.contains('\\'))
        .then(|| path.to_string())
}

/// Conversions en cours d'un utilisateur, tous espaces : leur nombre, et si
/// l'une d'elles part d'un fichier de l'onglet Outils (le lien y mène alors).
pub async fn active_jobs(
    db: &sqlx::SqlitePool,
    user_id: i64,
) -> AppResult<(i64, bool, Option<i64>)> {
    let row = sqlx::query!(
        r#"SELECT count(*) AS "n!: i64",
                  coalesce(max(f.expires_at IS NOT NULL OR j.kind = 'download'), 0) AS "tools!: bool",
                  max(j.space_id) AS "space: i64"
           FROM jobs j
           LEFT JOIN files f ON f.id = j.file_id
           WHERE j.user_id = ? AND j.kind IN ('compress', 'convert', 'download')
             AND j.status IN ('queued', 'running')"#,
        user_id
    )
    .fetch_one(db)
    .await?;
    Ok((row.n, row.tools, row.space))
}

/// Où mène l'indicateur des conversions : l'onglet Outils pour une
/// conversion qui en part, sinon l'onglet Fichiers de l'espace de la
/// conversion (son suivi y est), quel que soit l'espace ouvert.
pub fn jobs_link(tools: bool, space: Option<i64>, spaces: &[crate::spaces::Space]) -> String {
    if tools {
        return "/tools".into();
    }
    match space.and_then(|id| spaces.iter().find(|s| s.id == id)) {
        Some(space) => crate::spaces::url::prefixed(&space.slug, "/files"),
        None => "/files".into(),
    }
}

/// Fin d'une conversion, annoncée dans la barre latérale.
pub struct Finished {
    pub ok: bool,
    pub text: String,
    pub href: String,
}

#[derive(Template)]
#[template(path = "_jobs_indicator.html")]
struct Indicator {
    active: i64,
    /// Lien de l'indicateur pendant les conversions (voir `jobs_link`).
    href: String,
    done: Option<Finished>,
    /// Pour les lecteurs d'écran (`#jobs-dit`) : ce qui vient de finir ou d'échouer,
    /// puis le nombre de conversions encore en cours.
    dit: String,
}

/// `GET /jobs/indicator?active=…` : l'indicateur de la barre latérale,
/// redemandé chaque seconde tant qu'une conversion tourne (204 tant que leur
/// nombre ne change pas : le texte serait le même). Quand la dernière se
/// termine, il dit ce qui est prêt, avec un lien, et se tait.
pub async fn indicator(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(query): Query<JobsQuery>,
) -> AppResult<Response> {
    if state.config.work_dir.is_none() {
        return Err(AppError::NotFound);
    }
    let (active, tools, space) = active_jobs(&state.db, ctx.user.id).await?;
    if active > 0 && usize::try_from(active) == Ok(query.active) {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    let href = jobs_link(tools, space, &ctx.all_spaces());
    let restent = usize::try_from(active).unwrap_or(0);
    let mut finies = Vec::new();
    if restent < query.active {
        let combien = (query.active - restent).min(20) as i64;
        let dernieres = sqlx::query!(
            r#"SELECT j.status, j.kind, j.source_name, j.result_file_id, f.name AS "result_name?: String",
                      src.expires_at AS "source_expires?: i64"
               FROM jobs j
               LEFT JOIN files f ON f.id = j.result_file_id
               LEFT JOIN files src ON src.id = j.file_id
               WHERE j.user_id = ? AND j.kind IN ('compress', 'convert', 'download')
                 AND j.status IN ('done', 'failed')
               ORDER BY j.updated_at DESC, j.id DESC
               LIMIT ?"#,
            ctx.user.id,
            combien
        )
        .fetch_all(&state.db)
        .await?;
        for last in dernieres {
            // Un résultat rangé depuis là où le compte ne le voit pas ne s'annonce plus.
            if let Some(file) = last.result_file_id
                && files::voir(&state.db, ctx.user.id, file).await?.is_none()
            {
                continue;
            }
            finies.push(match (last.result_file_id, last.result_name) {
                (Some(id), Some(name)) if last.status == "done" => Finished {
                    ok: true,
                    text: format!("Prêt : {name}"),
                    href: format!("/files/{id}"),
                },
                _ => Finished {
                    ok: false,
                    text: format!("Échec : {}", last.source_name),
                    href: if last.source_expires.is_some() || last.kind == "download" {
                        "/tools".into()
                    } else {
                        "/files".into()
                    },
                },
            });
        }
    }
    let mut dit: Vec<String> = finies.iter().map(|f| f.text.clone()).collect();
    if active > 0 {
        let s = if active > 1 { "s" } else { "" };
        dit.push(format!("{active} conversion{s} en cours"));
    }
    Ok(web::html(Indicator {
        active,
        href,
        done: finies.into_iter().next(),
        dit: dit.join(". "),
    }))
}

// ---------------------------------------------------------------------
// Onglet Outils
// ---------------------------------------------------------------------

/// Un fichier déposé dans l'onglet Outils est gardé ce temps-là.
pub const TOOLS_KEEP_SECONDS: i64 = 24 * 3600;

pub struct ToolItem {
    pub id: i64,
    pub name: String,
    /// « Photo · 2,4 Mo · encore 23 h »
    pub meta: String,
    pub conversions: Vec<(&'static str, &'static str)>,
    /// PDF : champ « pages » pour l'extraction.
    pub pdf: bool,
    pub thumb: bool,
    pub icon: &'static str,
}

#[derive(Template)]
#[template(path = "tools/page.html")]
struct ToolsPage {
    shell: Shell,
    /// Faux si les fichiers ou le service de conversion ne sont pas activés.
    enabled: bool,
    max_size: String,
    max_bytes: u64,
    items: Vec<ToolItem>,
    jobs: JobsPanel,
    spaces: Vec<crate::spaces::Space>,
    /// Le téléchargeur de liens, pour le seul compte de `DOWNLOADER_EMAIL`.
    downloader: bool,
    /// Pourquoi il ne peut pas télécharger en ce moment, s'il ne le peut pas.
    downloader_note: Option<&'static str>,
}

/// Temps restant avant une échéance : « 23 h », « 40 min » (arrondi au-dessus).
pub fn time_left(expires_at: i64, now: i64) -> String {
    let left = (expires_at - now).max(0);
    if left > 48 * 3600 {
        format!("{} jours", (left + 43_200) / 86_400)
    } else if left >= 3600 {
        format!("{} h", (left + 3599) / 3600)
    } else {
        format!("{} min", ((left + 59) / 60).max(1))
    }
}

/// `GET /tools` : déposer un fichier pas encore rangé, le convertir, puis le
/// garder dans un espace ou le télécharger. Ce qui n'est pas gardé disparaît
/// au bout de 24 heures.
pub async fn page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    // Outil masqué dans cet espace : retour à l'accueil (SPEC, « Outils par espace »).
    if let Some(back) = crate::registry::guard(&ctx, "tools").await? {
        return Ok(back);
    }
    let files = state.config.files.as_ref();
    let enabled = files.is_some() && state.config.work_dir.is_some();
    let now = time::now();
    let items = if enabled {
        sqlx::query!(
            r#"SELECT id AS "id!", name, mime, size, thumb, expires_at AS "expires_at!: i64"
               FROM files
               WHERE user_id = ? AND expires_at IS NOT NULL
               ORDER BY created_at DESC, id DESC"#,
            ctx.user.id
        )
        .fetch_all(&state.db)
        .await?
        .into_iter()
        .map(|row| {
            let conversions = conversions_for(&row.mime);
            ToolItem {
                id: row.id,
                meta: format!(
                    "{} · {} · encore {}",
                    files::kind_label(&row.mime),
                    human_size(row.size),
                    time_left(row.expires_at, now)
                ),
                pdf: conversions.contains(&Conversion::Pages),
                conversions: conversions.iter().map(|c| (c.key(), c.label())).collect(),
                thumb: row.thumb == 1,
                icon: files::icon_for(&row.mime),
                name: row.name,
            }
        })
        .collect()
    } else {
        Vec::new()
    };
    let downloader = enabled && telechargeur::allowed(&state, &ctx.user.email);
    let downloader_note = match (&state.config.work_dir, downloader) {
        (Some(work_dir), true) => telechargeur::note(work_dir).await,
        _ => None,
    };
    let page = ToolsPage {
        shell: ctx.shell("tools").await?,
        downloader,
        downloader_note,
        enabled,
        max_size: files
            .map(|f| human_size(i64::try_from(f.max_upload_bytes).unwrap_or(i64::MAX)))
            .unwrap_or_default(),
        max_bytes: files.map(|f| f.max_upload_bytes).unwrap_or_default(),
        items,
        jobs: panel(&state, ctx.user.id, None).await?,
        spaces: ctx.spaces.clone(),
    };
    Ok(web::html(page))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn familles_de_fichiers() {
        assert_eq!(Media::for_mime("video/quicktime"), Some(Media::Video));
        assert_eq!(Media::for_mime("image/heic"), Some(Media::Heic));
        assert_eq!(Media::for_mime("image/png"), Some(Media::Image));
        assert_eq!(Media::for_mime("application/pdf"), Some(Media::Pdf));
        assert_eq!(Media::for_mime("image/gif"), None);
        assert_eq!(Media::for_mime("application/zip"), None);
    }

    #[test]
    fn noms_des_copies() {
        assert_eq!(
            compressed_name("IMG_1234.MOV", Media::Video),
            "IMG_1234 (compressé).mp4"
        );
        assert_eq!(
            compressed_name("photo.heic", Media::Heic),
            "photo (compressé).jpg"
        );
        assert_eq!(
            compressed_name("sans-extension", Media::Pdf),
            "sans-extension (compressé).pdf"
        );
        assert_eq!(
            compressed_name(".mov", Media::Video),
            ".mov (compressé).mp4"
        );
    }

    #[test]
    fn menu_convertir_selon_le_type() {
        use Conversion::*;
        assert_eq!(
            conversions_for("image/heic"),
            vec![Compress, Jpg, Png, Webp]
        );
        assert_eq!(conversions_for("image/png"), vec![Compress, Jpg, Webp]);
        assert_eq!(conversions_for("image/gif"), vec![Jpg, Png, Webp]);
        assert_eq!(conversions_for("video/quicktime"), vec![Compress, Mp4, Mp3]);
        assert_eq!(conversions_for("video/mp4"), vec![Compress, Mp3]);
        assert_eq!(conversions_for("audio/x-m4a"), vec![Mp3]);
        assert_eq!(conversions_for("audio/mpeg"), Vec::<Conversion>::new());
        assert_eq!(conversions_for("application/pdf"), vec![Compress, Pages]);
        assert_eq!(conversions_for("text/markdown"), vec![Pdf, Html, Docx]);
        assert_eq!(conversions_for("text/plain"), vec![Pdf, Html, Docx]);
        assert_eq!(Media::for_input("text/markdown"), Some(Media::Document));
        // Un document ne se compresse pas et n'a pas de vignette.
        assert_eq!(Media::for_mime("text/markdown"), None);
        assert_eq!(Media::for_thumbnail("text/plain"), None);
        assert!(conversions_for("application/zip").is_empty());
        for c in Conversion::ALL {
            assert_eq!(Conversion::from_key(c.key()), Some(c));
        }
        assert_eq!(Conversion::from_key("exe"), None);
    }

    #[test]
    fn page_d_origine() {
        let with = |url: &str| {
            let mut headers = HeaderMap::new();
            headers.insert("hx-current-url", HeaderValue::from_str(url).unwrap());
            current_path(&headers)
        };
        assert_eq!(
            with("https://app.dashu.dev/e/perso/files?seul=1"),
            Some("/e/perso/files?seul=1".into())
        );
        assert_eq!(with("http://localhost:3001/tools#x"), Some("/tools".into()));
        assert_eq!(with("https://evil.example"), None);
        assert_eq!(with("https://app.dashu.dev//evil.example/"), None);
        assert_eq!(current_path(&HeaderMap::new()), None);
    }

    #[test]
    fn plages_de_pages() {
        assert_eq!(parse_pages("2-4"), Some((2, 4)));
        assert_eq!(parse_pages(" 2 – 4 "), Some((2, 4)));
        assert_eq!(parse_pages("3"), Some((3, 3)));
        assert_eq!(parse_pages("4-2"), None);
        assert_eq!(parse_pages("0-2"), None);
        assert_eq!(parse_pages("1-99999"), None);
        assert_eq!(parse_pages("2-4 -sOutputFile=/etc/passwd"), None);
        assert_eq!(parse_pages(""), None);
    }

    #[test]
    fn noms_des_resultats() {
        let spec = |media, to, pages| JobSpec {
            task: Task::Convert,
            media,
            input: String::new(),
            output: String::new(),
            preview: None,
            to,
            pages,
        };
        let heic = spec(Media::Heic, Some(Conversion::Jpg), None);
        assert_eq!(result_name("IMG_1.HEIC", &heic), "IMG_1.jpg");
        let pages = spec(Media::Pdf, Some(Conversion::Pages), Some((2, 4)));
        assert_eq!(result_name("cours.pdf", &pages), "cours (pages 2-4).pdf");
        let page = spec(Media::Pdf, Some(Conversion::Pages), Some((3, 3)));
        assert_eq!(result_name("cours.pdf", &page), "cours (page 3).pdf");
        let mp3 = spec(Media::Video, Some(Conversion::Mp3), None);
        assert_eq!(result_name("clip.mov", &mp3), "clip.mp3");
        let mut compress = spec(Media::Video, None, None);
        compress.task = Task::Compress;
        assert_eq!(result_name("clip.mov", &compress), "clip (compressé).mp4");
    }

    #[test]
    fn extensions_sures() {
        assert_eq!(safe_ext("Vacances.MOV"), "mov");
        assert_eq!(safe_ext("a.b/../../x"), "x");
        assert_eq!(safe_ext("rien"), "bin");
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dashu-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Le dossier d'une tâche s'ouvre au groupe sans jamais demander le bit
    /// setgid : sur le serveur, `RestrictSUIDSGID=yes` refuserait le `chmod`
    /// et toute compression échouerait dès le clic (bug du 13 novembre 2026).
    #[cfg(unix)]
    #[tokio::test]
    async fn dossier_de_tache_sans_bit_setgid() {
        use std::os::unix::fs::PermissionsExt;
        let work = scratch("droits");
        // Le reste d'une ancienne tâche du même numéro ne doit pas survivre.
        let ancien = job_dir(&work, 3);
        std::fs::create_dir_all(&ancien).unwrap();
        for nom in ["done", "started", "input.mov", "output.mp4"] {
            std::fs::write(ancien.join(nom), b"ancien").unwrap();
        }
        // Comme sur le serveur : jobs/ en 2770.
        std::fs::set_permissions(work.join("jobs"), std::fs::Permissions::from_mode(0o2770))
            .unwrap();
        let source = work.join("source.mov");
        std::fs::write(&source, b"video").unwrap();
        std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o600)).unwrap();
        let spec = JobSpec {
            task: Task::Compress,
            media: Media::Video,
            input: "input.mov".into(),
            output: "output.mp4".into(),
            preview: None,
            to: None,
            pages: None,
        };

        prepare_job(&work, 3, &source, &spec).await.unwrap();
        let dir = job_dir(&work, 3);
        let mode = |path: &FsPath| std::fs::metadata(path).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode(&dir), 0o770);
        assert_eq!(mode(&dir.join("input.mov")), 0o640);
        assert_eq!(mode(&dir.join("job.json")), 0o640);
        assert_eq!(std::fs::read(dir.join("input.mov")).unwrap(), b"video");
        let mut noms: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entree| entree.unwrap().file_name())
            .collect();
        noms.sort();
        assert_eq!(noms, ["input.mov", "job.json"]);
        let _ = std::fs::remove_dir_all(&work);
    }

    #[tokio::test]
    async fn rangement_d_un_resultat() {
        let dir = scratch("rangement");
        let (from, to) = (dir.join("output.mp4"), dir.join("range"));
        std::fs::write(&from, b"resultat").unwrap();
        move_file(&from, &to).await.unwrap();
        assert!(!from.exists());
        assert_eq!(std::fs::read(&to).unwrap(), b"resultat");

        // Pas de grand aperçu produit : erreur, et rien d'écrasé à l'arrivée.
        let missing = move_file(&dir.join("preview.jpg"), &to).await.unwrap_err();
        assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
        assert_eq!(std::fs::read(&to).unwrap(), b"resultat");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Entre deux systèmes de fichiers (ici /dev/shm, en mémoire, et le
    /// dossier temporaire), `rename` échoue comme entre deux points de montage
    /// du serveur : le fichier est copié puis effacé.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn rangement_entre_deux_montages() {
        let shm = FsPath::new("/dev/shm");
        if !shm.is_dir() {
            return;
        }
        let from = shm.join(format!("dashu-output-{}", std::process::id()));
        std::fs::write(&from, b"resultat").unwrap();
        let dir = scratch("montages");
        let to = dir.join("range");
        move_file(&from, &to).await.unwrap();
        assert!(!from.exists());
        assert_eq!(std::fs::read(&to).unwrap(), b"resultat");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rejoue le bac à sable du service dashu sur le serveur
    /// (`deploy/lxc/hardening.conf`) : la CI lance ce test par `systemd-run`,
    /// avec `RestrictSUIDSGID=yes` et `/srv/dashu/tmp`, `/srv/dashu/fichiers`
    /// en `ReadWritePaths=` (voir `.github/workflows/ci.yml`). Ignoré ailleurs.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[ignore = "bac à sable systemd : lancé par la CI"]
    async fn bac_a_sable_du_serveur() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        const EPERM: i32 = 1;
        const EXDEV: i32 = 18;
        let work = FsPath::new("/srv/dashu/tmp");
        let stored = FsPath::new("/srv/dashu/fichiers");

        // Le bac à sable est bien là, sinon ce test ne prouverait rien : le
        // bit setgid est refusé, et les deux dossiers sont deux montages.
        let probe = work.join("jobs").join("sonde");
        std::fs::create_dir_all(&probe).unwrap();
        let refused =
            std::fs::set_permissions(&probe, std::fs::Permissions::from_mode(0o2770)).unwrap_err();
        assert_eq!(refused.raw_os_error(), Some(EPERM), "{refused}");
        std::fs::write(probe.join("f"), b"x").unwrap();
        let crossed = std::fs::rename(probe.join("f"), stored.join("f")).unwrap_err();
        assert_eq!(crossed.raw_os_error(), Some(EXDEV), "{crossed}");
        std::fs::remove_dir_all(&probe).unwrap();

        // Une compression comme au clic sur « Compresser », puis le rangement
        // de son résultat parmi les fichiers.
        let source = stored.join("source.mov");
        std::fs::write(&source, b"video").unwrap();
        let spec = JobSpec {
            task: Task::Compress,
            media: Media::Video,
            input: "input.mov".into(),
            output: "output.mp4".into(),
            preview: None,
            to: None,
            pages: None,
        };
        let dir = job_dir(work, 1);
        prepare_job(work, 1, &source, &spec).await.unwrap();
        assert!(dir.join("job.json").exists());
        assert_eq!(std::fs::read(dir.join("input.mov")).unwrap(), b"video");

        std::fs::write(dir.join("output.mp4"), b"plus leger").unwrap();
        let dest = stored.join("range");
        move_file(&dir.join("output.mp4"), &dest).await.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"plus leger");
        assert!(!dir.join("output.mp4").exists());

        // Une note et deux photos. Le service n'a que le groupe de `jobs/`
        // (ici un autre que celui du test) : tout doit l'avoir, `job.json`
        // compris, sinon il ne lit pas la tâche.
        let jobs = std::fs::metadata(work.join("jobs")).unwrap();
        let service = jobs.gid();
        let own = std::fs::metadata("/proc/self").unwrap().gid();
        assert_ne!(service, own, "jobs/ doit avoir un autre groupe");
        assert_eq!(jobs.mode() & 0o2000, 0o2000, "jobs/ sans bit setgid");
        let spec = JobSpec {
            task: Task::Convert,
            media: Media::Document,
            input: "input.md".into(),
            output: "output.pdf".into(),
            preview: None,
            to: Some(Conversion::Pdf),
            pages: None,
        };
        let photos = ["photo-a-01", "photo-a-02"].map(|nom| (nom.to_string(), source.clone()));
        let dir = new_export_dir(work).await.unwrap();
        prepare_export(&dir, &spec, "Texte".into(), None, photos.to_vec())
            .await
            .unwrap();
        let mut names = Vec::new();
        for file in std::fs::read_dir(&dir).unwrap() {
            let file = file.unwrap();
            let name = file.file_name().into_string().unwrap();
            let meta = file.metadata().unwrap();
            assert_eq!(meta.gid(), service, "groupe de {name}");
            assert_eq!(meta.mode() & 0o777, 0o640, "droits de {name}");
            names.push(name);
        }
        names.sort();
        assert_eq!(names, ["input.md", "job.json", "photo-a-01", "photo-a-02"]);
        let meta = std::fs::metadata(&dir).unwrap();
        assert_eq!((meta.gid(), meta.mode() & 0o777), (service, 0o770));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Une copie dans le dossier d'une tâche ne suit pas un lien et n'écrase rien.
    #[cfg(unix)]
    #[tokio::test]
    async fn copie_vers_un_fichier_neuf() {
        let dir = std::env::temp_dir().join(format!("dashu-neuf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to, cible) = (dir.join("source"), dir.join("copie"), dir.join("cible"));
        std::fs::write(&from, b"photo").unwrap();
        std::fs::write(&cible, b"intact").unwrap();
        std::os::unix::fs::symlink(&cible, &to).unwrap();
        // Lien vers un fichier, lien vers rien, puis fichier déjà là.
        for etape in 0..3 {
            let refus = copy_new_file(&from, &to).await.unwrap_err();
            assert_eq!(refus.kind(), std::io::ErrorKind::AlreadyExists, "{etape}");
            match etape {
                0 => {
                    assert_eq!(std::fs::read(&cible).unwrap(), b"intact");
                    std::fs::remove_file(&cible).unwrap();
                }
                1 => {
                    assert!(!cible.exists());
                    std::fs::remove_file(&to).unwrap();
                    assert_eq!(copy_new_file(&from, &to).await.unwrap(), 5);
                }
                _ => assert_eq!(std::fs::read(&to).unwrap(), b"photo"),
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// La copie par morceaux rend le fichier à l'identique, au-delà d'un
    /// morceau et d'une écriture forcée, et remplace une copie précédente.
    #[tokio::test]
    async fn copie_par_morceaux() {
        let dir = std::env::temp_dir().join(format!("dashu-copie-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("source"), dir.join("copie"));

        // Assez pour plusieurs morceaux et une écriture forcée en route.
        let size = usize::try_from(COPY_SYNC_EVERY).unwrap() + 3 * COPY_CHUNK + 12_345;
        let content: Vec<u8> = (0..size).map(|i| (i * 31 % 251) as u8).collect();
        std::fs::write(&from, &content).unwrap();
        std::fs::write(&to, b"ancienne copie, plus longue que rien").unwrap();
        assert_eq!(copy_file(&from, &to).await.unwrap(), size as u64);
        assert!(std::fs::read(&to).unwrap() == content);

        std::fs::write(&from, b"").unwrap();
        assert_eq!(copy_file(&from, &to).await.unwrap(), 0);
        assert!(std::fs::read(&to).unwrap().is_empty());
        assert!(copy_file(&dir.join("absent"), &to).await.is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// PDF à la demande : les quatre fins possibles de l'attente.
    #[tokio::test]
    async fn attente_d_un_pdf() {
        use std::time::Duration;
        let ms = Duration::from_millis;

        // Personne ne prend la tâche : on n'attend pas le délai total.
        let dir = scratch("attente-arrete");
        let begin = std::time::Instant::now();
        let waited = wait_for_output(&dir, "output.pdf", ms(300), Duration::from_secs(60)).await;
        assert_eq!(waited, Err(NoResult::NotStarted));
        assert!(begin.elapsed() < Duration::from_secs(5));

        // Prise, mais jamais finie.
        let dir = scratch("attente-long");
        std::fs::write(dir.join("started"), "").unwrap();
        let waited = wait_for_output(&dir, "output.pdf", ms(100), ms(500)).await;
        assert_eq!(waited, Err(NoResult::TooLong));

        // Échec : le message du service.
        let dir = scratch("attente-echec");
        std::fs::write(dir.join("started"), "").unwrap();
        std::fs::write(dir.join("error"), "La conversion a échoué.\n").unwrap();
        let waited = wait_for_output(&dir, "output.pdf", ms(100), ms(500)).await;
        assert_eq!(
            waited,
            Err(NoResult::Failed("La conversion a échoué.".into()))
        );

        // Fini : le contenu du résultat.
        let dir = scratch("attente-fini");
        std::fs::write(dir.join("output.pdf"), b"%PDF-1.7").unwrap();
        std::fs::write(dir.join("done"), "").unwrap();
        let waited = wait_for_output(&dir, "output.pdf", ms(100), ms(500)).await;
        assert_eq!(waited, Ok(b"%PDF-1.7".to_vec()));

        for name in [
            "attente-arrete",
            "attente-long",
            "attente-echec",
            "attente-fini",
        ] {
            let _ = std::fs::remove_dir_all(scratch(name));
        }
    }
}
