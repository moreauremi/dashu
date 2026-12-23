//! Télécharger une note, en Markdown ou en PDF (bouton « Télécharger » de
//! l'éditeur).
//!
//! * Markdown : le texte tel qu'il est enregistré, sous son titre en titre de
//!   niveau 1, comme l'export de Notion. dashu le sert lui-même.
//! * PDF : la note passe par le service de conversion, comme un fichier `.md`
//!   converti « En PDF » (pandoc et Typst, mise en page façon Notion). dashu
//!   attend le résultat et l'envoie aussitôt, sans le ranger dans les fichiers
//!   de l'espace (voir [`crate::tools::export_pdf`]). Deux options :
//!   la taille du texte (zoom de 80 à 150 %) et les titres gardés avec leur
//!   texte (un titre qui serait coupé de son paragraphe en bas d'une page
//!   passe en haut de la suivante, voir `src/tools/pdf/gabarit.typst`).
//!
//! Dans le PDF et le Word, les images de la note sont copiées à côté du
//! Markdown ; le service de conversion les réduit, et le filtre
//! `src/tools/pdf/images.lua` les place dans le document. pandoc garde son bac
//! à sable, et ne lit rien d'autre. Voir [`avec_photos`].
//!
//! On télécharge la version enregistrée : la page envoie d'abord les
//! modifications en attente (`frontend/js/app.js`, « Télécharger une note »).

use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use chrono::Datelike;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use serde::Deserialize;
use tokio::sync::Semaphore;

use crate::AppState;
use crate::auth::session::Ctx;
use crate::files;
use crate::time;
use crate::tools;
use crate::web::{AppError, AppResult};

/// Longueur gardée du titre dans le nom du fichier téléchargé.
const NAME_MAX_CHARS: usize = 120;

/// Images d'une note placées dans son PDF ou son Word. Au-delà, leur texte.
const PHOTOS_MAX: usize = 20;
const PHOTO_MAX_OCTETS: i64 = 5 * 1024 * 1024;
const PHOTOS_MAX_OCTETS: i64 = 25 * 1024 * 1024;

/// Un seul document avec photos à la fois, pour tout le serveur : une
/// personne qui clique six fois n'occupe pas le service de conversion.
static EXPORT_AVEC_PHOTOS: Semaphore = Semaphore::const_new(1);
/// Attente de cette place ; au-delà, la note sort sans ses photos.
const PLACE_ATTENTE: Duration = Duration::from_secs(20);
/// Durée d'un document avec photos. Avec l'attente de la place, il reste du
/// temps pour refaire la note sans elles : Cloudflare coupe à 100 secondes.
const PHOTOS_TOTAL: Duration = Duration::from_secs(45);

/// Tailles du texte proposées pour le PDF, en pourcentage. Le serveur
/// refuse toute autre valeur : elle part telle quelle dans le gabarit Typst.
pub const ZOOMS: [u16; 6] = [80, 90, 100, 110, 125, 150];

/// Options du PDF, telles qu'envoyées par le formulaire de l'éditeur.
#[derive(Deserialize)]
pub struct PdfQuery {
    /// Taille du texte, une valeur de [`ZOOMS`] ; 100 sans précision.
    zoom: Option<u16>,
    /// Case « Garder les titres avec leur texte » : présente si cochée.
    titres: Option<String>,
}

/// Options du PDF, vérifiées.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PdfOptions {
    /// Taille du texte, en pourcentage (une valeur de [`ZOOMS`]).
    pub zoom: u16,
    /// Un titre ne reste pas seul en bas d'une page.
    pub keep_headings: bool,
}

impl Default for PdfOptions {
    fn default() -> Self {
        Self {
            zoom: 100,
            keep_headings: false,
        }
    }
}

