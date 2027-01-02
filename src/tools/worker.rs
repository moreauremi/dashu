//! Service de conversion : `dashu worker`.
//!
//! Lancé par systemd (`deploy/lxc/dashu-worker.service`) sous son propre
//! utilisateur, sans réseau, sans accès à la base ni aux fichiers rangés : il
//! ne voit que `WORK_DIR`. Il n'a donc pas besoin de la configuration de
//! dashu (ni de ses secrets). Cinq fois par seconde ([`POLL`] : lister un
//! dossier presque vide ne coûte presque rien), il cherche les dossiers
//! `jobs/<id>/` prêts (un `job.json`, pas encore de `started`), en prend deux
//! au plus à la fois, et pour chacun :
//!   * écrit `started`, puis `progress` (0 à 100) au fil de l'eau ;
//!   * produit le fichier `output` décrit par `job.json` ;
//!   * finit par `done`, ou par `error` : un message lisible, le détail
//!     technique partant dans les logs.
//!
//! Les fichiers traités viennent d'utilisateurs : on les confie à des outils
//! éprouvés (ffmpeg, Ghostscript en mode `-dSAFER`, libheif) ou à la crate
//! `image`, écrite en Rust, avec des limites de taille, de mémoire et de temps.

use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader, BufWriter, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use image::codecs::jpeg::{JpegEncoder, PixelDensity};
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, Rgb, RgbImage};

use super::{Conversion, JobSpec, Media, Task};

/// Conversions simultanées au plus : le serveur est un vieux portable.
const PARALLEL: usize = 2;
/// Pause entre deux coups d'œil au dossier des tâches : une vignette ou une
/// compression ne doit pas attendre qu'on la remarque.
const POLL: Duration = Duration::from_millis(200);
/// Côté le plus long d'une vidéo compressée : 1920 px, soit du 1080p.
const VIDEO_MAX_SIDE: u32 = 1920;
/// Côté le plus long d'une photo compressée.
const IMAGE_MAX_SIDE: u32 = 2560;
const JPEG_QUALITY: u8 = 82;
/// Photos d'une note dans son PDF ou son Word : nettes sur la largeur d'une
/// page A4. Typst garde toutes les images décodées à la fois : à cette taille,
/// les 20 permises tiennent en 240 Mo.
const PHOTO_MAX_SIDE: u32 = 2000;
/// Une photo plus grande une fois décodée garde son texte (48 Mpx : 146 Mo).
const PHOTO_MAX_DECODEE: u64 = 200 * 1024 * 1024;
/// Vignette de la liste : 256 px au plus (affichée en 40 px, nette sur un
/// écran de téléphone).
const THUMB_SIDE: u32 = 256;
/// Grand aperçu (photo HEIC, page de PDF, image d'une vidéo).
const PREVIEW_SIDE: u32 = 1600;

/// Signature d'une conversion : produit `spec.output` dans `dir`, en
/// signalant sa progression. L'erreur est un message pour l'utilisateur.
pub type Convert<'a> = &'a (dyn Fn(&JobSpec, &Path, &dyn Fn(u8)) -> Result<(), String> + Sync);

/// Boucle du service. Ne rend jamais la main, sauf erreur au démarrage.
pub fn run(work_dir: &Path) -> anyhow::Result<()> {
    let jobs = work_dir.join("jobs");
    fs::create_dir_all(&jobs)?;
    recover(&jobs);
    let tools = Arc::new(Tools::detect());
    tracing::info!(
        dir = %jobs.display(),
        tonemap_hdr = tools.zscale,
        "service de conversion démarré"
    );

    let running = Arc::new(AtomicUsize::new(0));
    // Une vidéo 4K compressée occupe plus d'un gigaoctet : jamais deux à la
    // fois, sinon la limite de mémoire du service serait dépassée.
    let video = Arc::new(AtomicBool::new(false));
    loop {
        for dir in ready_jobs(&jobs) {
            if running.load(Ordering::SeqCst) >= PARALLEL {
                break;
            }
            let heavy = is_video_compression(&dir);
            if heavy && video.load(Ordering::SeqCst) {
                continue;
            }
            if !claim(&dir) {
                continue;
            }
            running.fetch_add(1, Ordering::SeqCst);
            if heavy {
                video.store(true, Ordering::SeqCst);
            }
            let (running, video, tools) = (running.clone(), video.clone(), tools.clone());
            thread::spawn(move || {
                process_job(&dir, &|spec, dir, progress| {
                    tools.convert(spec, dir, progress)
                });
                if heavy {
                    video.store(false, Ordering::SeqCst);
                }
                running.fetch_sub(1, Ordering::SeqCst);
            });
        }
        thread::sleep(POLL);
    }
}

fn is_video_compression(dir: &Path) -> bool {
    fs::read(dir.join("job.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice::<JobSpec>(&raw).ok())
        .is_some_and(|spec| spec.task == Task::Compress && spec.media == Media::Video)
}

/// Après un arrêt brutal (coupure, mise à jour, mémoire dépassée), les
/// tâches commencées et jamais finies sont remises en attente : elles
/// repartiront de zéro. Interrompue deux fois, une tâche est abandonnée :
/// sinon un fichier qui fait tomber le service le ferait tomber en boucle.
pub fn recover(jobs: &Path) {
    recover_with(
        jobs,
        "Conversion interrompue deux fois : fichier trop lourd pour le serveur ?",
    );
}

/// [`recover`], avec le message d'une tâche abandonnée (le téléchargeur de
/// liens a le sien).
pub(crate) fn recover_with(jobs: &Path, abandoned: &str) {
    for dir in job_dirs(jobs) {
        let finished = dir.join("done").exists() || dir.join("error").exists();
        if !dir.join("started").exists() || finished {
            continue;
        }
        if dir.join("attempts").exists() {
            write_atomic(&dir, "error", abandoned);
            tracing::warn!("tâche interrompue deux fois, abandonnée");
            continue;
        }
        write_atomic(&dir, "attempts", "1");
        for name in ["started", "progress"] {
            let _ = fs::remove_file(dir.join(name));
        }
        tracing::info!("tâche interrompue, remise en attente");
    }
}

pub(crate) fn job_dirs(jobs: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<(u64, PathBuf)> = fs::read_dir(jobs)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let id = entry.file_name().to_str()?.parse::<u64>().ok()?;
            Some((id, entry.path()))
        })
        .collect();
    dirs.sort();
    dirs.into_iter().map(|(_, path)| path).collect()
}

/// Dossiers prêts et pas encore pris, les plus anciens d'abord, sauf les PDF
/// demandés au téléchargement d'une note, en tête : quelqu'un les attend
/// devant son écran (voir [`super::EXPORT_BASE`]).
pub(crate) fn ready_jobs(jobs: &Path) -> Vec<PathBuf> {
    let mut ready: Vec<PathBuf> = job_dirs(jobs)
        .into_iter()
        .filter(|dir| dir.join("job.json").exists() && !dir.join("started").exists())
        .collect();
    // Tri stable : chaque groupe garde son ordre.
    ready.sort_by_key(|dir| !is_export(dir));
    ready
}

/// Dossier d'un PDF fait à la demande, d'après son numéro.
fn is_export(dir: &Path) -> bool {
    dir.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.parse::<i64>().ok())
        .is_some_and(|id| id >= super::EXPORT_BASE)
}

/// Prend une tâche : `started` créé de façon exclusive.
pub(crate) fn claim(dir: &Path) -> bool {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.join("started"))
        .is_ok()
}

/// Traite une tâche déjà prise, et finit toujours par `done` ou `error`.
pub fn process_job(dir: &Path, convert: Convert<'_>) {
    let result = (|| {
        let raw = fs::read(dir.join("job.json")).map_err(|_| "Tâche illisible.".to_string())?;
        let spec: JobSpec =
            serde_json::from_slice(&raw).map_err(|_| "Tâche illisible.".to_string())?;
        let progress = |percent: u8| write_atomic(dir, "progress", &percent.min(99).to_string());
        convert(&spec, dir, &progress)?;
        let output = dir.join(&spec.output);
        match fs::metadata(&output) {
            Ok(meta) if meta.len() > 0 => Ok(()),
            _ => Err("Le résultat est vide.".to_string()),
        }
    })();
    match result {
        Ok(()) => write_atomic(dir, "done", ""),
        Err(message) => {
            tracing::warn!(%message, "conversion en échec");
            write_atomic(dir, "error", &message);
        }
    }
}

/// Écrit un petit fichier d'état d'un coup (écriture puis renommage) : dashu
/// ne lit jamais un fichier à moitié écrit.
pub(crate) fn write_atomic(dir: &Path, name: &str, content: &str) {
    let tmp = dir.join(format!(".{name}.tmp"));
    if fs::write(&tmp, content).is_ok() {
        let _ = fs::rename(&tmp, dir.join(name));
    }
}

// ---------------------------------------------------------------------
// Les conversions
// ---------------------------------------------------------------------

/// Outils présents sur la machine.
pub struct Tools {
    /// Filtre ffmpeg `zscale` (bibliothèque zimg) : nécessaire pour ramener
    /// une vidéo HDR d'iPhone en couleurs normales.
    pub zscale: bool,
}

impl Tools {
    pub fn detect() -> Self {
        let zscale = Command::new("ffmpeg")
            .args(["-hide_banner", "-filters"])
            .output()
            .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains(" zscale "));
        Self { zscale }
    }

    pub fn convert(&self, spec: &JobSpec, dir: &Path, progress: &dyn Fn(u8)) -> Result<(), String> {
        match spec.task {
            Task::Compress => self.compress(spec, dir, progress),
            Task::Thumbnail => self.thumbnail(spec, dir),
            Task::Convert => self.transform(spec, dir, progress),
        }
    }

    /// Conversion du menu « Convertir » : la sortie `spec.to`, dans sa
    /// définition d'origine (seule la compression réduit).
    fn transform(&self, spec: &JobSpec, dir: &Path, progress: &dyn Fn(u8)) -> Result<(), String> {
        let input = dir.join(&spec.input);
        let output = dir.join(&spec.output);
        let impossible = || "Conversion impossible pour ce fichier.".to_string();
        match (spec.to.ok_or_else(impossible)?, spec.media) {
            (to @ (Conversion::Jpg | Conversion::Png | Conversion::Webp), media) => {
                let image = match media {
                    Media::Image => load_image(&input)?,
                    Media::Heic => load_heic(&input, dir)?,
                    _ => return Err(impossible()),
                };
                save_as(image, &output, to)
            }
            (Conversion::Mp4, Media::Video) => {
                let probe = probe(&input)?;
                let filters = full_size_filters(probe.hdr && self.zscale);
                let mut cmd = Command::new("ffmpeg");
                cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y", "-i"])
                    .arg(&input)
                    .args(video_args(&filters))
                    .arg(&output);
                run_tool(cmd, Duration::from_secs(3600), |line| {
                    if let Some(percent) = ffmpeg_progress(line, probe.duration) {
                        progress(percent);
                    }
                })
            }
            (Conversion::Mp3, Media::Video | Media::Audio) => {
                let probe = probe(&input)?;
                let mut cmd = Command::new("ffmpeg");
                cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y", "-i"])
                    .arg(&input)
                    .args(mp3_args())
                    .arg(&output);
                run_tool(cmd, Duration::from_secs(1800), |line| {
                    if let Some(percent) = ffmpeg_progress(line, probe.duration) {
                        progress(percent);
                    }
                })
                .map_err(|e| {
                    e.replace(
                        "fichier illisible ou abîmé",
                        "fichier sans son, illisible ou abîmé",
                    )
                })
            }
            (Conversion::Pages, Media::Pdf) => {
                let (first, last) = spec.pages.ok_or_else(impossible)?;
                let mut cmd = Command::new("gs");
                cmd.args(pages_args(&output, first, last)).arg(&input);
                run_tool(cmd, Duration::from_secs(600), |_| {})
            }
            (to @ (Conversion::Pdf | Conversion::Html | Conversion::Docx), Media::Document) => {
                for (name, content) in [
                    (PDF_TEMPLATE, PDF_TEMPLATE_TYPST),
                    (PDF_FILTER, PDF_FILTER_LUA),
                ] {
                    fs::write(dir.join(name), content)
                        .map_err(|_| "La conversion a échoué.".to_string())?;
                }
                // Le document de référence Word, posé par dashu à côté du
                // Markdown (export Word d'une note d'audit de 1Life).
                let reference = dir.join(super::REFERENCE_DOCX);
                let reference =
                    (to == Conversion::Docx && reference.is_file()).then_some(reference);
                poser_photos(dir)?;
                let cmd = pandoc_command(to, dir, &input, &output, reference.as_deref())
                    .ok_or_else(impossible)?;
                run_tool(cmd, Duration::from_secs(300), |_| {})
            }
            _ => Err(impossible()),
        }
    }

    fn compress(&self, spec: &JobSpec, dir: &Path, progress: &dyn Fn(u8)) -> Result<(), String> {
        let input = dir.join(&spec.input);
        let output = dir.join(&spec.output);
        match spec.media {
            Media::Video => self.video(&input, &output, progress),
            Media::Image => compress_image(&input, &output),
            Media::Audio | Media::Document => Err("Conversion impossible pour ce fichier.".into()),
            Media::Heic => save_jpeg(
                fit(load_heic(&input, dir)?, IMAGE_MAX_SIDE),
                &output,
                JPEG_QUALITY,
            ),
            Media::Pdf => {
                let mut cmd = Command::new("gs");
                cmd.args(pdf_args(&output)).arg(&input);
                run_tool(cmd, Duration::from_secs(600), |_| {})
            }
        }
    }

    /// Vignette (`spec.output`) et, s'il est demandé, grand aperçu
    /// (`spec.preview`) : la photo, la première page du PDF, ou une image de
    /// la vidéo prise au début.
    fn thumbnail(&self, spec: &JobSpec, dir: &Path) -> Result<(), String> {
        let input = dir.join(&spec.input);
        let image = match spec.media {
            Media::Image => load_image(&input)?,
            Media::Audio => return Err("Pas de vignette pour un son.".into()),
            Media::Document => return Err("Pas de vignette pour un document.".into()),
            Media::Heic => load_heic(&input, dir)?,
            Media::Pdf => {
                let page = dir.join("page.ppm");
                let cmd = first_page_command(&input, &page);
                run_tool(cmd, Duration::from_secs(120), |_| {})?;
                let image = load_image(&page);
                let _ = fs::remove_file(&page);
                image?
            }
            Media::Video => {
                let probe = probe(&input)?;
                let frame = dir.join("frame.jpg");
                let at = (probe.duration / 3.0).min(1.0);
                let mut cmd = Command::new("ffmpeg");
                cmd.args([
                    "-nostdin",
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-y",
                    "-ss",
                ])
                .arg(format!("{at:.2}"))
                .arg("-i")
                .arg(&input)
                .args(frame_args(probe.hdr && self.zscale))
                .arg(&frame);
                run_tool(cmd, Duration::from_secs(120), |_| {})?;
                let image = load_image(&frame);
                let _ = fs::remove_file(&frame);
                image?
            }
        };
        save_jpeg(
            image.thumbnail(THUMB_SIDE, THUMB_SIDE),
            &dir.join(&spec.output),
            75,
        )?;
        // En dernier : l'image est donnée, pas copiée (48 Mpx : 146 Mo).
        if let Some(preview) = &spec.preview {
            save_jpeg(fit(image, PREVIEW_SIDE), &dir.join(preview), JPEG_QUALITY)?;
        }
        Ok(())
    }

    fn video(&self, input: &Path, output: &Path, progress: &dyn Fn(u8)) -> Result<(), String> {
        let probe = probe(input)?;
        let filters = video_filters(probe.hdr && self.zscale);
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y", "-i"])
            .arg(input)
            .args(video_args(&filters))
            .arg(output);
        let duration = probe.duration;
        run_tool(cmd, Duration::from_secs(3600), |line| {
            if let Some(percent) = ffmpeg_progress(line, duration) {
                progress(percent);
            }
        })
    }
}