impl PdfQuery {
    fn check(self) -> AppResult<PdfOptions> {
        let zoom = self.zoom.unwrap_or(100);
        if !ZOOMS.contains(&zoom) {
            return Err(AppError::BadRequest(
                "Taille du texte inconnue : choisis-en une dans la liste.".into(),
            ));
        }
        Ok(PdfOptions {
            zoom,
            keep_headings: self.titres.is_some(),
        })
    }
}

struct Note {
    title: String,
    body_md: String,
    updated_at: i64,
}

/// Une note d'un espace de l'utilisateur, ou 404.
async fn load(state: &AppState, user_id: i64, id: i64) -> AppResult<Note> {
    let note = sqlx::query!(
        "SELECT title, body_md, updated_at FROM notes
         WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
        id,
        user_id
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or(AppError::NotFound)?;
    let cle = super::cle::cle();
    Ok(Note {
        title: cle.titre(id, &note.title)?,
        body_md: cle.texte(id, &note.body_md)?,
        updated_at: note.updated_at,
    })
}

/// `GET /notes/{id}/download.md`
pub async fn markdown(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    markdown_download(&state, ctx.user.id, id).await
}

/// La note en Markdown, en téléchargement (aussi pour l'API).
pub(crate) async fn markdown_download(state: &AppState, user: i64, id: i64) -> AppResult<Response> {
    let note = load(state, user, id).await?;
    Ok(download(
        markdown_file(&note.title, &note.body_md).into_bytes(),
        "text/markdown; charset=utf-8",
        &file_name(&note.title, "md"),
    ))
}

/// `GET /notes/{id}/download.pdf?zoom=125&titres=1`. Sans service de
/// conversion (`WORK_DIR` absent), la page n'existe pas et l'éditeur ne
/// propose que le Markdown.
pub async fn pdf(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<PdfQuery>,
) -> AppResult<Response> {
    pdf_download(&state, ctx.user.id, id, query).await
}

/// La note en PDF, par le service de conversion (aussi pour l'API).
pub(crate) async fn pdf_download(
    state: &AppState,
    user: i64,
    id: i64,
    query: PdfQuery,
) -> AppResult<Response> {
    if state.config.work_dir.is_none() {
        return Err(AppError::NotFound);
    }
    let options = query.check()?;
    let note = load(state, user, id).await?;
    let date = time::paris_date(note.updated_at);
    let modifiee = format!("{} {}", time::day_month(date), date.year());
    let bytes = exporter(
        state,
        user,
        &note.body_md,
        |corps| pdf_source(&note.title, corps, &modifiee, options),
        tools::Conversion::Pdf,
        None,
        true,
    )
    .await?;
    Ok(download(
        bytes,
        "application/pdf",
        &file_name(&note.title, "pdf"),
    ))
}

/// Type d'un fichier Word.
pub const DOCX_MIME: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document";

/// La note en Word, par le service de conversion (1Life › Audit, « Exporter
/// en Word ») : le texte seul, puisque le document d'audit porte déjà son
/// titre, et le document de référence Word s'il y en a un.
pub(crate) async fn docx_download(
    state: &AppState,
    user: i64,
    id: i64,
    reference: Option<Vec<u8>>,
) -> AppResult<Response> {
    let note = load(state, user, id).await?;
    let bytes = exporter(
        state,
        user,
        &note.body_md,
        |corps| format!("{}\n", corps.trim_end_matches('\n')),
        tools::Conversion::Docx,
        reference,
        false, // l'audit part chez un client
    )
    .await?;
    Ok(download(bytes, DOCX_MIME, &file_name(&note.title, "docx")))
}

/// `GET /notes/{id}/download.docx` : la note en Word, avec son titre (feuille
/// « … » du téléphone). Comme le PDF, seulement avec le service de conversion.
pub async fn docx(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    if state.config.work_dir.is_none() {
        return Err(AppError::NotFound);
    }
    let note = load(&state, ctx.user.id, id).await?;
    // Le même texte que le .md : « # Titre » sans caractère de contrôle, puis la note.
    let bytes = exporter(
        &state,
        ctx.user.id,
        &note.body_md,
        |corps| markdown_file(&note.title, corps),
        tools::Conversion::Docx,
        None,
        true,
    )
    .await?;
    Ok(download(bytes, DOCX_MIME, &file_name(&note.title, "docx")))
}

/// En tête d'un document sorti sans ses photos : la page ne sait rien du
/// fichier qu'elle télécharge, seul le document peut le dire.
const SANS_PHOTOS: &str = "Les photos de cette note n'ont pas pu être ajoutées. \
                           Télécharge-la de nouveau dans un moment.";

/// Le document de la note, avec ses photos ; sans elles si la conversion
/// échoue ou dure trop : le texte, lui, sort toujours. `prevenir` : il dit
/// alors [`SANS_PHOTOS`] ; sinon, seul le journal du serveur le sait.
async fn exporter(
    state: &AppState,
    user: i64,
    corps: &str,
    source: impl Fn(&str) -> String,
    to: tools::Conversion,
    reference: Option<Vec<u8>>,
    prevenir: bool,
) -> AppResult<Vec<u8>> {
    let mut texte = source(corps);
    if let Some(AvecPhotos { markdown, photos }) = avec_photos(state, user, corps).await? {
        match tokio::time::timeout(PLACE_ATTENTE, EXPORT_AVEC_PHOTOS.acquire()).await {
            Ok(_place) => {
                let markdown = source(&markdown);
                let reference = reference.clone();
                match tools::export_avec_photos(
                    state,
                    markdown,
                    to,
                    reference,
                    photos,
                    PHOTOS_TOTAL,
                )
                .await
                {
                    Ok(Ok(document)) => return Ok(document),
                    // Service arrêté : il ne ferait pas mieux sans les photos.
                    Ok(Err(raison @ tools::NoResult::NotStarted)) => {
                        return Err(tools::document_refuse(to, raison));
                    }
                    Ok(Err(raison)) => tracing::warn!(?raison, "note refaite sans ses photos"),
                    Err(error) => tracing::warn!(?error, "note refaite sans ses photos"),
                }
            }
            Err(_) => tracing::warn!("place occupée : note faite sans ses photos"),
        }
        if prevenir {
            texte = source(&format!("*{SANS_PHOTOS}*\n\n{corps}"));
        }
    }
    tools::export_document(state, texte, to, reference).await
}

/// Une image de la note : où elle est écrite, le fichier de Survol, sa légende.
struct Citee {
    place: Range<usize>,
    adresse: Range<usize>,
    fichier: i64,
    legende: String,
    dans_un_tableau: bool,
}

/// `/files/12/raw`, suivi ou non de la taille que l'éditeur ajoute
/// (`#1600x1200`). Rien d'autre : jamais un autre site.
fn fichier_cite(adresse: &str) -> Option<i64> {
    let chemin = adresse.split('#').next()?;
    let id = chemin.strip_prefix("/files/")?.strip_suffix("/raw")?;
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    id.parse().ok()
}

fn images_citees(markdown: &str) -> Vec<Citee> {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
    let mut citees = Vec::new();
    let mut dans_un_tableau = false;
    for (event, place) in Parser::new_ext(markdown, options).into_offset_iter() {
        match event {
            Event::Start(Tag::Table(_)) => dans_un_tableau = true,
            Event::End(TagEnd::Table) => dans_un_tableau = false,
            Event::Start(Tag::Image {
                dest_url, title, ..
            }) => {
                let Some(fichier) = fichier_cite(&dest_url) else {
                    continue;
                };
                // L'adresse telle qu'elle est écrite ; une image par référence garde son texte.
                let Some(avant) = markdown[place.clone()].find(&format!("]({dest_url}")) else {
                    continue;
                };
                let debut = place.start + avant + 2;
                citees.push(Citee {
                    adresse: debut..debut + dest_url.len(),
                    place,
                    fichier,
                    legende: title.to_string(),
                    dans_un_tableau,
                });
            }
            _ => {}
        }
    }
    citees
}

/// Une note et ses photos, pour le service de conversion.
struct AvecPhotos {
    markdown: String,
    /// Nom écrit dans le Markdown, et fichier à copier.
    photos: Vec<(String, PathBuf)>,
}

/// Le texte de la note, l'adresse de ses images remplacée par un nom de
/// fichier et leur légende dessous ; `None` s'il n'y en a aucune à montrer.
/// Une image garde son texte si `user` n'a pas accès au fichier, s'il est à la
/// corbeille, trop lourd, ou au-delà des bornes. Le service de conversion lit
/// et réduit les images (`tools::worker`) : dashu n'en décode aucune.
async fn avec_photos(state: &AppState, user: i64, markdown: &str) -> AppResult<Option<AvecPhotos>> {
    let Some(files) = state.config.files.as_ref() else {
        return Ok(None);
    };
    let mut out = String::new();
    // Au hasard : une note ne peut pas nommer d'avance un de ces fichiers.
    let marque = format!("{}{:08x}", tools::PHOTO, rand::random::<u32>());
    let mut photos = Vec::new();
    let (mut fait, mut octets) = (0, 0);
    for citee in images_citees(markdown) {
        if photos.len() == PHOTOS_MAX {
            break;
        }
        // Une image dans le texte d'une autre : celle du dehors suffit.
        if citee.place.start < fait {
            continue;
        }
        let Some((cle, taille)) = trouver_photo(state, user, citee.fichier).await? else {
            continue;
        };
        let source = files::stored_path(&files.dir, &cle);
        if octets + taille > PHOTOS_MAX_OCTETS
            || !tokio::fs::try_exists(&source).await.unwrap_or(false)
        {
            continue;
        }
        octets += taille;
        let nom = format!("{marque}-{:02}", photos.len() + 1);
        out.push_str(&markdown[fait..citee.adresse.start]);
        out.push_str(&nom);
        out.push_str(&markdown[citee.adresse.end..citee.place.end]);
        photos.push((nom, source));
        let legende = citee.legende.replace(['\r', '\n'], " ");
        if !legende.trim().is_empty() {
            // Une cellule de tableau tient sur une ligne.
            out.push_str(if citee.dans_un_tableau { " " } else { "\\\n" });
            out.push_str(&format!("*{}*", md_text(legende.trim())));
        }
        fait = citee.place.end;
    }
    if photos.is_empty() {
        return Ok(None);
    }
    out.push_str(&markdown[fait..]);
    Ok(Some(AvecPhotos {
        markdown: out,
        photos,
    }))
}

/// Où est une image et combien elle pèse, avec le contrôle de
/// `GET /files/{id}/raw`.
async fn trouver_photo(state: &AppState, user: i64, id: i64) -> AppResult<Option<(String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT storage_key, size FROM files WHERE id = ? AND expires_at IS NULL
           AND mime LIKE 'image/%' AND size <= ?
           AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
    )
    .bind(id)
    .bind(PHOTO_MAX_OCTETS)
    .bind(user)
    .fetch_optional(&state.db)
    .await?)
}