/// Arguments ffmpeg d'une vidéo compressée, entre l'entrée et la sortie.
pub fn video_args(filters: &str) -> Vec<String> {
    [
        "-map",
        "0:v:0",
        "-map",
        "0:a:0?",
        "-vf",
        filters,
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "23",
        "-c:a",
        "aac",
        "-b:a",
        "128k",
        "-movflags",
        "+faststart",
        "-progress",
        "pipe:1",
        "-nostats",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Filtres vidéo : 1080p au plus (dans les deux sens, pour les vidéos
/// verticales), et pour une vidéo HDR, retour aux couleurs standard (SDR).
pub fn video_filters(tonemap: bool) -> String {
    let scale = format!(
        "scale=w='min({VIDEO_MAX_SIDE},iw)':h='min({VIDEO_MAX_SIDE},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2"
    );
    if tonemap {
        format!(
            "zscale=t=linear:npl=100:p=bt709,format=gbrpf32le,tonemap=tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,{scale},format=yuv420p"
        )
    } else {
        format!("{scale},format=yuv420p")
    }
}

/// Filtres d'une vidéo convertie en MP4 sans être réduite : dimensions
/// paires (exigées par H.264), et pour une vidéo HDR, retour au SDR.
pub fn full_size_filters(tonemap: bool) -> String {
    let even = "scale=w=trunc(iw/2)*2:h=trunc(ih/2)*2";
    if tonemap {
        format!(
            "zscale=t=linear:npl=100:p=bt709,format=gbrpf32le,tonemap=tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,{even},format=yuv420p"
        )
    } else {
        format!("{even},format=yuv420p")
    }
}

/// Gabarit du PDF (mise en page façon Notion) et filtre des images, écrits
/// dans le dossier de la tâche : voir `src/tools/pdf/`.
const PDF_TEMPLATE: &str = "gabarit.typst";
const PDF_TEMPLATE_TYPST: &str = include_str!("pdf/gabarit.typst");
const PDF_FILTER: &str = "images.lua";
const PDF_FILTER_LUA: &str = include_str!("pdf/images.lua");

/// pandoc prêt à convertir un document de la tâche `dir`. Il tourne dans ce
/// dossier : pour un PDF, pandoc 3.1 (celui de Debian 13) écrit le source
/// Typst et le PDF intermédiaire dans le dossier courant, sans regarder
/// `TMPDIR`, et sous systemd le dossier courant est `/`, en lecture seule.
/// Ses autres fichiers de travail (et ceux de Typst) vont au même endroit.
/// `reference` : un document de référence Word (styles, en-tête, pied de
/// page), dans le dossier de la tâche ; nommé sur la ligne de commande, il
/// passe le bac à sable de pandoc (`--sandbox`).
pub fn pandoc_command(
    to: Conversion,
    dir: &Path,
    input: &Path,
    output: &Path,
    reference: Option<&Path>,
) -> Option<Command> {
    let mut args = pandoc_args(to, dir, input, output)?;
    if let Some(reference) = reference.filter(|_| to == Conversion::Docx) {
        // Avant `--output <sortie> <entrée>`, toujours les trois derniers.
        let at = args.len() - 3;
        args.insert(at, "--reference-doc".into());
        args.insert(at + 1, reference.to_string_lossy().into_owned());
    }
    let mut cmd = Command::new("pandoc");
    cmd.args(args)
        .current_dir(dir)
        .env("TMPDIR", dir)
        .env("HOME", dir)
        .env("XDG_CACHE_HOME", dir);
    Some(cmd)
}

/// Arguments de pandoc pour un document (Markdown ou texte, lu comme du
/// Markdown) vers `to`. `--sandbox` : pandoc ne lit que le fichier donné
/// (pas d'image ni d'inclusion ailleurs sur le disque), en plus de
/// l'isolement du service. Le PDF passe par Typst, bien plus léger que LaTeX,
/// avec notre gabarit et le filtre des images. `None` pour une sortie qui
/// n'est pas un document.
pub fn pandoc_args(to: Conversion, dir: &Path, input: &Path, output: &Path) -> Option<Vec<String>> {
    // Une adresse écrite telle quelle est un lien, comme dans la note. Un bloc
    // brut (`{=typst}`, `{=openxml}`) reste du texte : l'auteur d'une note
    // partagée ne glisse pas de code dans le document d'un autre.
    let mut args: Vec<String> = [
        "--sandbox",
        "--from",
        "markdown+autolink_bare_uris-raw_attribute",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    match to {
        Conversion::Pdf => {
            args.extend(["--to", "typst", "--pdf-engine", "typst"].map(String::from));
            args.push("--template".into());
            args.push(dir.join(PDF_TEMPLATE).to_string_lossy().into_owned());
            args.push("--lua-filter".into());
            args.push(dir.join(PDF_FILTER).to_string_lossy().into_owned());
        }
        // Une page complète (en-tête, styles), lisible seule dans un navigateur.
        Conversion::Html => args.extend(["--to", "html5", "--standalone"].map(String::from)),
        Conversion::Docx => {
            // Une image seule dans son paragraphe n'est pas une figure, dont la
            // légende serait le nom du fichier (le filtre du PDF fait de même).
            args[2].push_str("-implicit_figures");
            args.extend(["--to", "docx", "--lua-filter"].map(String::from));
            args.push(dir.join(PDF_FILTER).to_string_lossy().into_owned());
        }
        _ => return None,
    }
    args.push("--output".into());
    args.push(output.to_string_lossy().into_owned());
    args.push(input.to_string_lossy().into_owned());
    Some(args)
}

/// Arguments ffmpeg du son en MP3 (qualité variable, autour de 190 kb/s).
pub fn mp3_args() -> Vec<String> {
    [
        "-map",
        "0:a:0",
        "-vn",
        "-c:a",
        "libmp3lame",
        "-q:a",
        "2",
        "-progress",
        "pipe:1",
        "-nostats",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Arguments Ghostscript : les pages `first` à `last` dans un nouveau PDF.
/// Deux nombres déjà vérifiés (voir `parse_pages`), jamais du texte tapé.
pub fn pages_args(output: &Path, first: u32, last: u32) -> Vec<String> {
    vec![
        "-sDEVICE=pdfwrite".into(),
        format!("-dFirstPage={first}"),
        format!("-dLastPage={last}"),
        "-dSAFER".into(),
        "-dNOPAUSE".into(),
        "-dBATCH".into(),
        "-dQUIET".into(),
        format!("-sOutputFile={}", output.display()),
    ]
}

/// Arguments ffmpeg pour extraire une image d'une vidéo (1280 px au plus).
pub fn frame_args(tonemap: bool) -> Vec<String> {
    let scale = "scale=w='min(1280,iw)':h='min(1280,ih)':force_original_aspect_ratio=decrease";
    let filters = if tonemap {
        format!(
            "zscale=t=linear:npl=100:p=bt709,format=gbrpf32le,tonemap=tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,{scale},format=yuvj420p"
        )
    } else {
        scale.to_string()
    };
    ["-frames:v", "1", "-vf", &filters, "-q:v", "3"]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

/// Ghostscript pour la première page d'un PDF, arrêté s'il écrit plus de 513 Mio. Un PDF de
/// 600 octets peut annoncer une page de 50 m, soit 145 Go de pixels : le disque serait plein
/// avant la limite de temps. [`load_image`] refuse de toute façon plus de 512 Mio.
fn first_page_command(input: &Path, page: &Path) -> Command {
    let mut cmd = Command::new("sh");
    // `ulimit -f` compte en blocs de 512 octets.
    cmd.args(["-c", "ulimit -f 1050624 && exec gs \"$@\"", "gs"])
        .args(first_page_args(page))
        .arg(input);
    cmd
}

/// Arguments Ghostscript : la première page d'un PDF (110 dpi), en PPM : les mêmes
/// pixels qu'en PNG, sans le temps de les compresser.
pub fn first_page_args(output: &Path) -> Vec<String> {
    vec![
        "-sDEVICE=ppmraw".into(),
        "-r110".into(),
        "-dFirstPage=1".into(),
        "-dLastPage=1".into(),
        "-dTextAlphaBits=4".into(),
        "-dGraphicsAlphaBits=4".into(),
        "-dSAFER".into(),
        "-dNOPAUSE".into(),
        "-dBATCH".into(),
        "-dQUIET".into(),
        format!("-sOutputFile={}", output.display()),
    ]
}

/// Arguments Ghostscript : réglage « ebook », images à 150 dpi.
pub fn pdf_args(output: &Path) -> Vec<String> {
    vec![
        "-sDEVICE=pdfwrite".into(),
        "-dCompatibilityLevel=1.5".into(),
        "-dPDFSETTINGS=/ebook".into(),
        "-dSAFER".into(),
        "-dNOPAUSE".into(),
        "-dBATCH".into(),
        "-dQUIET".into(),
        format!("-sOutputFile={}", output.display()),
    ]
}

/// Progression lue dans une ligne de `-progress pipe:1` de ffmpeg.
pub fn ffmpeg_progress(line: &str, duration: f64) -> Option<u8> {
    let micros: f64 = line.strip_prefix("out_time_us=")?.trim().parse().ok()?;
    (duration > 0.0).then(|| ((micros / 1e6 / duration) * 100.0).clamp(0.0, 99.0) as u8)
}

struct Probe {
    /// Durée en secondes (0 si inconnue).
    duration: f64,
    /// Vidéo HDR (HLG ou PQ), comme celles des iPhone récents.
    hdr: bool,
}

fn probe(input: &Path) -> Result<Probe, String> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=color_transfer:format=duration",
            "-of",
            "default=noprint_wrappers=1",
        ])
        .arg(input)
        .stdin(Stdio::null())
        .output()
        .map_err(|_| "Outil de conversion absent du serveur (ffprobe).".to_string())?;
    if !out.status.success() {
        return Err("Vidéo illisible.".into());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut probe = Probe {
        duration: 0.0,
        hdr: false,
    };
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("duration=") {
            probe.duration = value.trim().parse().unwrap_or(0.0);
        } else if let Some(value) = line.strip_prefix("color_transfer=") {
            probe.hdr = matches!(value.trim(), "arib-std-b67" | "smpte2084");
        }
    }
    Ok(probe)
}

/// Pourquoi un outil n'a pas abouti.
#[derive(Debug)]
pub(crate) enum ToolError {
    /// Absent du serveur (le nom du programme).
    Missing(String),
    /// Arrêté au bout de sa limite de temps.
    Timeout,
    /// Son état n'a pas pu être lu.
    Lost,
    /// Sorti en erreur : la fin de sa sortie d'erreur.
    Failed(String),
}

/// Lance un outil avec une limite de temps. `on_line` reçoit chaque ligne de
/// sa sortie standard (la progression de ffmpeg) ; la sortie d'erreur part
/// dans les logs en cas d'échec.
fn run_tool(cmd: Command, timeout: Duration, on_line: impl FnMut(&str)) -> Result<(), String> {
    run_command(cmd, timeout, on_line).map_err(|error| match error {
        ToolError::Missing(program) => {
            format!("Outil de conversion absent du serveur ({program}).")
        }
        ToolError::Timeout => "Trop long : la conversion a été arrêtée.".into(),
        ToolError::Lost => "La conversion a échoué.".into(),
        ToolError::Failed(_) => "La conversion a échoué : fichier illisible ou abîmé.".into(),
    })
}

/// [`run_tool`], avec la raison de l'échec plutôt qu'un message : le
/// téléchargeur de liens en tire le sien.
pub(crate) fn run_command(
    mut cmd: Command,
    timeout: Duration,
    mut on_line: impl FnMut(&str),
) -> Result<(), ToolError> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|_| ToolError::Missing(program.clone()))?;

    let (tx, rx) = mpsc::channel::<String>();
    if let Some(stdout) = child.stdout.take() {
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
    }
    let stderr = child.stderr.take().map(|mut stderr| {
        thread::spawn(move || {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            // Seule la fin compte, et on ne garde pas des mégaoctets.
            let tail: VecDeque<&str> = text.lines().rev().take(8).collect();
            tail.into_iter().rev().collect::<Vec<_>>().join(" | ")
        })
    });

    let deadline = Instant::now() + timeout;
    // Un outil ferme sa sortie en finissant : on le regarde aussitôt, puis de moins en
    // moins souvent s'il continue de tourner.
    let mut pause = Duration::from_millis(1);
    let status = loop {
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(line) => on_line(&line),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                thread::sleep(pause);
                pause = (pause * 2).min(Duration::from_millis(200));
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() > deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ToolError::Timeout);
            }
            Ok(None) => {}
            Err(_) => return Err(ToolError::Lost),
        }
    };
    // Jusqu'à la fermeture de la sortie : l'outil peut finir avant que sa dernière ligne
    // soit lue. Attente bornée, au cas où un programme qu'il a lancé la garderait ouverte.
    while let Ok(line) = rx.recv_timeout(Duration::from_millis(100)) {
        on_line(&line);
    }
    if status.success() {
        return Ok(());
    }
    let detail = stderr.and_then(|h| h.join().ok()).unwrap_or_default();
    // Sans la sortie d'erreur : ffmpeg y cite les métadonnées du fichier, yt-dlp l'adresse.
    tracing::warn!(%program, %status, "outil de conversion en échec");
    Err(ToolError::Failed(detail))
}

/// Photo : orientation EXIF appliquée, 2560 px au plus sur le grand côté,
/// transparence posée sur du blanc, JPEG qualité 82.
pub fn compress_image(input: &Path, output: &Path) -> Result<(), String> {
    save_jpeg(
        fit(load_image(input)?, IMAGE_MAX_SIDE),
        output,
        JPEG_QUALITY,
    )
}

/// Réduit les photos que dashu a posées à côté du Markdown ([`super::PHOTO`]) :
/// `photo-…-01` devient `photo-…-01.jpg`, que le filtre `images.lua` place dans
/// le document. Réécrites, elles sont droites, et sans la position ni la date
/// que l'appareil y avait mises. Une image illisible ou trop grande n'a pas de
/// `.jpg` : elle garde son texte.
fn poser_photos(dir: &Path) -> Result<(), String> {
    let photos: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|_| "La conversion a échoué.".to_string())?
        .flatten()
        .filter(|entree| {
            let nom = entree.file_name();
            nom.to_string_lossy().starts_with(super::PHOTO)
        })
        .map(|entree| entree.path())
        .collect();
    // Une à la fois : une seule photo décodée en mémoire.
    for photo in photos {
        let _ = photo_reduite(&photo, &photo.with_extension("jpg"), PHOTO_MAX_DECODEE);
    }
    Ok(())
}

fn photo_reduite(photo: &Path, sortie: &Path, max_decodee: u64) -> Result<(), String> {
    let image = fit(load_image_max(photo, max_decodee)?, PHOTO_MAX_SIDE);
    // La taille imprimée : 6,3 pouces sur 8,5 au plus (16 × 21,6 cm). Sans elle,
    // Word laisse une photo en hauteur dépasser de la page.
    let dpi = (f64::from(image.width()) / 6.3)
        .max(f64::from(image.height()) / 8.5)
        .max(72.0)
        .ceil();
    let mut jpeg = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY);
    encoder.set_pixel_density(PixelDensity::dpi(dpi as u16));
    encoder
        .encode_image(&flatten_on_white(image))
        .map_err(|_| "Photo impossible à réduire.".to_string())?;
    fs::write(sortie, jpeg).map_err(|_| "Photo impossible à écrire.".to_string())
}

/// Lit une photo HEIC : libheif la décode (rotation de l'iPhone appliquée) dans un PNG
/// passager, sans compression puisqu'il est relu aussitôt. L'option existe partout où la
/// commande s'appelle `heif-dec` (libheif 1.18 et plus ; Debian 13 a la 1.19 ou la 1.23).
fn load_heic(input: &Path, dir: &Path) -> Result<DynamicImage, String> {
    let decoded = dir.join("decoded.png");
    let mut cmd = Command::new("heif-dec");
    cmd.args(["--png-compression-level", "0"])
        .arg(input)
        .arg(&decoded);
    run_tool(cmd, Duration::from_secs(120), |_| {})
        .map_err(|e| e.replace("La conversion", "La lecture de la photo"))?;
    let image = load_image(&decoded);
    let _ = fs::remove_file(&decoded);
    image
}

/// Lit une image, avec l'orientation enregistrée par l'appareil appliquée.
fn load_image(path: &Path) -> Result<DynamicImage, String> {
    load_image_max(path, 512 * 1024 * 1024)
}

/// Comme [`load_image`], `max` octets au plus une fois décodée.
fn load_image_max(path: &Path, max: u64) -> Result<DynamicImage, String> {
    let unreadable = |_| "Image illisible.".to_string();
    let mut reader = ImageReader::open(path)
        .map_err(unreadable)?
        .with_guessed_format()
        .map_err(unreadable)?;
    // Contre les « bombes » : une petite image qui se décompresse en géant.
    let mut limits = Limits::default();
    limits.max_image_width = Some(20_000);
    limits.max_image_height = Some(20_000);
    limits.max_alloc = Some(max);
    reader.limits(limits);

    let mut decoder = reader
        .into_decoder()
        .map_err(|_| "Image illisible.".to_string())?;
    // Lue dans l'en-tête, avant de décoder quoi que ce soit.
    if decoder.total_bytes() > max {
        return Err("Image trop grande.".into());
    }
    let orientation = decoder.orientation().ok();
    let mut image = DynamicImage::from_decoder(decoder)
        .map_err(|_| "Image illisible ou trop grande.".to_string())?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    Ok(image)
}