/// Réponse de téléchargement : jamais affichée comme une page (même en-têtes
/// qu'un fichier téléchargé, voir `files::attachment_response`).
pub(crate) fn download(bytes: Vec<u8>, mime: &'static str, name: &str) -> Response {
    let mut response = bytes.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    headers.insert(header::CONTENT_DISPOSITION, files::attachment(name));
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(files::FILE_CSP),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    response
}

/// Titre sans caractère de contrôle (un titre se tape sur une ligne, mais
/// rien n'empêche d'en envoyer un autre).
fn clean_title(title: &str) -> String {
    title.chars().filter(|c| !c.is_control()).collect()
}

/// Nom du fichier téléchargé : le titre de la note (« Sans titre » s'il est
/// vide), sans barre oblique (elle couperait le nom) ni point au début (un
/// fichier caché), puis l'extension.
pub fn file_name(title: &str, ext: &str) -> String {
    let base: String = clean_title(title)
        .chars()
        .map(|c| if matches!(c, '/' | '\\') { '-' } else { c })
        .take(NAME_MAX_CHARS)
        .collect();
    let base = base.trim().trim_start_matches('.').trim_start();
    let base = if base.is_empty() { "Sans titre" } else { base };
    format!("{base}.{ext}")
}

/// Contenu du fichier `.md` : le titre en `# Titre`, une ligne vide, puis le
/// texte de la note tel qu'il est enregistré. Finit par un retour à la ligne.
pub fn markdown_file(title: &str, body: &str) -> String {
    let title = clean_title(title);
    let title = title.trim();
    let mut out = String::with_capacity(title.len() + body.len() + 4);
    if !title.is_empty() {
        out.push_str("# ");
        out.push_str(title);
        out.push_str("\n\n");
    }
    out.push_str(body);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// Markdown confié au service de conversion pour le PDF : un en-tête YAML,
/// lu par le gabarit (`src/tools/pdf/gabarit.typst`) et le filtre
/// (`images.lua`), puis le texte de la note. L'en-tête porte le titre et la
/// date de modification (en haut de la première page), le zoom s'il n'est
/// pas de 100 % (« 1.25 » : un nombre écrit par le serveur, jamais un texte
/// reçu) et `garder-titres`. Sans rien de tout cela, pas d'en-tête.
pub fn pdf_source(title: &str, body: &str, modified: &str, options: PdfOptions) -> String {
    let title = clean_title(title);
    let title = title.trim();
    let mut fields = String::new();
    if !title.is_empty() {
        fields.push_str(&format!("title: {}\n", yaml_text(title)));
        fields.push_str(&format!(
            "date: {}\n",
            yaml_text(&format!("Modifiée le {modified}"))
        ));
    }
    if options.zoom != 100 {
        let zoom = options.zoom;
        fields.push_str(&format!("zoom: '{}.{:02}'\n", zoom / 100, zoom % 100));
    }
    if options.keep_headings {
        fields.push_str("garder-titres: true\n");
    }
    let mut out = String::new();
    if !fields.is_empty() {
        out.push_str("---\n");
        out.push_str(&fields);
        out.push_str("---\n\n");
    }
    out.push_str(body);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// Un texte libre multi-lignes pour un document Markdown (journal d'alternance) :
/// chaque signe que Markdown ou pandoc interprète est précédé
/// d'une barre oblique inverse, les retours à la ligne restent des retours à la
/// ligne (`\` en fin de ligne) et les paragraphes restent séparés. Un bloc
/// ```` ```{=typst} ```` ressort donc en texte, jamais en bloc brut confié à
/// Typst. Les apostrophes, points et virgules restent lisibles tels quels,
/// sauf le point d'un début de ligne numéroté (« 1. », une liste).
pub(crate) fn md_text(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let mut out = String::with_capacity(text.len() * 2);
    let lines: Vec<&str> = text.split('\n').collect();
    for (i, line) in lines.iter().enumerate() {
        let digits = line.chars().take_while(char::is_ascii_digit).count();
        for (n, c) in line.chars().filter(|c| !c.is_control()).enumerate() {
            let special = "\\`*_{}[]()<>#+-!|~^$@&=".contains(c)
                || (c == '.' && digits > 0 && n == digits)
                || (c == ':' && n == 0);
            if special {
                out.push('\\');
            }
            out.push(c);
        }
        match lines.get(i + 1) {
            // Retour à la ligne dans un paragraphe : saut de ligne forcé.
            Some(next) if !line.trim().is_empty() && !next.trim().is_empty() => {
                out.push_str("\\\n");
            }
            Some(_) => out.push('\n'),
            None => {}
        }
    }
    out
}

/// Un texte pour l'en-tête YAML, rendu tel quel dans le PDF. pandoc lit ces
/// valeurs comme du Markdown : chaque signe de ponctuation ASCII est donc
/// précédé d'une barre oblique inverse (un titre « *Brouillon* » reste écrit
/// avec ses étoiles). La valeur va entre apostrophes, où YAML ne transforme
/// rien, sauf l'apostrophe, doublée.
fn yaml_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2 + 2);
    out.push('\'');
    for c in text.chars().filter(|c| !c.is_control()) {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        if c == '\'' {
            out.push_str("''");
        } else {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nom_du_fichier() {
        assert_eq!(file_name("Cours de réseau", "md"), "Cours de réseau.md");
        assert_eq!(file_name("", "pdf"), "Sans titre.pdf");
        assert_eq!(file_name("   ", "pdf"), "Sans titre.pdf");
        // Une barre oblique ne coupe pas le nom ; pas de fichier caché.
        assert_eq!(file_name("TCP/IP", "md"), "TCP-IP.md");
        assert_eq!(file_name("..\\x", "md"), "-x.md");
        assert_eq!(file_name(".bashrc", "md"), "bashrc.md");
        assert_eq!(file_name("Ligne\nsuivante", "md"), "Lignesuivante.md");
        // Un long titre est coupé, l'extension reste.
        let long = file_name(&"a".repeat(300), "pdf");
        assert_eq!(long.chars().count(), NAME_MAX_CHARS + 4);
        assert!(long.ends_with(".pdf"));
    }

    #[test]
    fn fichier_markdown() {
        assert_eq!(
            markdown_file("Cours", "Texte\n\n- [ ] relire"),
            "# Cours\n\nTexte\n\n- [ ] relire\n"
        );
        assert_eq!(markdown_file("", "Texte\n"), "Texte\n");
        assert_eq!(markdown_file("Vide", ""), "# Vide\n\n");
    }

    #[test]
    fn texte_libre_echappe() {
        // Rien de ce que Markdown interprète ne passe tel quel.
        assert_eq!(md_text("| * _ \\ # ["), "\\| \\* \\_ \\\\ \\# \\[");
        // Les retours à la ligne et les paragraphes restent.
        assert_eq!(md_text("a\nb\r\n\r\nc"), "a\\\nb\n\nc");
        // Les signes ordinaires restent lisibles ; une liste numérotée est neutralisée.
        assert_eq!(md_text("l'école, 12.5 %"), "l'école, 12.5 %");
        assert_eq!(md_text("1. un"), "1\\. un");
        // Un bloc brut Typst ressort en texte.
        let piege = md_text("```{=typst}\n#read(\"/etc/passwd\")\n```");
        assert!(!piege.contains("```") && !piege.contains("{="), "{piege}");
        assert!(piege.contains("\\`\\`\\`\\{\\=typst\\}"), "{piege}");
        for special in ['#', '(', ')'] {
            for (i, c) in piege.char_indices().filter(|(_, c)| *c == special) {
                assert_eq!(piege.as_bytes()[i - 1], b'\\', "{c} nu dans {piege}");
            }
        }
    }

    #[test]
    fn images_d_une_note() {
        for (adresse, attendu) in [
            ("/files/12/raw", Some(12)),
            ("/files/12/raw#1600x1200", Some(12)),
            ("/files/12", None),
            ("/files/12/raw/../../3/raw", None),
            ("/files/-1/raw", None),
            ("/files//raw", None),
            ("/files/99999999999999999999/raw", None),
            ("https://ailleurs.test/files/12/raw", None),
            ("//ailleurs.test/files/12/raw", None),
            ("data:image/png;base64,AAAA", None),
        ] {
            assert_eq!(fichier_cite(adresse), attendu, "{adresse}");
        }
        let md = "![a](/files/1/raw#4x3 \"Le ](/files/1/raw tableau\") et `![b](/files/2/raw)`\n\n\
                  ![c][r]\n\n| x |\n| --- |\n| ![d](/files/4/raw) |\n\n[r]: /files/3/raw\n";
        let citees = images_citees(md);
        let vues: Vec<_> = citees
            .iter()
            .map(|c| (c.fichier, &md[c.adresse.clone()], c.dans_un_tableau))
            .collect();
        assert_eq!(
            vues,
            [(1, "/files/1/raw#4x3", false), (4, "/files/4/raw", true)]
        );
        assert_eq!(citees[0].legende, "Le ](/files/1/raw tableau");
        assert!(md[citees[0].place.clone()].ends_with("tableau\")"));
    }

    #[test]
    fn source_du_pdf() {
        let simple = PdfOptions::default();
        let source = pdf_source("Cours", "# Partie 1\n", "17 novembre 2026", simple);
        assert_eq!(
            source,
            "---\ntitle: 'Cours'\ndate: 'Modifiée le 17 novembre 2026'\n---\n\n# Partie 1\n"
        );
        // Sans titre ni option : pas d'en-tête du tout.
        assert_eq!(pdf_source("", "Texte", "1 janvier 2026", simple), "Texte\n");

        // Le zoom, écrit par le serveur, et les titres gardés.
        let options = |zoom, keep_headings| PdfOptions {
            zoom,
            keep_headings,
        };
        assert_eq!(
            pdf_source("", "Texte", "", options(125, true)),
            "---\nzoom: '1.25'\ngarder-titres: true\n---\n\nTexte\n"
        );
        assert_eq!(
            pdf_source("", "Texte", "", options(80, false)),
            "---\nzoom: '0.80'\n---\n\nTexte\n"
        );
        assert!(pdf_source("C", "T", "1 mai", options(150, false)).contains("zoom: '1.50'\n"));
    }

    /// Le filtre du PDF ne laisse passer que les zooms qu'il connaît : il
    /// doit connaître tous ceux du formulaire.
    #[test]
    fn le_filtre_connait_chaque_zoom() {
        let filter = include_str!("../tools/pdf/images.lua");
        for zoom in ZOOMS.into_iter().filter(|z| *z != 100) {
            let value = format!("[\"{}.{:02}\"] = true", zoom / 100, zoom % 100);
            assert!(filter.contains(&value), "{value} absent de images.lua");
        }
    }

    #[test]
    fn options_du_pdf() {
        let query = |zoom: Option<u16>, titres: Option<&str>| PdfQuery {
            zoom,
            titres: titres.map(String::from),
        };
        // Sans rien : 100 %, titres libres.
        assert_eq!(query(None, None).check().unwrap(), PdfOptions::default());
        assert_eq!(
            query(Some(125), Some("1")).check().unwrap(),
            PdfOptions {
                zoom: 125,
                keep_headings: true
            }
        );
        for zoom in ZOOMS {
            assert!(query(Some(zoom), None).check().is_ok(), "{zoom}");
        }
        // Une valeur hors de la liste est refusée.
        for zoom in [0, 79, 101, 1000] {
            assert!(query(Some(zoom), None).check().is_err(), "{zoom}");
        }
    }

    #[test]
    fn titre_lu_tel_quel() {
        // Ponctuation échappée pour Markdown, apostrophe doublée pour YAML,
        // pas de retour à la ligne qui sortirait de l'en-tête.
        assert_eq!(yaml_text("*Brouillon*"), r"'\*Brouillon\*'");
        assert_eq!(yaml_text("L'été : 2 $"), r"'L\''été \: 2 \$'");
        assert_eq!(yaml_text("a\n---\nb"), r"'a\-\-\-b'");
        assert_eq!(yaml_text(r"C:\temp"), r"'C\:\\temp'");
    }
}