/// Réduit une image pour qu'elle tienne dans un carré de `side` pixels.
fn fit(image: DynamicImage, side: u32) -> DynamicImage {
    if image.width() <= side && image.height() <= side {
        return image;
    }
    match image {
        DynamicImage::ImageRgb8(rgb) => DynamicImage::ImageRgb8(reduire(&rgb, side)),
        // Transparence, niveaux de gris, 16 bits : plus rares.
        autre => autre.resize(side, side, FilterType::Lanczos3),
    }
}

/// `DynamicImage::resize(side, side, Lanczos3)` de la crate `image` pour une photo trop
/// grande : les mêmes octets (essai `reduction_identique_a_la_crate`), ligne par ligne au
/// lieu de colonne par colonne. Deux à cinq fois plus rapide, et sans son image
/// intermédiaire (246 Mo pour 48 Mpx).
fn reduire(image: &RgbImage, side: u32) -> RgbImage {
    let (w, h) = image.dimensions();
    let ratio = (f64::from(side) / f64::from(w)).min(f64::from(side) / f64::from(h));
    let taille = |cote: u32| ((f64::from(cote) * ratio).round() as u32).max(1);
    let (nw, nh) = (taille(w), taille(h));

    let large = w as usize * 3;
    let colonnes = poids_lanczos(w, nw);
    let mut ligne = vec![0f32; large];
    let mut sortie = Vec::with_capacity(nw as usize * nh as usize * 3);
    for (haut, poids) in poids_lanczos(h, nh) {
        ligne.fill(0.0);
        let sources = image.as_raw()[haut * large..].chunks_exact(large);
        for (source, p) in sources.zip(&poids) {
            for (total, octet) in ligne.iter_mut().zip(source) {
                *total += f32::from(*octet) * p;
            }
        }
        for (gauche, poids) in &colonnes {
            let mut total = [0f32; 3];
            for (pixel, p) in ligne[gauche * 3..].as_chunks::<3>().0.iter().zip(poids) {
                total[0] += pixel[0] * p;
                total[1] += pixel[1] * p;
                total[2] += pixel[2] * p;
            }
            sortie.extend(total.map(|v| (v.clamp(0.0, 255.0) + 0.5) as u8));
        }
    }
    RgbImage::from_raw(nw, nh, sortie).expect("taille calculée au-dessus")
}

/// Pour chaque pixel d'un côté réduit de `de` à `vers` : le premier pixel de départ, et le
/// poids de chacun de ceux qui comptent.
fn poids_lanczos(de: u32, vers: u32) -> Vec<(usize, Vec<f32>)> {
    let sinc = |x: f32| {
        let a = x * std::f32::consts::PI;
        if x == 0.0 { 1.0 } else { a.sin() / a }
    };
    let ratio = de as f32 / vers as f32;
    (0..vers)
        .map(|n| {
            let centre = (n as f32 + 0.5) * ratio;
            let debut = ((centre - 3.0 * ratio).floor() as i64).clamp(0, i64::from(de) - 1);
            let fin = ((centre + 3.0 * ratio).ceil() as i64).clamp(debut + 1, i64::from(de));
            let mut poids: Vec<f32> = (debut..fin)
                .map(|i| (i as f32 - (centre - 0.5)) / ratio)
                .map(|x| match x.abs() < 3.0 {
                    true => sinc(x) * sinc(x / 3.0),
                    false => 0.0,
                })
                .collect();
            let somme: f32 = poids.iter().sum();
            poids.iter_mut().for_each(|p| *p /= somme);
            (debut as usize, poids)
        })
        .collect()
}

/// Image convertie, dans sa définition d'origine. Le JPEG perd la
/// transparence (posée sur du blanc) ; PNG et WebP (sans perte) la gardent.
pub fn save_as(image: DynamicImage, output: &Path, to: Conversion) -> Result<(), String> {
    let format = match to {
        Conversion::Jpg => return save_jpeg(image, output, 90),
        Conversion::Png => ImageFormat::Png,
        Conversion::Webp => ImageFormat::WebP,
        _ => return Err("Conversion impossible pour ce fichier.".into()),
    };
    // Le WebP sans perte ne connaît que le RGB et le RGBA en 8 bits.
    let image = match image.color().has_alpha() {
        true => DynamicImage::ImageRgba8(image.into_rgba8()),
        false => DynamicImage::ImageRgb8(image.into_rgb8()),
    };
    let file =
        fs::File::create(output).map_err(|_| "Écriture du résultat impossible.".to_string())?;
    image
        .write_to(&mut BufWriter::new(file), format)
        .map_err(|_| "Écriture du résultat impossible.".to_string())
}

fn save_jpeg(image: DynamicImage, output: &Path, quality: u8) -> Result<(), String> {
    let rgb = flatten_on_white(image);
    let file =
        fs::File::create(output).map_err(|_| "Écriture du résultat impossible.".to_string())?;
    let mut writer = BufWriter::new(file);
    JpegEncoder::new_with_quality(&mut writer, quality)
        .encode_image(&rgb)
        .map_err(|_| "Écriture du résultat impossible.".to_string())
}

/// JPEG n'a pas de transparence : les zones transparentes deviennent blanches.
fn flatten_on_white(image: DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.into_rgb8();
    }
    let rgba = image.into_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        let blend =
            |c: u8| ((u16::from(c) * u16::from(a) + 255 * (255 - u16::from(a))) / 255) as u8;
        Rgb([blend(r), blend(g), blend(b)])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progression_de_ffmpeg() {
        assert_eq!(ffmpeg_progress("out_time_us=5000000", 10.0), Some(50));
        assert_eq!(ffmpeg_progress("out_time_us=12000000", 10.0), Some(99));
        assert_eq!(ffmpeg_progress("out_time_us=N/A", 10.0), None);
        assert_eq!(ffmpeg_progress("frame=12", 10.0), None);
        assert_eq!(ffmpeg_progress("out_time_us=1000", 0.0), None);
    }

    #[test]
    fn filtres_video() {
        let sdr = video_filters(false);
        assert!(sdr.starts_with("scale=w='min(1920,iw)'"));
        assert!(sdr.ends_with("format=yuv420p"));
        assert!(!sdr.contains("tonemap"));
        let hdr = video_filters(true);
        assert!(hdr.starts_with("zscale=t=linear"));
        assert!(hdr.contains("tonemap=tonemap=hable"));
    }

    #[test]
    fn arguments_ghostscript() {
        let args = pdf_args(Path::new("/tmp/out.pdf"));
        assert!(args.contains(&"-dSAFER".to_string()));
        assert!(args.contains(&"-dPDFSETTINGS=/ebook".to_string()));
        assert_eq!(args.last().unwrap(), "-sOutputFile=/tmp/out.pdf");

        let page = first_page_args(Path::new("/tmp/page.ppm"));
        assert!(page.contains(&"-dSAFER".to_string()));
        assert!(page.contains(&"-sDEVICE=ppmraw".to_string()));
    }

    #[test]
    fn photo_reduite_et_transparence_sur_blanc() {
        let dir = std::env::temp_dir().join(format!("dashu-photo-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let input = dir.join("grande.png");
        let output = dir.join("sortie.jpg");
        image::RgbaImage::from_pixel(4000, 1000, image::Rgba([10, 20, 30, 0]))
            .save(&input)
            .unwrap();

        compress_image(&input, &output).unwrap();
        let result = image::open(&output).unwrap();
        assert_eq!((result.width(), result.height()), (2560, 640));
        // Entièrement transparente : elle devient blanche.
        let pixel = result.to_rgb8().get_pixel(10, 10).0;
        assert!(pixel.iter().all(|&c| c > 250), "{pixel:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn photo_convertie_en_png_jpeg_et_webp() {
        let dir = std::env::temp_dir().join(format!("dashu-formats-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let input = dir.join("photo.png");
        image::RgbaImage::from_pixel(300, 200, image::Rgba([200, 80, 40, 255]))
            .save(&input)
            .unwrap();
        let image = load_image(&input).unwrap();
        for (to, format) in [
            (Conversion::Jpg, ImageFormat::Jpeg),
            (Conversion::Png, ImageFormat::Png),
            (Conversion::Webp, ImageFormat::WebP),
        ] {
            let output = dir.join(format!("sortie.{}", to.key()));
            save_as(image.clone(), &output, to).unwrap();
            let reader = ImageReader::open(&output)
                .unwrap()
                .with_guessed_format()
                .unwrap();
            assert_eq!(reader.format(), Some(format), "{to:?}");
            // Aucune réduction : la définition d'origine.
            let back = reader.decode().unwrap();
            assert_eq!((back.width(), back.height()), (300, 200), "{to:?}");
        }
        assert!(save_as(image, &dir.join("x.mp3"), Conversion::Mp3).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn arguments_des_conversions() {
        let pages = pages_args(Path::new("/tmp/out.pdf"), 2, 4);
        assert!(pages.contains(&"-dFirstPage=2".to_string()));
        assert!(pages.contains(&"-dLastPage=4".to_string()));
        assert!(pages.contains(&"-dSAFER".to_string()));
        assert!(mp3_args().contains(&"libmp3lame".to_string()));
        assert!(full_size_filters(false).starts_with("scale=w=trunc(iw/2)*2"));
        assert!(full_size_filters(true).contains("tonemap=tonemap=hable"));
    }

    #[test]
    fn arguments_de_pandoc() {
        let dir = Path::new("/j");
        let (input, output) = (Path::new("/j/input.md"), Path::new("/j/output.pdf"));
        let pdf = pandoc_args(Conversion::Pdf, dir, input, output).unwrap();
        // Toujours en bac à sable, lu comme du Markdown, le fichier en dernier.
        assert_eq!(
            &pdf[..3],
            [
                "--sandbox",
                "--from",
                "markdown+autolink_bare_uris-raw_attribute"
            ]
        );
        assert!(pdf.windows(2).any(|w| w == ["--pdf-engine", "typst"]));
        assert!(
            pdf.windows(2)
                .any(|w| w == ["--template", "/j/gabarit.typst"])
        );
        assert!(
            pdf.windows(2)
                .any(|w| w == ["--lua-filter", "/j/images.lua"])
        );
        assert!(pdf.windows(2).any(|w| w == ["--output", "/j/output.pdf"]));
        assert_eq!(pdf.last().unwrap(), "/j/input.md");
        let html = pandoc_args(Conversion::Html, dir, input, Path::new("/j/output.html")).unwrap();
        assert!(html.contains(&"--standalone".to_string()) && html.contains(&"html5".to_string()));
        let docx = pandoc_args(Conversion::Docx, dir, input, Path::new("/j/output.docx")).unwrap();
        assert!(docx.windows(2).any(|w| w == ["--to", "docx"]));
        assert_eq!(
            docx[2],
            "markdown+autolink_bare_uris-raw_attribute-implicit_figures"
        );
        assert!(
            docx.windows(2)
                .any(|w| w == ["--lua-filter", "/j/images.lua"])
        );
        // Le gabarit ne sert qu'au PDF, le filtre des images au PDF et au Word.
        assert!(!docx.contains(&"--template".to_string()));
        assert!(
            !html
                .iter()
                .any(|a| a == "--template" || a == "--lua-filter")
        );
        // Rien d'autre ne passe par pandoc.
        assert!(pandoc_args(Conversion::Mp3, dir, input, output).is_none());
    }

    #[test]
    fn pandoc_tourne_dans_le_dossier_de_la_tache() {
        // Panne du 15 novembre 2026 : lancé depuis `/` (en lecture seule sous
        // systemd), pandoc ne pouvait pas écrire le source Typst du PDF.
        let dir = Path::new("/srv/dashu/tmp/jobs/7");
        let cmd = pandoc_command(
            Conversion::Pdf,
            dir,
            &dir.join("input.md"),
            &dir.join("output.pdf"),
            None,
        )
        .unwrap();
        assert_eq!(cmd.get_program(), "pandoc");
        assert_eq!(cmd.get_current_dir(), Some(dir));
        for var in ["TMPDIR", "HOME", "XDG_CACHE_HOME"] {
            assert!(
                cmd.get_envs()
                    .any(|(k, v)| k == var && v == Some(dir.as_os_str())),
                "{var}"
            );
        }
    }

    #[test]
    fn document_de_reference_word() {
        let dir = Path::new("/srv/dashu/tmp/jobs/8");
        let (input, output) = (dir.join("input.md"), dir.join("output.docx"));
        let reference = dir.join("reference.docx");
        let cmd = pandoc_command(Conversion::Docx, dir, &input, &output, Some(&reference)).unwrap();
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        // Toujours en bac à sable ; la référence avant la sortie et l'entrée.
        assert_eq!(args[0], "--sandbox");
        let at = args.iter().position(|a| a == "--reference-doc").unwrap();
        assert_eq!(args[at + 1], reference.to_string_lossy());
        assert_eq!(args[args.len() - 3], "--output");
        assert_eq!(args.last().unwrap(), &input.to_string_lossy());
        // Seulement pour Word.
        let pdf = pandoc_command(Conversion::Pdf, dir, &input, &output, Some(&reference)).unwrap();
        assert!(!pdf.get_args().any(|a| a == "--reference-doc"));
    }

    /// La vraie conversion, avec pandoc et Typst, dans le bac à sable du
    /// service de conversion (`deploy/lxc/dashu-worker.service`) : dossier
    /// courant `/` en lecture seule, seul `/srv/dashu/tmp` inscriptible, pas
    /// de réseau. Rejoué par la CI (étape « Documents dans le bac à sable du
    /// service de conversion »).
    #[test]
    #[ignore = "pandoc, Typst et le bac à sable systemd : étape de la CI"]
    fn documents_dans_le_bac_a_sable() {
        // Le piège est bien là, sinon ce test ne prouverait rien.
        let cwd = std::env::current_dir().unwrap();
        assert!(fs::write(cwd.join("sonde"), b"x").is_err(), "{cwd:?}");

        let dir = Path::new("/srv/dashu/tmp/jobs/documents");
        fs::create_dir_all(dir).unwrap();
        // Un peu de tout : titre, listes, cases à cocher, tableau, citation,
        // code, image absente, note de bas de page, accents.
        let mut sample = include_str!("../../tests/fixtures/document.md").to_string();
        sample.push_str("\nUne image distante : ![](https://dashu.dev/logo.png).\n");
        sample.push_str("\nUne adresse nue : https://dashu.dev/nue_a.\n");
        fs::write(dir.join("input.md"), sample).unwrap();
        let tools = Tools { zscale: false };
        for (to, magic) in [
            (Conversion::Pdf, &b"%PDF"[..]),
            (Conversion::Html, &b"<!DOCTYPE html>"[..]),
            (Conversion::Docx, &b"PK"[..]),
        ] {
            let spec = JobSpec {
                task: Task::Convert,
                media: Media::Document,
                input: "input.md".into(),
                output: format!("output.{}", to.key()),
                preview: None,
                to: Some(to),
                pages: None,
            };
            tools
                .convert(&spec, dir, &|_| {})
                .unwrap_or_else(|e| panic!("{to:?} : {e}"));
            let out = fs::read(dir.join(&spec.output)).unwrap();
            assert!(out.starts_with(magic), "{to:?}");
            if matches!(to, Conversion::Html) {
                let html = String::from_utf8_lossy(&out);
                assert!(html.contains(r#"href="https://dashu.dev/nue_a""#), "{html}");
            }
        }
        // Le PDF d'une note (bouton « Télécharger ») : le même document,
        // sous un en-tête YAML qui porte un titre plein de ponctuation, avec
        // les deux options (texte à 125 %, titres gardés avec leur texte).
        let note = crate::notes::export::pdf_source(
            "*Brouillon* d'été : TCP/IP #1 (v2) $5 @moi",
            include_str!("../../tests/fixtures/document.md"),
            "17 novembre 2026",
            crate::notes::export::PdfOptions {
                zoom: 125,
                keep_headings: true,
            },
        );
        fs::write(dir.join("note.md"), note).unwrap();
        let spec = JobSpec {
            task: Task::Convert,
            media: Media::Document,
            input: "note.md".into(),
            output: "note.pdf".into(),
            preview: None,
            to: Some(Conversion::Pdf),
            pages: None,
        };
        tools
            .convert(&spec, dir, &|_| {})
            .unwrap_or_else(|e| panic!("note : {e}"));
        assert!(fs::read(dir.join("note.pdf")).unwrap().starts_with(b"%PDF"));

        // Word avec un document de référence (export Word d'un audit de
        // 1Life) : celui de pandoc par défaut, posé dans le dossier de la
        // tâche. `--sandbox` doit l'accepter (SPEC, « 1Life — Audit en Word »).
        let default_reference = Command::new("pandoc")
            .args(["--print-default-data-file", "reference.docx"])
            .output()
            .unwrap();
        assert!(default_reference.status.success());
        assert!(default_reference.stdout.starts_with(b"PK"));
        fs::write(
            dir.join(super::super::REFERENCE_DOCX),
            &default_reference.stdout,
        )
        .unwrap();
        let spec = JobSpec {
            task: Task::Convert,
            media: Media::Document,
            input: "input.md".into(),
            output: "audit.docx".into(),
            preview: None,
            to: Some(Conversion::Docx),
            pages: None,
        };
        tools
            .convert(&spec, dir, &|_| {})
            .unwrap_or_else(|e| panic!("Word avec référence : {e}"));
        assert!(fs::read(dir.join("audit.docx")).unwrap().starts_with(b"PK"));

        // La CI garde les PDF pour qu'on puisse regarder la mise en page.
        if let Ok(keep) = std::env::var("DOCUMENT_PDF") {
            fs::copy(dir.join("output.pdf"), &keep).unwrap();
            let note = Path::new(&keep).with_file_name("note.pdf");
            fs::copy(dir.join("note.pdf"), note).unwrap();
        }
        fs::remove_dir_all(dir).unwrap();
    }

    /// Les photos d'une note, dans le même bac à sable que
    /// `documents_dans_le_bac_a_sable` : dans le texte, avec une légende et
    /// dans un tableau, en PDF et en Word. Le filtre `images.lua` les prend
    /// dans le dossier de la tâche (essayé le 23 décembre 2026 avec pandoc
    /// 3.1.11.1 : écrites en `data:`, `--sandbox` les refuse).
    #[test]
    #[ignore = "pandoc, Typst et le bac à sable systemd : étape de la CI"]
    fn photos_dans_le_bac_a_sable() {
        let photo = include_bytes!("../../tests/fixtures/photo.jpg");
        let convertir = |nom: &str,
                         markdown: &str,
                         to: Conversion,
                         photos: &[(String, &[u8])]|
         -> Result<Vec<u8>, String> {
            let dir = Path::new("/srv/dashu/tmp/jobs").join(nom);
            fs::create_dir_all(&dir).unwrap();
            for (nom, contenu) in photos {
                fs::write(dir.join(nom), contenu).unwrap();
            }
            fs::write(dir.join("input.md"), markdown).unwrap();
            let spec = JobSpec {
                task: Task::Convert,
                media: Media::Document,
                input: "input.md".into(),
                output: format!("output.{}", to.key()),
                preview: None,
                to: Some(to),
                pages: None,
            };
            let fini = Tools { zscale: false }
                .convert(&spec, &dir, &|_| {})
                .map(|()| fs::read(dir.join(&spec.output)).unwrap());
            fs::remove_dir_all(&dir).unwrap();
            fini
        };
        // Les images du document. PDF : ses objets image (une photo montrée
        // trois fois n'en fait qu'un). Word : ses fichiers, nommés en clair
        // deux fois dans le zip (devant chacun, puis au sommaire).
        let images =
            |document: &Result<Vec<u8>, String>, to: Conversion| -> Result<usize, String> {
                let contenu = document.as_ref().map_err(String::clone)?;
                let nombre = |marque: &[u8]| {
                    contenu
                        .windows(marque.len())
                        .filter(|w| *w == marque)
                        .count()
                };
                Ok(match to {
                    Conversion::Pdf => nombre(b"/Subtype /Image") + nombre(b"/Subtype/Image"),
                    _ => nombre(b"word/media/") / 2,
                })
            };

        let une = [("photo-a-01".to_string(), &photo[..])];
        let cas = [
            ("dans le texte", "Avant ![Photo](photo-a-01) après.\n"),
            ("avec légende", "![Photo](photo-a-01)\\\n*Le tableau*\n"),
            (
                "dans un tableau",
                "| a |\n| --- |\n| ![Photo](photo-a-01) |\n",
            ),
        ];
        let formats = [Conversion::Pdf, Conversion::Docx];
        let mut verdict = String::new();
        let mut tout = true;
        for (nom, note) in cas {
            for to in formats {
                let fini = images(&convertir("photos-1", note, to, &une), to);
                tout &= fini == Ok(1);
                verdict.push_str(&format!("\nphoto {nom}, {to:?} : {fini:?} image(s)"));
            }
        }
        println!("{verdict}");
        assert!(tout, "{verdict}");

        // Une note ne désigne que les photos posées par dashu : ni un autre
        // fichier du dossier ou du serveur, ni un autre site, ni une image
        // qu'elle écrit elle-même. La sienne, abîmée, garde son texte aussi.
        let hostile = "![a](input.md) ![b](/etc/passwd) ![c](../photos-1/photo-a-01) \
                       ![d](photo-a-01/../input.md) ![e](./photo-a-02) ![f](photo-a-03) \
                       ![g](https://dashu.dev/logo.png) ![h](file:///etc/hostname) \
                       ![i](data:image/png;base64,AAAA) ![j](photo-a-01)\n";
        let posees = [
            ("photo-a-01".to_string(), &b"<svg onload=x>"[..]),
            ("photo-a-02".to_string(), &photo[..]),
        ];
        // Du Typst brut, qui lirait un fichier absent, ferait échouer le PDF.
        let brut = "```{=typst}\n#read(\"/etc/passwd\")\n```\n";
        assert!(convertir("photos-3", brut, Conversion::Pdf, &[]).is_ok());
        // Ni par la largeur d'une photo, ni par la langue de l'en-tête.
        let largeur = "![p](photo-a-01){width='1cm)[#read(\"absent.txt\")] #box(width: 1cm'}\n";
        let langue = "---\nlang: 'fr\"); x'\n---\n\n![p](photo-a-01)\n";
        let region = "---\nregion: 'FR\"); x'\n---\n\n![p](photo-a-01)\n";
        for (nom, note) in [("largeur", largeur), ("langue", langue), ("région", region)] {
            for to in formats {
                let fini = images(&convertir("photos-3", note, to, &une), to);
                assert_eq!(fini, Ok(1), "{nom}, {to:?}");
            }
        }
        for to in formats {
            let fini = images(&convertir("photos-3", hostile, to, &posees), to);
            assert_eq!(fini, Ok(0), "{to:?}");
        }

        // Le plus lourd qu'une note puisse donner : 20 photos de 12 Mpx.
        let grande = std::env::temp_dir().join("grande.jpg");
        let motif = RgbImage::from_fn(4000, 3000, |x, y| {
            Rgb([(x ^ y) as u8, (x / 7) as u8, (y / 5) as u8])
        });
        save_jpeg(DynamicImage::ImageRgb8(motif), &grande, JPEG_QUALITY).unwrap();
        let grande = fs::read(grande).unwrap();
        let photos: Vec<(String, &[u8])> = (1..=20)
            .map(|n| (format!("photo-a-{n:02}"), &grande[..]))
            .collect();
        let mut note = String::new();
        for (nom, _) in &photos {
            note.push_str(&format!("![Photo]({nom})\n\n"));
        }
        for to in [Conversion::Pdf, Conversion::Docx] {
            let debut = Instant::now();
            let fini = images(&convertir("photos-4", &note, to, &photos), to);
            let duree = debut.elapsed();
            println!("20 photos de 12 Mpx, {to:?} : {fini:?} en {duree:?} (sans optimisation)");
            assert!(
                fini.as_ref().is_ok_and(|n| *n > 0) && duree < Duration::from_secs(90),
                "{to:?} : {fini:?}, {duree:?}"
            );
        }
    }

    /// Le lieu où la photo a été prise ne part ni dans le Word ni dans le PDF :
    /// l'image réécrite n'a plus de métadonnées, et elle est droite.
    #[test]
    fn photo_sans_position_et_droite() {
        let photo = include_bytes!("../../tests/fixtures/photo.jpg");
        // Exif petit-boutiste : orientation 6, puis un IFD GPS et sa latitude.
        let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x02\0".to_vec();
        exif.extend(b"\x12\x01\x03\0\x01\0\0\0\x06\0\0\0");
        exif.extend(b"\x25\x88\x04\0\x01\0\0\0\x26\0\0\0\0\0\0\0");
        exif.extend(b"LATITUDE-SECRETE");
        let mut avec = photo[..2].to_vec();
        avec.extend([0xff, 0xe1, 0, exif.len() as u8 + 2]);
        avec.extend(&exif);
        avec.extend(&photo[2..]);
        let path = std::env::temp_dir().join(format!("dashu-gps-{}.jpg", std::process::id()));
        fs::write(&path, &avec).unwrap();
        let sortie = path.with_extension("propre");
        photo_reduite(&path, &sortie, PHOTO_MAX_DECODEE).unwrap();
        let propre = fs::read(&sortie).unwrap();
        fs::remove_file(path).unwrap();
        fs::remove_file(sortie).unwrap();
        let contient = |mot: &[u8]| propre.windows(mot.len()).any(|w| w == mot);
        assert!(!contient(b"Exif") && !contient(b"SECRETE"));
        // 64 × 48, tournée d'un quart de tour.
        let image = image::load_from_memory(&propre).unwrap();
        assert_eq!((image.width(), image.height()), (48, 64));
    }

    #[test]
    fn photos_reduites_et_posees() {
        let dir = std::env::temp_dir().join(format!("dashu-photos-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let large = DynamicImage::ImageRgba8(image::RgbaImage::new(2400, 300));
        save_as(large, &dir.join("large.webp"), Conversion::Webp).unwrap();
        fs::rename(dir.join("large.webp"), dir.join("photo-a-01")).unwrap();
        fs::write(
            dir.join("photo-a-02"),
            include_bytes!("../../tests/fixtures/photo.jpg"),
        )
        .unwrap();
        fs::write(dir.join("photo-a-03"), b"<svg onload=x>").unwrap();
        poser_photos(&dir).unwrap();
        // Le WebP est devenu un JPEG de 2 000 px ; l'illisible n'en a pas.
        let large =
            image::load_from_memory(&fs::read(dir.join("photo-a-01.jpg")).unwrap()).unwrap();
        assert_eq!((large.width(), large.height()), (2000, 250));
        assert!(!dir.join("photo-a-03.jpg").exists());
        // Densité JFIF, en points par pouce : 2 000 px sur 6,3 pouces, 64 px à 72.
        let dpi = |nom: &str| {
            let jpeg = fs::read(dir.join(nom)).unwrap();
            assert_eq!(&jpeg[6..11], b"JFIF\0");
            (jpeg[13], u16::from_be_bytes([jpeg[14], jpeg[15]]))
        };
        assert_eq!(dpi("photo-a-01.jpg"), (1, 318));
        assert_eq!(dpi("photo-a-02.jpg"), (1, 72));

        // La taille décodée (64 × 48 × 3) est bornée avant le décodage.
        let photo = dir.join("photo-a-02");
        let sortie = dir.join("bornee");
        assert!(photo_reduite(&photo, &sortie, 9215).is_err() && !sortie.exists());
        assert!(photo_reduite(&photo, &sortie, 9216).is_ok() && sortie.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn fin_d_un_outil_vue_aussitot() {
        let outil = |script: &str, limite: u64| {
            let mut cmd = Command::new("sh");
            cmd.args(["-c", script]);
            let (depart, mut lignes) = (Instant::now(), Vec::new());
            let fin = run_command(cmd, Duration::from_millis(limite), |l| {
                lignes.push(l.to_string())
            });
            (fin, lignes, depart.elapsed())
        };
        // Le plus rapide de cinq : une machine chargée peut en ralentir un.
        let rapide = (0..5).map(|_| {
            let (fin, lignes, duree) = outil("echo 1; echo 2", 5000);
            assert!(fin.is_ok() && lignes == ["1", "2"], "{fin:?} {lignes:?}");
            duree
        });
        assert!(rapide.min().unwrap() < Duration::from_millis(150));

        // Sortie fermée, outil encore en marche : son vrai code est attendu…
        let (fin, _, duree) = outil("exec >&-; sleep 0.3; echo raison >&2; exit 3", 5000);
        assert!(
            matches!(&fin, Err(ToolError::Failed(d)) if d == "raison"),
            "{fin:?}"
        );
        assert!(duree >= Duration::from_millis(300));
        // … et sa limite de temps tient toujours.
        let (fin, _, duree) = outil("exec >&-; exec sleep 30", 300);
        assert!(matches!(fin, Err(ToolError::Timeout)), "{fin:?}");
        assert!(duree < Duration::from_secs(10));
    }

    #[test]
    fn reduction_identique_a_la_crate() {
        // Paysage, portrait, presque la même taille, et une bande très fine.
        for (w, h, side) in [
            (400, 300, 256),
            (301, 977, 160),
            (257, 200, 256),
            (900, 2, 100),
        ] {
            // Un peu de tout : dégradés, contours nets (rebonds du filtre), grain.
            let photo = RgbImage::from_fn(w, h, |x, y| {
                let grain = (x * 7919 + y * 104_729) % 97;
                let damier = if (x / 9 + y / 9) % 2 == 0 { 255 } else { 0 };
                Rgb([(x % 256) as u8, damier, (y + grain) as u8])
            });
            let attendu =
                DynamicImage::ImageRgb8(photo.clone()).resize(side, side, FilterType::Lanczos3);
            let obtenu = fit(DynamicImage::ImageRgb8(photo), side);
            assert_eq!(
                (obtenu.width(), obtenu.height()),
                (attendu.width(), attendu.height())
            );
            assert!(
                obtenu.as_bytes() == attendu.as_bytes(),
                "{w}x{h} vers {side}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn page_de_pdf_immense_arretee() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("dashu-immense-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // Un faux `gs` : un octet à la position donnée par le « PDF » (fichier creux, rien sur le disque).
        let gs = dir.join("gs");
        let script = "#!/bin/sh\nfor a; do case $a in -sOutputFile=*) page=${a#*=};; esac; done\n\
                      exec dd if=/dev/zero of=\"$page\" bs=1 count=1 seek=\"$(cat \"$a\")\" 2>/dev/null\n";
        fs::write(&gs, script).unwrap();
        fs::set_permissions(&gs, fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
        let (pdf, page) = (dir.join("a.pdf"), dir.join("page.ppm"));
        let rendre = |octets: u64| {
            fs::write(&pdf, octets.to_string()).unwrap();
            let mut cmd = first_page_command(&pdf, &page);
            cmd.env("PATH", &path);
            run_tool(cmd, Duration::from_secs(20), |_| {})
        };
        // La plus grande image acceptée, et son en-tête.
        assert_eq!(rendre((512 << 20) + 100), Ok(()));
        assert!(rendre(600 << 20).is_err());
        assert!(fs::metadata(&page).unwrap().len() <= 513 << 20);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn page_en_ppm_relue() {
        let dir = std::env::temp_dir().join(format!("dashu-page-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let page = dir.join("page.ppm");
        // Comme Ghostscript l'écrit, commentaire compris.
        let entete = b"P6\n# Image generated by GPL Ghostscript (device=ppmraw)\n2 1\n255\n";
        fs::write(&page, [&entete[..], &[255, 0, 0, 1, 2, 3]].concat()).unwrap();
        let image = load_image(&page).unwrap();
        assert_eq!((image.width(), image.height()), (2, 1));
        assert_eq!(image.to_rgb8().into_raw(), [255, 0, 0, 1, 2, 3]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn image_illisible() {
        let dir = std::env::temp_dir().join(format!("dashu-illisible-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let input = dir.join("faux.jpg");
        fs::write(&input, b"pas une image").unwrap();
        let error = compress_image(&input, &dir.join("sortie.jpg")).unwrap_err();
        assert_eq!(error, "Image illisible.");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tache_reprise_apres_coupure() {
        let jobs = std::env::temp_dir().join(format!("dashu-reprise-{}", std::process::id()));
        let dir = jobs.join("7");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("job.json"), "{}").unwrap();
        fs::write(dir.join("started"), "").unwrap();
        fs::write(dir.join("progress"), "40").unwrap();
        assert!(ready_jobs(&jobs).is_empty());

        recover(&jobs);
        assert_eq!(ready_jobs(&jobs), vec![dir.clone()]);
        assert!(claim(&dir));
        assert!(!claim(&dir), "une tâche ne se prend qu'une fois");
        let _ = fs::remove_dir_all(&jobs);
    }

    #[test]
    fn pdf_d_une_note_en_premier() {
        let jobs = std::env::temp_dir().join(format!("dashu-priorite-{}", std::process::id()));
        let export = super::super::EXPORT_BASE + 12;
        let dirs: Vec<PathBuf> = ["3", "12", &export.to_string(), "40"]
            .iter()
            .map(|name| jobs.join(name))
            .collect();
        for dir in &dirs {
            fs::create_dir_all(dir).unwrap();
            fs::write(dir.join("job.json"), "{}").unwrap();
        }
        // Le PDF attendu passe devant ; les autres gardent leur ordre.
        assert_eq!(
            ready_jobs(&jobs),
            vec![
                dirs[2].clone(),
                dirs[0].clone(),
                dirs[1].clone(),
                dirs[3].clone()
            ]
        );
        let _ = fs::remove_dir_all(&jobs);
    }
}
