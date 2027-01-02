//! Fichiers (v2) : envoi, liste, téléchargement et suppression, par espace.
//!
//! * Un fichier envoyé est une donnée, jamais une page : il est servi en
//!   téléchargement, avec une CSP `sandbox` (voir [`download`]).
//! * Sur le disque, il ne porte jamais le nom choisi par l'utilisateur, mais
//!   une clé aléatoire : `<FILES_DIR>/<2 premiers caractères>/<clé>`. Un nom
//!   piégé (`../../etc/passwd`) ne peut donc désigner aucun autre fichier.
//! * L'envoi arrive par morceaux de 50 Mo au plus (limite de Cloudflare),
//!   chacun écrit sur le disque au fil de l'eau : la mémoire de dashu ne
//!   dépend pas de la taille du fichier.
//! * L'accès se décide par l'espace (vue `space_access`), sauf pour Temporaire,
//!   qui reste à son auteur (`user_id`). Une seule fonction la décide,
//!   [`voir`], et rien ne s'ouvre sans elle (`acces.rs`).

mod acces;
pub(crate) mod arrivee;
pub(crate) mod en_note;
mod liste;
pub mod quota;
pub mod share;
pub mod tags;

pub(crate) use acces::{
    Contenu, Donne, Fichier, fichier_visible, par_message, pour_export, pour_vignette,
    remove_stored, voir,
};

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Context as _;
use askama::Template;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use http_body_util::BodyExt;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tokio::io::AsyncWriteExt;

use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::config::FilesConfig;
use crate::notes::Auteur;
use crate::spaces::{Space, SpaceTag};
use crate::time;
use crate::verrou::{self, Element, Sorte};
use crate::web::{self, AppError, AppResult, see_other};

/// Dossier des envois en cours, à l'intérieur de `FILES_DIR` : même disque,
/// donc un simple renommage met le fichier à sa place une fois reçu.
const INCOMING: &str = ".envois";
const NAME_MAX_CHARS: usize = 200;
/// CSP d'un fichier servi : rien ne s'exécute, même si le navigateur
/// décidait d'afficher le fichier au lieu de le télécharger.
pub(crate) const FILE_CSP: &str = "default-src 'none'; sandbox";

// ---------------------------------------------------------------------
// Liste
// ---------------------------------------------------------------------
//
// L'onglet Fichiers est une arborescence (SPEC, « Dossiers ») : à la racine,
// une tuile par espace, Temporaire et la corbeille ; ailleurs, une tuile par
// dossier. Dessous, tout ce que l'endroit contient, sous-dossiers compris :
// notes et fichiers mêlés, les plus récents d'abord (`liste`).

/// Un fichier de la liste d'un endroit (voir `list`).
struct DirFileRow {
    id: i64,
    name: String,
    mime: String,
    size: i64,
    updated_at: i64,
    thumb: i64,
    expires_at: Option<i64>,
    space_id: i64,
    folder_id: Option<i64>,
}

pub struct FileItem {
    pub id: i64,
    pub name: String,
    /// Le nom prêt à insérer (échappé, avec `<mark>` en cas de recherche).
    pub name_html: String,
    pub size: String,
    /// Libellé court du type : « PDF », « Image »…
    pub kind: &'static str,
    pub updated: String,
    /// Menu « Convertir » de la ligne : (valeur, libellé), vide sans outils.
    /// Sans l'extraction de pages, qui demande une saisie (page d'aperçu).
    pub conversions: Vec<(&'static str, &'static str)>,
    /// Vignette prête : affichée à gauche du nom, sinon `icon`.
    pub thumb: bool,
    /// Vignette pas encore faite : la page la redemande (`vignettes`).
    pub vignette_attendue: bool,
    pub icon: &'static str,
    /// Adresse de la fenêtre « Ranger » de la ligne.
    pub picker: String,
    /// Temporaire : « effacé dans 5 h ».
    pub expires: Option<String>,
    /// Ses tags.
    pub tags: Vec<String>,
    /// Où il est rangé, si la page ne le dit pas déjà.
    pub lieu: Option<Lieu>,
    /// Dans un espace partagé, l'autre membre qui l'a envoyé.
    pub auteur: Option<Auteur>,
    pub verrou: verrou::Etat,
    /// Un lien de partage est valable.
    pub shared: bool,
    /// Le nom sans son extension, et l'extension (renommage).
    pub stem: String,
    pub ext: String,
}

/// Un endroit où lâcher ce qu'on glisse (onglet Fichiers) : un espace et,
/// sans dossier, sa racine.
pub struct DropAt {
    pub space: i64,
    pub folder: Option<i64>,
}

/// Une tuile : le dossier d'un espace, Temporaire ou la corbeille (à la
/// racine), ou un dossier.
pub struct FolderRow {
    /// Dossier ; `None` pour le dossier d'un espace et pour Temporaire, qui ne
    /// se renomment ni ne se suppriment ici.
    pub id: Option<i64>,
    pub name: String,
    pub href: String,
    /// « 2 dossiers, 3 notes et 1 fichier »
    pub summary: String,
    /// Notes et fichiers qu'il contient, à tous les niveaux.
    pub count: i64,
    pub empty: bool,
    pub icon: &'static str,
    /// Couleur de l'espace, pour le dossier d'un espace.
    pub color: Option<String>,
    /// Où va son contenu si on le supprime en le transférant : « École ».
    pub parent_label: String,
    /// Ce qu'on y lâche y est rangé (pas Temporaire).
    pub drop: Option<DropAt>,
    /// Fenêtre « Ranger » du dossier (pas pour le dossier d'un espace).
    pub picker: Option<String>,
    /// Ce compte ne le supprime pas avec son contenu ([`verrou::dossiers`]) :
    /// `Some(true)`, le dossier est à un autre ; `Some(false)`, une partie de ce
    /// qu'il contient.
    pub garde: Option<bool>,
}

/// Où est rangé un élément : l'espace (à la racine seulement) et le chemin
/// de son dossier sous l'endroit montré, « Réseaux / TP ».
pub struct Lieu {
    pub space: Option<SpaceTag>,
    pub dossier: String,
}

/// Une note de l'endroit montré.
pub struct NoteRow {
    pub id: i64,
    pub title: String,
    /// Titre et extrait prêts à insérer (échappés, `<mark>` en recherche).
    pub title_html: String,
    pub excerpt_html: String,
    pub pinned: bool,
    pub updated: String,
    pub tags: Vec<String>,
    pub lieu: Option<Lieu>,
    pub auteur: Option<Auteur>,
    pub verrou: verrou::Etat,
}

pub enum Rangee {
    Note(NoteRow),
    Fichier(FileItem),
}

/// Des lignes sous un même titre : « Épinglés », une période, ou rien.
pub struct Section {
    /// Identifiant de la section, le même d'une page à l'autre.
    pub cle: String,
    pub titre: Option<String>,
    pub rangees: Vec<Rangee>,
    /// Page suivante : la suite d'une section déjà affichée.
    pub suite: bool,
}

/// « Voir la suite (encore 42) ».
struct Suite {
    href: String,
    reste: usize,
}

/// Les filtres et le tri, chacun avec l'adresse qui le met ou le retire.
struct Filtres {
    /// Tout, Notes, Fichiers (vide si le module Notes est coupé).
    types: Vec<(&'static str, String, bool)>,
    /// « Seulement Perso » : adresse, en cours, et l'espace Perso.
    seul: Option<(String, bool, i64)>,
    tris: [(&'static str, String, bool); 2],
}

impl Filtres {
    /// Un filtre que le téléphone range dans le menu « Trier » est en cours.
    fn dans_le_menu(&self, tag: &Option<String>) -> bool {
        tag.is_some() || self.seul.as_ref().is_some_and(|(_, actif, _)| *actif)
    }
}

/// Un pas du fil d'Ariane ; le dernier (l'endroit montré) n'a pas de lien.
pub struct Crumb {
    pub label: String,
    pub href: Option<String>,
    /// Un pas du fil d'Ariane reçoit aussi ce qu'on glisse (pas « Fichiers »).
    pub drop: Option<DropAt>,
    /// Pas du milieu d'un long chemin : sur un écran étroit, il laisse la
    /// place à « … » (classe `crumb-mid`, voir [`shorten`]).
    pub mid: bool,
}

/// Au-delà de quatre pas cliquables, ceux du milieu (après l'espace, avant
/// le dossier parent) sont marqués : sur téléphone, le CSS les remplace par
/// « … ». Un dossier du 5e niveau compte six pas, qui ne tiendraient pas.
fn shorten(crumbs: &mut [Crumb]) {
    let linked = crumbs.iter().filter(|c| c.href.is_some()).count();
    if linked <= 4 {
        return;
    }
    for (i, crumb) in crumbs.iter_mut().enumerate() {
        crumb.mid = crumb.href.is_some() && i >= 2 && i + 1 < linked;
    }
}

#[derive(Template)]
#[template(path = "files/list.html")]
struct ListPage {
    shell: Shell,
    /// Faux si `FILES_DIR` n'est pas configuré : la page le dit.
    installe: bool,
    /// Il y a une liste : des fichiers, ou au moins les notes.
    enabled: bool,
    /// On peut envoyer des fichiers ici.
    envoi: bool,
    /// Un lien vers Convertir, qui n'a plus de ligne dans le menu.
    convertir: bool,
    /// « Tes notes sont ici maintenant » (voir [`NOTES_ICI`]).
    notes_ici: bool,
    /// Taille maximale d'un fichier, lisible (« 2 Go ») et en octets (pour
    /// refuser tout de suite, dans le navigateur, un fichier trop gros).
    max_size: String,
    max_bytes: u64,
    /// Ce que montre la page : `racine`, `espace`, `dossier` ou `temporaire`.
    view: &'static str,
    crumbs: Vec<Crumb>,
    /// Le niveau au-dessus (le « < » du téléphone) ; vide à la racine.
    up: String,
    /// Adresse de la vue : retour après une action, rechargement de la liste.
    here: String,
    /// L'endroit montré, en entier : « École / Math ».
    place: String,
    folders: Vec<FolderRow>,
    /// « Dossiers », ou « Espaces et dossiers » à la racine.
    folders_title: &'static str,
    sections: Vec<Section>,
    /// Fichiers de la liste dont la vignette n'est pas encore là (« 3,7,12 »).
    vignettes: String,
    suite: Option<Suite>,
    /// Compte neuf : une invitation, ni recherche ni filtres.
    neuf: bool,
    /// Pas avec quelques éléments, qui se voient d'un coup d'œil.
    filtres: Option<Filtres>,
    /// Un filtre est en cours : adresse de la même page sans lui.
    sans_filtre: Option<String>,
    /// « 3 résultats dans École : 2 notes et 1 fichier »
    compte: String,
    /// Une recherche ailleurs qu'à la racine : la même, partout.
    partout: Option<String>,
    /// Début de l'adresse de la fenêtre « Ranger » d'une note.
    picker_url: String,
    /// Compressions en cours ou récentes (vide si les outils sont désactivés).
    jobs: crate::tools::JobsPanel,
    /// Espaces proposés pour un envoi (à la racine et dans un espace).
    spaces: Vec<Space>,
    /// Espace d'arrivée d'un envoi (coché par défaut) et, dans un dossier,
    /// son dossier : l'envoi y arrive, sans choix d'espace.
    upload_space: i64,
    upload_folder: Option<i64>,
    /// Création d'un dossier ici : (espace, dossier parent). Rien à la racine,
    /// dans Temporaire et au niveau le plus profond (cinq niveaux de dossiers
    /// sous l'espace).
    new_folder: Option<(i64, Option<i64>)>,
    /// « Note rapide » : l'adresse qui la crée ici (dossier d'un espace et
    /// dossiers seulement).
    new_note: Option<String>,
    /// Recherche sur le nom et filtre par tag, dans l'endroit montré et tout
    /// ce qu'il contient (pas dans Temporaire).
    q: String,
    tag: Option<String>,
    /// Une recherche est en cours : ses résultats, sans tuiles ni périodes.
    searching: bool,
    /// Filtre « Notes » ou « Fichiers », pour le formulaire de recherche.
    kind: Option<&'static str>,
    /// Valeur de `dossier` pour le formulaire de recherche.
    dossier: String,
    /// « Rechercher dans École »
    search_label: String,
    /// Tags des notes et des fichiers de l'endroit, avec leur nombre.
    chips: Vec<crate::notes::TagChip>,
    /// La même adresse, sans le filtre par tag.
    clear_tag_href: String,
    /// Jauge du quota du compte : « 12,4 Go / 30 Go ». Rien d'autre : le
    /// plafond ne se change pas depuis le site (`dashu quota`).
    quota: Option<quota::Usage>,
}

/// La suite de la liste, pour htmx (défilement infini).
#[derive(Template)]
#[template(path = "files/_suite.html")]
struct SuitePage {
    sections: Vec<Section>,
    suite: Option<Suite>,
    searching: bool,
    here: String,
}

/// Clé de session du tri choisi.
/// raccourci : gardé par connexion, pas sur le compte (il faudrait une
/// migration) ; à changer si le choix doit suivre d'un appareil à l'autre.
const TRI: &str = "files_tri";
/// Clé de session du bandeau « Tes notes sont ici maintenant », posée par
/// l'ancienne adresse de Notes (`notes::list`) et retirée dès qu'il est montré.
pub(crate) const NOTES_ICI: &str = "notes_ici";

#[derive(Deserialize)]
pub struct ListQuery {
    /// `racine`, `espace`, `temporaire` ou le numéro d'un dossier.
    dossier: Option<String>,
    /// Ancien filtre « Seulement Perso » : le dossier de l'espace.
    #[serde(default)]
    seul: u8,
    /// Recherche : le nom des fichiers, le titre et le texte des notes.
    q: Option<String>,
    /// Filtre par tag.
    tag: Option<String>,
    /// `notes` ou `fichiers` ; dans la corbeille : une sorte d'élément
    /// (`note`, `fichier`…).
    #[serde(rename = "type")]
    kind: Option<String>,
    /// `date` ou `nom` : le tri, retenu pour la suite.
    tri: Option<String>,
    /// Curseur de la page suivante (voir `liste::Curseur`).
    apres: Option<String>,
}

/// Endroit montré par l'onglet Fichiers.
enum View {
    Root,
    Space,
    Folder(crate::folders::Folder),
    Temp,
}

/// `GET /files?dossier=…` : un endroit de l'arborescence. Sans précision, le
/// dossier de l'espace actif ; depuis Perso, la racine (tous les espaces).
pub async fn list(
    ctx: Ctx,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ListQuery>,
) -> AppResult<Response> {
    // Fichiers masqué, coupé ou pas installé, Notes affiché : les notes seules.
    let que_les_notes =
        ctx.tools.notes_seules() || (state.config.files.is_none() && ctx.tools.is_shown("notes"));
    // Outil masqué dans cet espace : retour à l'accueil (SPEC, « Outils par espace »).
    if !que_les_notes && let Some(back) = crate::registry::guard(&ctx, "files").await? {
        return Ok(back);
    }
    use crate::folders::{self, view_url};

    // La corbeille, dossier de la racine (SPEC, « Parcours et espaces »).
    if query.dossier.as_deref() == Some("corbeille") {
        return crate::trash::page::show(ctx, &state, query.kind.as_deref()).await;
    }

    let user = ctx.user.id;
    let all = folders::all(&state.db, user).await?;
    let view = match query.dossier.as_deref() {
        Some("racine") => View::Root,
        Some("espace") => View::Space,
        Some("temporaire") => View::Temp,
        Some(raw) => {
            let folder = raw
                .parse::<i64>()
                .ok()
                .and_then(|id| all.iter().find(|f| f.id == id))
                .ok_or(AppError::NotFound)?;
            // Dossier d'un autre espace : il s'ouvre dans le sien.
            if folder.space_id != ctx.active.id {
                let space = ctx.space_by_id(folder.space_id).ok_or(AppError::NotFound)?;
                // Recherche et filtres gardés (une ancienne adresse de Notes).
                let q = query.q.as_deref().unwrap_or_default();
                let vers = filter_url(raw, q, query.tag.as_deref(), query.kind.as_deref());
                return Ok(see_other(&crate::spaces::url::prefixed(&space.slug, &vers)));
            }
            View::Folder(folder.clone())
        }
        None if query.seul == 1 || !ctx.active.is_overview() => View::Space,
        None => View::Root,
    };

    let space = &ctx.active;
    let now = time::now();
    let tools = state.config.work_dir.is_some();
    let root_crumb = Crumb {
        label: if ctx.tools.notes_seules() {
            "Notes".into()
        } else {
            "Fichiers".into()
        },
        href: Some("/files?dossier=racine".into()),
        drop: None,
        mid: false,
    };
    // Dossier montré (`None` : la racine de l'espace), pour les vues d'un espace.
    let (name, here, crumbs, inside) = match &view {
        View::Root => (
            "racine",
            "/files?dossier=racine".to_string(),
            vec![Crumb {
                href: None,
                ..root_crumb
            }],
            None,
        ),
        View::Temp => (
            "temporaire",
            "/files?dossier=temporaire".to_string(),
            vec![
                root_crumb,
                Crumb {
                    label: "Temporaire".into(),
                    href: None,
                    drop: None,
                    mid: false,
                },
            ],
            None,
        ),
        View::Space | View::Folder(_) => {
            let folder = match &view {
                View::Folder(f) => Some(f.id),
                _ => None,
            };
            let mut crumbs = vec![
                root_crumb,
                Crumb {
                    label: space.name.clone(),
                    href: Some(view_url(&space.slug, None)),
                    drop: Some(DropAt {
                        space: space.id,
                        folder: None,
                    }),
                    mid: false,
                },
            ];
            crumbs.extend(folders::chain(&all, folder).into_iter().map(|f| Crumb {
                label: f.name.clone(),
                href: Some(view_url(&space.slug, Some(f.id))),
                drop: Some(DropAt {
                    space: space.id,
                    folder: Some(f.id),
                }),
                mid: false,
            }));
            if let Some(last) = crumbs.last_mut() {
                last.href = None;
            }
            shorten(&mut crumbs);
            let name = if folder.is_some() {
                "dossier"
            } else {
                "espace"
            };
            (name, view_url(&space.slug, folder), crumbs, Some(folder))
        }
    };
    // Filtre par type ; le module Notes coupé, il n'y a que des fichiers.
    let notes_cut = ctx.tools.is_cut("notes");
    let kind = match query.kind.as_deref() {
        Some("notes") if !notes_cut => Some("notes"),
        Some("fichiers") if !notes_cut => Some("fichiers"),
        _ => None,
    };
    // La recherche et les filtres en cours font partie de la page : une action
    // (renommer, ranger, supprimer…) ou le rechargement après un envoi y
    // ramène sans les perdre.
    let here = {
        let mut params = form_urlencoded::Serializer::new(String::new());
        for (key, value) in [
            ("q", query.q.as_deref()),
            ("tag", query.tag.as_deref()),
            ("type", kind),
        ] {
            if let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) {
                params.append_pair(key, value);
            }
        }
        let params = params.finish();
        if params.is_empty() {
            here
        } else {
            let join = if here.contains('?') { '&' } else { '?' };
            format!("{here}{join}{params}")
        }
    };

    let temp = matches!(view, View::Temp);
    // La racine ouverte depuis Perso : elle tient lieu de Perso.
    let accueil = matches!(view, View::Root) && space.is_overview();
    let contents = folders::contents(&state.db, user, &all).await?;
    // Le module Notes coupé, une tuile ne compte que ce que la liste montre.
    let compte_de = |c: &folders::Contents| {
        (if que_les_notes { 0 } else { c.files }) + if notes_cut { 0 } else { c.notes }
    };
    // Fichiers coupé : les dossiers s'ouvrent, leurs actions n'existent plus.
    let files_cut = ctx.tools.is_cut("files");
    let gardes = verrou::dossiers(&state.db, ctx.user.id).await?;
    let dossiers_de = |parent: Option<i64>| -> Vec<FolderRow> {
        all.iter()
            .filter(|f| f.space_id == space.id && f.parent_id == parent)
            .map(|f| {
                let content = contents.get(&f.id).copied().unwrap_or_default();
                FolderRow {
                    id: (!files_cut).then_some(f.id),
                    name: f.name.clone(),
                    href: view_url(&space.slug, Some(f.id)),
                    summary: content.describe(),
                    count: compte_de(&content),
                    empty: content.is_empty(),
                    icon: "folder",
                    color: None,
                    parent_label: folders::label(&space.name, &all, f.parent_id),
                    drop: Some(DropAt {
                        space: space.id,
                        folder: Some(f.id),
                    }),
                    picker: Some(folders::picker_url("dossier", f.id, Some(&here))),
                    garde: gardes.get(&f.id).copied(),
                }
            })
            .collect()
    };
    let folder_rows = match (&view, inside) {
        (View::Root, _) => {
            let mut rows = root_rows(&ctx, &state.db, &all, compte_de).await?;
            if accueil {
                // Après les espaces, avant Temporaire et la corbeille.
                let fin = rows.len() - 2;
                rows.splice(fin..fin, dossiers_de(None));
            }
            if que_les_notes {
                // Temporaire n'a que des fichiers.
                rows.remove(rows.len() - 2);
            }
            rows
        }
        (_, Some(parent)) => dossiers_de(parent),
        _ => Vec::new(),
    };

    let file_tags = tags::by_file(&state.db, user).await?;
    let shared = share::shared_files(&state.db, user).await?;
    // Recherche et filtres, dans l'endroit montré et tout ce qu'il contient
    // (à la racine, tous les espaces en service).
    let q = query.q.as_deref().unwrap_or_default().trim().to_string();
    let tag = query
        .tag
        .as_deref()
        .map(crate::notes::normalize_tag)
        .filter(|t| !t.is_empty() && !temp);
    let fts = crate::notes::fts_query(&q).filter(|_| !temp);
    let searching = fts.is_some();
    let dossier = match &view {
        View::Root => "racine".to_string(),
        View::Space => "espace".to_string(),
        View::Temp => "temporaire".to_string(),
        View::Folder(f) => f.id.to_string(),
    };
    // Dans un dossier : lui et ses sous-dossiers, à tous les niveaux.
    let below: HashSet<i64> = match &view {
        View::Folder(f) => std::iter::once(f.id)
            .chain(folders::descendants(&all, f.id))
            .collect(),
        _ => HashSet::new(),
    };
    let in_scope = |space_id: i64, folder_id: Option<i64>| match &view {
        View::Root => ctx.spaces.iter().any(|s| s.id == space_id),
        View::Space => space_id == space.id,
        View::Folder(_) => space_id == space.id && folder_id.is_some_and(|id| below.contains(&id)),
        View::Temp => false,
    };
    let files_rows: Vec<DirFileRow> = if que_les_notes {
        Vec::new()
    } else if temp {
        sqlx::query_as!(
            DirFileRow,
            r#"SELECT id AS "id!", name, mime, size, updated_at, thumb, expires_at, space_id, folder_id
               FROM files WHERE expires_at IS NOT NULL AND user_id = ?
               ORDER BY updated_at DESC, id DESC"#,
            user
        )
        .fetch_all(&state.db)
        .await?
    } else {
        sqlx::query_as!(
            DirFileRow,
            r#"SELECT id AS "id!", name, mime, size, updated_at, thumb, expires_at, space_id, folder_id
               FROM files WHERE expires_at IS NULL
                 AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)
               ORDER BY updated_at DESC, id DESC"#,
            user
        )
        .fetch_all(&state.db)
        .await?
        .into_iter()
        .filter(|row| in_scope(row.space_id, row.folder_id))
        .collect()
    };
    // Les notes de l'endroit, sans leur texte (chiffré, lu pour la page seule).
    let montre_notes = !temp && !notes_cut;
    let space_scope = (!matches!(view, View::Root)).then_some(space.id);
    let (note_rows, note_tags) = if montre_notes {
        let mut rows = crate::notes::lignes(&state.db, user, space_scope, None, None).await?;
        rows.retain(|n| in_scope(n.space_id, n.folder_id));
        let tags = crate::notes::tags_by_note(&state.db, user, space_scope).await?;
        (rows, tags)
    } else {
        Default::default()
    };
    let total = files_rows.len() + note_rows.len();

    // Les tags de l'endroit, avec leur nombre.
    let tags_of = |note: bool, id: i64| if note { &note_tags } else { &file_tags }.get(&id);
    let mut counts: BTreeMap<&str, i64> = BTreeMap::new();
    if !temp {
        let endroit = note_rows
            .iter()
            .map(|n| (true, n.id))
            .chain(files_rows.iter().map(|f| (false, f.id)));
        for (note, id) in endroit {
            for name in tags_of(note, id).into_iter().flatten() {
                *counts.entry(name).or_default() += 1;
            }
        }
    }
    let chips: Vec<crate::notes::TagChip> = counts
        .into_iter()
        .map(|(name, count)| {
            let active = tag.as_deref() == Some(name);
            crate::notes::TagChip {
                // Recliquer sur le tag actif retire le filtre.
                href: filter_url(&dossier, &q, (!active).then_some(name), kind),
                name: name.to_string(),
                count,
                active,
            }
        })
        .collect();

    // Ce que la recherche trouve ; le tag et le type trient ensuite.
    let (mut found_notes, mut found_files) = (None, None);
    if let Some(fts) = &fts {
        // Le filtre d'accès est aussi dans la requête : l'index ne rend
        // jamais un fichier d'un espace que le compte ne voit pas.
        let ids: HashSet<i64> = sqlx::query_scalar!(
            r#"SELECT rowid AS "id!: i64" FROM files_fts WHERE files_fts MATCH ?
                 AND rowid IN (SELECT id FROM files WHERE space_id IN
                               (SELECT space_id FROM space_access WHERE user_id = ?))"#,
            fts,
            user
        )
        .fetch_all(&state.db)
        .await?
        .into_iter()
        .collect();
        found_files = Some(ids);
        if montre_notes {
            let lignes =
                crate::notes::lignes(&state.db, user, space_scope, None, Some(fts)).await?;
            found_notes = Some(lignes.iter().map(|n| n.id).collect::<HashSet<i64>>());
        }
    }
    let apres = match query.apres.as_deref() {
        Some(texte) => Some(
            liste::Curseur::lire(texte)
                .ok_or_else(|| AppError::BadRequest("curseur invalide".into()))?,
        ),
        None => None,
    };
    // Le tri demandé est retenu pour les visites suivantes.
    let retenu = ctx.session.get::<String>(TRI).await?;
    let demande = query.tri.as_deref().and_then(liste::Tri::lire);
    if let Some(tri) = demande.filter(|t| retenu.as_deref() != Some(t.cle())) {
        ctx.session.insert(TRI, tri.cle()).await?;
    }
    let tri = apres
        .map(liste::Curseur::tri)
        .or(demande)
        .or_else(|| retenu.as_deref().and_then(liste::Tri::lire))
        .unwrap_or(liste::Tri::Recents);
    let par_nom = tri == liste::Tri::Nom;
    let titres = if par_nom && montre_notes {
        crate::notes::titres(&state.db, user, space_scope).await?
    } else {
        Default::default()
    };
    let nom_de = |name: Option<&str>| {
        name.filter(|_| par_nom)
            .map(crate::commands::fold)
            .unwrap_or_default()
    };
    let garde = |note: bool, id: i64| {
        let found = if note { &found_notes } else { &found_files };
        found.as_ref().is_none_or(|ids| ids.contains(&id))
            && tag.as_ref().is_none_or(|t| {
                tags_of(note, id)
                    .is_some_and(|names| names.iter().any(|n| n.eq_ignore_ascii_case(t)))
            })
    };
    let mut elements: Vec<liste::Element> = Vec::with_capacity(total);
    if kind != Some("fichiers") {
        let gardees = note_rows
            .iter()
            .enumerate()
            .filter(|(_, n)| garde(true, n.id));
        elements.extend(gardees.map(|(source, n)| liste::Element {
            note: true,
            id: n.id,
            epingle: n.pinned && !searching,
            updated: n.updated,
            nom: nom_de(titres.get(&n.id).map(String::as_str)),
            source,
        }));
    }
    let trouvees = elements.len();
    if kind != Some("notes") {
        let gardes = files_rows
            .iter()
            .enumerate()
            .filter(|(_, f)| garde(false, f.id));
        elements.extend(gardes.map(|(source, f)| liste::Element {
            note: false,
            id: f.id,
            epingle: false,
            updated: f.updated_at,
            nom: nom_de(Some(&f.name)),
            source,
        }));
    }
    liste::trier(&mut elements, tri);
    let (page_lignes, reste) = liste::page(&elements, tri, apres);

    // Le texte des seules notes de la page, puis les auteurs.
    let de_la_page: Vec<crate::notes::Ligne> = page_lignes
        .iter()
        .filter(|e| e.note)
        .map(|e| note_rows[e.source].clone())
        .collect();
    let mut textes: std::collections::HashMap<i64, crate::notes::NoteItem> =
        crate::notes::lire_items(&state.db, &de_la_page, fts.as_deref(), now)
            .await?
            .into_iter()
            .map(|n| (n.id, n))
            .collect();
    let ids = |note: bool| -> Vec<i64> {
        let lignes = page_lignes.iter().filter(|e| e.note == note);
        lignes.map(|e| e.id).collect()
    };
    let mut auteurs_notes = crate::notes::auteurs(&state.db, user, Some(&ids(true))).await?;
    let mut auteurs_fichiers = auteurs(&state.db, user, &ids(false)).await?;
    let verrous_notes = verrou::notes(&state.db, user, &ids(true)).await?;
    let verrous_fichiers = verrou::fichiers(&state.db, user, &ids(false)).await?;

    // Où est rangé un élément : ce que le titre de la page ne dit pas déjà.
    let lieu = |space_id: i64, folder_id: Option<i64>| -> Option<Lieu> {
        let chaine = folders::chain(&all, folder_id);
        // Dans un dossier : la fin du chemin, après lui.
        let debut = match &view {
            View::Folder(ici) => chaine.iter().position(|f| f.id == ici.id)? + 1,
            _ => 0,
        };
        let chemin: Vec<&str> = chaine[debut..].iter().map(|f| f.name.as_str()).collect();
        let space = match &view {
            View::Root => ctx.space_by_id(space_id).map(|s| SpaceTag {
                name: s.name.clone(),
                color: s.color.clone(),
            }),
            _ => None,
        };
        (space.is_some() || !chemin.is_empty()).then(|| Lieu {
            space,
            dossier: chemin.join(" / "),
        })
    };
    let mots = fts.as_deref().map(crate::notes::mots_cherches);
    let marque = |nom: &str| match &mots {
        Some(mots) => crate::notes::mark_matches(&crate::notes::surligner(
            nom,
            mots,
            &crate::notes::MARK_OPEN.to_string(),
            &crate::notes::MARK_CLOSE.to_string(),
        )),
        None => web::escape(nom),
    };
    // Des périodes, sauf pour quelques éléments, une recherche ou un tri par nom.
    let today = time::paris_date(now);
    let section_de = |e: &liste::Element| -> (String, Option<String>) {
        if par_nom || searching || temp {
            ("tout".into(), None)
        } else if e.epingle {
            ("epingles".into(), Some("Épinglés".into()))
        } else if total > liste::PEU {
            let (cle, titre) = liste::periode(e.updated, today);
            (cle, Some(titre))
        } else {
            ("tout".into(), None)
        }
    };
    let mut sections: Vec<Section> = Vec::new();
    for e in page_lignes {
        let rangee = if e.note {
            let n = &note_rows[e.source];
            // Supprimée depuis le début de la requête : rien à montrer.
            let Some(texte) = textes.remove(&n.id) else {
                continue;
            };
            Rangee::Note(NoteRow {
                id: n.id,
                title: texte.plain,
                title_html: texte.title_html,
                excerpt_html: texte.excerpt_html,
                pinned: n.pinned,
                updated: texte.updated,
                tags: note_tags.get(&n.id).cloned().unwrap_or_default(),
                lieu: lieu(n.space_id, n.folder_id),
                auteur: auteurs_notes.remove(&n.id),
                verrou: verrous_notes.get(&n.id).copied().unwrap_or_default(),
            })
        } else {
            let row = &files_rows[e.source];
            let (stem, ext) = split_name(&row.name);
            Rangee::Fichier(FileItem {
                id: row.id,
                size: human_size(row.size),
                kind: kind_label(&row.mime),
                conversions: menu(tools, &row.mime, false),
                thumb: row.thumb == 1,
                vignette_attendue: tools && row.thumb == 0,
                icon: icon_for(&row.mime),
                picker: folders::picker_url("fichier", row.id, Some(&here)),
                expires: row
                    .expires_at
                    .map(|at| format!("effacé dans {}", crate::tools::time_left(at, now))),
                tags: file_tags.get(&row.id).cloned().unwrap_or_default(),
                shared: shared.contains(&row.id),
                stem: stem.to_string(),
                ext: ext.to_string(),
                lieu: if temp {
                    None
                } else {
                    lieu(row.space_id, row.folder_id)
                },
                auteur: auteurs_fichiers.remove(&row.id),
                verrou: verrous_fichiers.get(&row.id).copied().unwrap_or_default(),
                // Une coupure possible après « _ », une fois le nom échappé.
                name_html: marque(&row.name).replace('_', "_<wbr>"),
                name: row.name.clone(),
                updated: time::ago(row.updated_at, now),
            })
        };
        let (cle, titre) = section_de(e);
        match sections.last_mut() {
            Some(s) if s.cle == cle => s.rangees.push(rangee),
            _ => sections.push(Section {
                cle,
                titre,
                rangees: vec![rangee],
                suite: false,
            }),
        }
    }
    let suite = reste.map(|(curseur, reste)| Suite {
        // Préfixe de l'espace : sans JavaScript, le lien reste dans le même.
        href: format!(
            "{}&apres={curseur}",
            crate::spaces::url::prefixed(
                &space.slug,
                &filter_url(&dossier, &q, tag.as_deref(), kind),
            )
        ),
        reste,
    });
    // Suite demandée par htmx : la première section continue celle d'avant.
    if let Some(vu) = apres
        && web::is_fragment_request(&headers)
    {
        let avant = elements[..vu.debut(&elements)].last().map(section_de);
        if let Some(first) = sections.first_mut() {
            first.suite = avant.is_some_and(|(cle, _)| cle == first.cle);
        }
        return Ok(web::html(SuitePage {
            sections,
            suite,
            searching,
            here,
        }));
    }

    let filtre = tag.is_some() || kind.is_some();
    // Compte neuf : rien nulle part, pas même un dossier ou la corbeille.
    let neuf = accueil
        && total == 0
        && !searching
        && !filtre
        && folder_rows.iter().all(|f| f.id.is_none() && f.empty);
    // Une recherche, un filtre ou une suite ne montrent que leurs lignes ; un
    // compte neuf, que ses espaces.
    let seules = searching || filtre || apres.is_some();
    let folder_rows: Vec<FolderRow> = folder_rows
        .into_iter()
        .filter(|f| !seules && (!neuf || f.color.is_some()))
        .collect();
    let compte = if (searching || filtre) && !elements.is_empty() {
        let n = elements.len();
        let lieu = match &view {
            View::Root => "tous tes espaces".to_string(),
            _ => folders::label(&space.name, &all, inside.flatten()),
        };
        let detail = compter(trouvees, n - trouvees);
        // Une seule sorte : le détail suffit, le nombre ne se dit pas deux fois.
        if trouvees == 0 || trouvees == n {
            format!("{detail} dans {lieu}")
        } else {
            let quoi = if searching {
                "résultats"
            } else {
                "éléments"
            };
            format!("{n} {quoi} dans {lieu}\u{a0}: {detail}")
        }
    } else {
        String::new()
    };
    let filtres = (!temp && (total > liste::PEU || searching || filtre)).then(|| {
        let tag = tag.as_deref();
        Filtres {
            types: if notes_cut || que_les_notes {
                Vec::new()
            } else {
                [
                    ("Tout", None),
                    ("Notes", Some("notes")),
                    ("Fichiers", Some("fichiers")),
                ]
                .map(|(nom, k)| (nom, filter_url(&dossier, &q, tag, k), kind == k))
                .into()
            },
            seul: (space.is_overview() && matches!(view, View::Root | View::Space)).then(|| {
                let vers = if accueil { "espace" } else { "racine" };
                (filter_url(vers, &q, tag, kind), !accueil, space.id)
            }),
            tris: [
                ("Plus récents", liste::Tri::Recents),
                ("Nom, de A à Z", liste::Tri::Nom),
            ]
            .map(|(nom, t)| {
                let href = format!("{}&tri={}", filter_url(&dossier, &q, tag, kind), t.cle());
                (nom, href, t == tri)
            }),
        }
    });
    let sans_filtre = filtre.then(|| filter_url(&dossier, &q, None, None));
    let partout =
        (searching && !matches!(view, View::Root)).then(|| filter_url("racine", &q, None, None));
    let search_label = match &view {
        View::Root => "Rechercher partout".to_string(),
        View::Folder(f) => format!("Rechercher dans {}", f.name),
        _ => format!("Rechercher dans {}", space.name),
    };

    let place = match &view {
        // La racine vue de Perso : on y crée et on y envoie dans Perso.
        View::Root if accueil => space.name.clone(),
        View::Root => "Fichiers".to_string(),
        View::Temp => "Temporaire".to_string(),
        View::Space | View::Folder(_) => folders::label(&space.name, &all, inside.flatten()),
    };
    let new_folder = match &view {
        _ if files_cut => None,
        View::Root if accueil => Some((space.id, None)),
        View::Space => Some((space.id, None)),
        View::Folder(f) if folders::depth(&all, Some(f.id)) < folders::MAX_DEPTH => {
            Some((space.id, Some(f.id)))
        }
        _ => None,
    };
    let new_note = match &view {
        _ if notes_cut => None,
        View::Root if accueil => Some("/notes".to_string()),
        View::Space => Some("/notes".to_string()),
        View::Folder(f) => Some(format!("/notes?dossier={}", f.id)),
        _ => None,
    };
    let files = state.config.files.as_ref();
    let quota = match files.filter(|_| !que_les_notes) {
        Some(f) => Some(quota::usage(&state.db, user, f.default_quota_bytes).await?),
        None => None,
    };
    let up = crumbs
        .iter()
        .rev()
        .nth(1)
        .and_then(|crumb| crumb.href.clone())
        .unwrap_or_default();
    let page = ListPage {
        shell: ctx.shell("files").await?,
        installe: files.is_some(),
        enabled: files.is_some() || que_les_notes,
        envoi: files.is_some() && !que_les_notes && !temp,
        convertir: state.config.work_dir.is_some() && !ctx.tools.is_cut("tools"),
        notes_ici: ctx.session.remove(NOTES_ICI).await?.unwrap_or(false),
        max_size: files
            .map(|f| human_size(i64::try_from(f.max_upload_bytes).unwrap_or(i64::MAX)))
            .unwrap_or_default(),
        max_bytes: files.map(|f| f.max_upload_bytes).unwrap_or_default(),
        view: name,
        crumbs,
        up,
        place,
        folders_title: if matches!(view, View::Root) {
            "Espaces et dossiers"
        } else {
            "Dossiers"
        },
        folders: folder_rows,
        vignettes: vignettes_attendues(&sections),
        sections,
        suite,
        neuf,
        filtres,
        sans_filtre,
        compte,
        partout,
        picker_url: format!(
            "/destinations?next={}&note=",
            form_urlencoded::byte_serialize(here.as_bytes()).collect::<String>()
        ),
        here,
        // Le suivi des conversions : celles de l'espace montré (de tous les
        // espaces dans Perso, à la racine et dans Temporaire).
        jobs: crate::tools::panel(&state, user, inside.and(ctx.scope(false))).await?,
        spaces: ctx.spaces.clone(),
        upload_space: space.id,
        upload_folder: match &view {
            View::Folder(f) => Some(f.id),
            _ => None,
        },
        new_folder,
        new_note,
        clear_tag_href: filter_url(&dossier, &q, None, kind),
        chips,
        q,
        tag,
        searching,
        kind,
        dossier,
        search_label,
        quota,
    };
    Ok(web::html(page))
}

/// `/files?dossier=…&q=…&tag=…&type=…` avec les paramètres encodés.
fn filter_url(dossier: &str, q: &str, tag: Option<&str>, kind: Option<&str>) -> String {
    let mut params = form_urlencoded::Serializer::new(String::new());
    params.append_pair("dossier", dossier);
    if !q.is_empty() {
        params.append_pair("q", q);
    }
    if let Some(tag) = tag {
        params.append_pair("tag", tag);
    }
    if let Some(kind) = kind {
        params.append_pair("type", kind);
    }
    format!("/files?{}", params.finish())
}

/// « 2 notes et 1 fichier »
fn compter(notes: usize, files: usize) -> String {
    let nombre = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
    crate::folders::Contents {
        notes: nombre(notes),
        files: nombre(files),
        ..Default::default()
    }
    .describe()
}

/// Les fichiers `ids` que d'autres membres ont envoyés dans un espace partagé
/// du compte : la règle des notes (`notes::auteurs`), pour les fichiers.
async fn auteurs(
    db: &SqlitePool,
    reader: i64,
    ids: &[i64],
) -> AppResult<std::collections::HashMap<i64, Auteur>> {
    let rows = sqlx::query_as(
        "SELECT f.id, u.first_name, u.last_name, u.username, u.avatar_color
             FROM files f
             LEFT JOIN space_access sa ON sa.space_id = f.space_id AND sa.user_id = f.user_id
             LEFT JOIN users u ON u.id = sa.user_id
             WHERE f.id IN (SELECT value FROM json_each(?2)) AND f.expires_at IS NULL
               AND f.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
               AND f.user_id != ?1
               AND (SELECT COUNT(*) FROM space_access WHERE space_id = f.space_id) > 1",
    )
    .bind(reader)
    .bind(serde_json::json!(ids).to_string())
    .fetch_all(db)
    .await?;
    Ok(crate::notes::noms_des_auteurs(rows))
}

/// La racine de l'onglet Fichiers : le dossier de chaque espace (pas les
/// archivés), puis Temporaire et la corbeille. Vue de Perso, la racine montre
/// déjà Perso : il n'a pas de tuile, ses dossiers si (`list` les ajoute).
async fn root_rows(
    ctx: &Ctx,
    db: &SqlitePool,
    all: &[crate::folders::Folder],
    compte: impl Fn(&crate::folders::Contents) -> i64,
) -> AppResult<Vec<FolderRow>> {
    use crate::folders::{Contents, view_url};
    let user = ctx.user.id;
    let mut counts: std::collections::HashMap<i64, Contents> = std::collections::HashMap::new();
    for row in sqlx::query!(
        r#"SELECT space_id, count(*) AS "n!: i64" FROM notes
           WHERE space_id IN (SELECT space_id FROM space_access WHERE user_id = ?) GROUP BY space_id"#,
        user
    )
    .fetch_all(db)
    .await?
    {
        counts.entry(row.space_id).or_default().notes = row.n;
    }
    for row in sqlx::query!(
        r#"SELECT space_id, count(*) AS "n!: i64" FROM files
           WHERE expires_at IS NULL
             AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)
           GROUP BY space_id"#,
        user
    )
    .fetch_all(db)
    .await?
    {
        counts.entry(row.space_id).or_default().files = row.n;
    }
    for folder in all.iter().filter(|f| f.is_top()) {
        counts.entry(folder.space_id).or_default().folders += 1;
    }

    let mut rows: Vec<FolderRow> = ctx
        .spaces
        .iter()
        .filter(|s| !(s.is_overview() && ctx.active.is_overview()))
        .map(|space| {
            let content = counts.get(&space.id).copied().unwrap_or_default();
            FolderRow {
                id: None,
                name: space.nom_complet(),
                href: view_url(&space.slug, None),
                summary: content.describe(),
                count: compte(&content),
                empty: content.is_empty(),
                icon: "folder",
                color: Some(space.color.clone()),
                parent_label: String::new(),
                drop: Some(DropAt {
                    space: space.id,
                    folder: None,
                }),
                picker: None,
                garde: None,
            }
        })
        .collect();
    let waiting = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!: i64" FROM files WHERE user_id = ? AND expires_at IS NOT NULL"#,
        user
    )
    .fetch_one(db)
    .await?;
    // La corbeille : ce qui a été supprimé, dans tous les espaces.
    let trashed = crate::trash::page::count(db, user).await?;
    // La durée de ses propres espaces (Réglages › Données).
    let days = sqlx::query_scalar!("SELECT trash_days FROM users WHERE id = ?", user)
        .fetch_one(db)
        .await?;
    let trash_row = FolderRow {
        id: None,
        name: "Corbeille".into(),
        href: crate::trash::page::PLACE.into(),
        summary: match trashed {
            0 => format!("Vide · ce qui est supprimé y reste {days} jours"),
            1 => format!("1 élément · effacé {days} jours après sa suppression"),
            n => format!("{n} éléments · effacés {days} jours après leur suppression"),
        },
        count: trashed as i64,
        empty: trashed == 0,
        icon: "trash",
        color: None,
        parent_label: String::new(),
        drop: None,
        picker: None,
        garde: None,
    };
    rows.push(FolderRow {
        id: None,
        // La durée est celle du code (`tools::TOOLS_KEEP_SECONDS`).
        name: format!(
            "Temporaire · {}\u{a0}h",
            crate::tools::TOOLS_KEEP_SECONDS / 3600
        ),
        href: "/files?dossier=temporaire".into(),
        summary: if waiting == 0 {
            "Vide · les fichiers déposés dans Convertir, pas encore rangés".into()
        } else {
            format!(
                "{} · effacés 24 heures après leur dépôt",
                Contents {
                    files: waiting,
                    ..Contents::default()
                }
                .describe()
            )
        },
        count: waiting,
        empty: waiting == 0,
        icon: "clock",
        color: None,
        parent_label: String::new(),
        drop: None,
        picker: None,
        garde: None,
    });
    rows.push(trash_row);
    Ok(rows)
}

/// Menu « Convertir » d'un fichier : vide sans outils ; avec ou sans
/// l'extraction de pages d'un PDF (qui demande une saisie).
fn menu(tools: bool, mime: &str, with_pages: bool) -> Vec<(&'static str, &'static str)> {
    if !tools {
        return Vec::new();
    }
    crate::tools::conversions_for(mime)
        .into_iter()
        .filter(|c| with_pages || *c != crate::tools::Conversion::Pages)
        .map(|c| (c.key(), c.label()))
        .collect()
}

#[derive(Deserialize)]
pub struct KeepForm {
    pub(crate) space_id: i64,
    /// Dossier de cet espace où le ranger ; vide : sa racine.
    pub(crate) folder_id: Option<String>,
    /// Page où revenir ; l'onglet Outils sans précision.
    pub(crate) next: Option<String>,
}

/// `POST /files/{id}/keep` : garde dans un espace (et un dossier) un fichier
/// de l'onglet Outils. Il rejoint la liste de cet espace et n'expire plus.
pub async fn keep(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<KeepForm>,
) -> AppResult<Response> {
    let target = ctx.space_by_id(form.space_id).ok_or(AppError::NotFound)?;
    let folder = crate::folders::parse_id(form.folder_id.as_deref())?;
    let folder = keep_in(&state, ctx.user.id, id, target.id, folder).await?;
    let place = place_label(&ctx, &state.db, target, folder).await?;
    ctx.flash_ok(format!("Fichier gardé dans {place}")).await?;
    Ok(see_other(match form.next.as_deref() {
        Some(next) => web::local_path(Some(next)),
        None => "/tools",
    }))
}

/// Garde dans un espace accessible (et un dossier) un fichier de Temporaire.
/// 404 si le fichier n'est pas un fichier de Temporaire du compte ; 413 s'il
/// ne tient pas dans le quota (il se met à compter en quittant Temporaire).
/// Rend le dossier. Aussi pour l'API et le connecteur Claude.
pub(crate) async fn keep_in(
    state: &AppState,
    user: i64,
    id: i64,
    space: i64,
    folder: Option<i64>,
) -> AppResult<Option<i64>> {
    let db = &state.db;
    let mut tx = quota::begin(db).await?;
    sqlx::query_scalar!(
        "SELECT size FROM files WHERE id = ? AND user_id = ? AND expires_at IS NOT NULL",
        id,
        user
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(AppError::NotFound)?;
    let folder = crate::folders::target(&mut *tx, user, space, folder).await?;
    quota::deplacement(&mut tx, user, &[id], space, quota::defaut(state)).await?;
    sqlx::query!(
        "UPDATE files SET space_id = ?, folder_id = ?, expires_at = NULL
         WHERE id = ? AND user_id = ? AND expires_at IS NOT NULL",
        space,
        folder,
        id,
        user
    )
    .execute(&mut *tx)
    .await?;
    conversions_suivent(&mut *tx, id, space).await?;
    tx.commit().await?;
    Ok(folder)
}

/// « École » ou « École / Math » : l'endroit où un élément vient d'être rangé.
pub(crate) async fn place_label(
    ctx: &Ctx,
    db: &SqlitePool,
    space: &Space,
    folder: Option<i64>,
) -> AppResult<String> {
    Ok(match folder {
        Some(_) => {
            let all = crate::folders::all(db, ctx.user.id).await?;
            crate::folders::label(&space.name, &all, folder)
        }
        None => space.name.clone(),
    })
}

#[derive(Deserialize)]
pub struct RenameForm {
    /// La partie avant l'extension (celle-ci ne change pas).
    name: String,
    /// Page où revenir ; l'aperçu du fichier sans précision.
    next: Option<String>,
}

/// `POST /files/{id}/rename` : renomme un fichier, en gardant son extension.
pub async fn rename(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<RenameForm>,
) -> AppResult<Response> {
    let back = match form.next.as_deref() {
        Some(next) => web::local_path(Some(next)).to_string(),
        None => format!("/files/{id}"),
    };
    let Some(name) = rename_to(&state.db, ctx.user.id, id, &form.name).await? else {
        ctx.flash_error("Donne un nom au fichier.").await?;
        return Ok(see_other(&back));
    };
    ctx.flash_ok(format!("Fichier renommé en « {name} »"))
        .await?;
    Ok(see_other(&back))
}

/// Renomme un fichier accessible (404 sinon), en gardant son extension.
/// Rend le nouveau nom, ou `None` si le nom tapé est vide. Aussi pour l'API.
pub(crate) async fn rename_to(
    db: &SqlitePool,
    user: i64,
    id: i64,
    typed: &str,
) -> AppResult<Option<String>> {
    let old = voir(db, user, id).await?.ok_or(AppError::NotFound)?;
    let Some(name) = renamed(&old.name, typed) else {
        return Ok(None);
    };
    let mut tx = verrou::ecrire(db, user, Element::Fichier(id)).await?;
    sqlx::query(concat!(
        "UPDATE files SET name = ?2 WHERE id = ?3 AND ",
        fichier_visible!()
    ))
    .bind(user)
    .bind(&name)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(name))
}

/// Range un fichier accessible (404 sinon) dans un espace accessible et un
/// dossier de cet espace (`None` : sa racine). 413 si la place manque
/// ([`quota::deplacement`]). Rend le dossier. Aussi pour l'API.
pub(crate) async fn move_into(
    state: &AppState,
    user: i64,
    id: i64,
    space: i64,
    folder: Option<i64>,
) -> AppResult<Option<i64>> {
    let mut tx = verrou::ecrire(&state.db, user, Element::Fichier(id)).await?;
    verrou::retirer(&mut *tx, user, Sorte::Fichier, id, Some(space)).await?;
    let folder = crate::folders::target(&mut *tx, user, space, folder).await?;
    quota::deplacement(&mut tx, user, &[id], space, quota::defaut(state)).await?;
    let moved = sqlx::query(concat!(
        "UPDATE files SET space_id = ?2, folder_id = ?3 WHERE id = ?4 AND ",
        fichier_visible!()
    ))
    .bind(user)
    .bind(space)
    .bind(folder)
    .bind(id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if moved == 0 {
        return Err(AppError::NotFound);
    }
    conversions_suivent(&mut *tx, id, space).await?;
    tx.commit().await?;
    Ok(folder)
}

/// Une conversion en cours suit son fichier : son résultat arrivera dans le
/// nouvel espace, à côté de lui (comme pour un dossier déplacé, `folders::move_to`).
/// Celle d'un membre qui n'y a pas accès finit à la racine de l'espace de départ.
/// À appeler dans la transaction qui change l'espace d'un fichier.
pub(crate) async fn conversions_suivent(
    db: impl sqlx::SqliteExecutor<'_>,
    file: i64,
    space: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE jobs SET space_id = ?1 WHERE file_id = ?2 AND status IN ('queued', 'running')
           AND user_id IN (SELECT user_id FROM space_access WHERE space_id = ?1)",
    )
    .bind(space)
    .bind(file)
    .execute(db)
    .await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct MoveForm {
    pub(crate) space_id: i64,
    /// Dossier de cet espace où le ranger ; vide : sa racine.
    pub(crate) folder_id: Option<String>,
    /// Page où revenir : la liste, ou l'aperçu du fichier.
    pub(crate) next: Option<String>,
}

/// `POST /files/{id}/move` : range un fichier dans un espace et un dossier
/// (la racine de l'espace sans dossier). Sa vignette et son grand aperçu le
/// suivent (rangés à côté de lui, sous sa clé, ils ne dépendent ni de
/// l'espace ni du dossier).
pub async fn move_to_space(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<MoveForm>,
) -> AppResult<Response> {
    // L'espace cible doit être accessible à l'utilisateur, le dossier à cet espace.
    let target = ctx.space_by_id(form.space_id).ok_or(AppError::NotFound)?;
    let folder = crate::folders::parse_id(form.folder_id.as_deref())?;
    let folder = match move_into(&state, ctx.user.id, id, target.id, folder).await {
        // Le glisser recharge la page sans lire la réponse : le refus s'y dit.
        Err(AppError::TooLarge(message)) => {
            ctx.flash_error(message).await?;
            return Ok(see_other(match form.next.as_deref() {
                Some(next) => web::local_path(Some(next)),
                None => "/files",
            }));
        }
        autre => autre?,
    };
    let mut message = match folder {
        Some(_) => format!(
            "Fichier rangé dans {}",
            place_label(&ctx, &state.db, target, folder).await?
        ),
        None => format!("Fichier déplacé vers {}", target.name),
    };
    // Un lien de partage dont l'auteur n'a pas accès au nouvel espace ne
    // marche plus : on le dit tout de suite.
    match share::broken_links(&state.db, id).await? {
        0 => {}
        1 => message.push_str(" · 1 lien de partage ne marche plus"),
        n => message.push_str(&format!(" · {n} liens de partage ne marchent plus")),
    }
    ctx.flash_ok(message).await?;
    Ok(see_other(match form.next.as_deref() {
        Some(next) => web::local_path(Some(next)),
        None => "/files",
    }))
}

// ---------------------------------------------------------------------
// Envoi, par morceaux
// ---------------------------------------------------------------------
//
// Un fichier part en morceaux de 50 Mo au plus (frontend/js/files.js) :
// Cloudflare refuse toute requête de plus de 100 Mo, et un morceau raté se
// renvoie seul. Le déroulé :
//   1. `POST /files/uploads?name=…&size=…` ouvre un envoi et renvoie son
//      identifiant ; la taille totale est vérifiée tout de suite ;
//   2. `PUT /files/uploads/{id}?offset=…` ajoute un morceau, dans l'ordre ;
//   3. au dernier morceau, le fichier rejoint la liste (réponse 201).
// Un envoi en cours survit à un redémarrage de dashu ; abandonné, il est
// effacé au bout de 24 heures (`cleanup_stale`). Terminé, il laisse aussi
// longtemps le numéro du fichier (`uploads_finis`) : la réponse 201 a pu se
// perdre, et la même fin redemandée rend le même fichier.

/// Taille maximale d'un morceau, côté serveur. Le navigateur envoie des
/// morceaux de 50 Mo, sous la limite de Cloudflare (100 Mo par requête).
pub const CHUNK_MAX_BYTES: u64 = 64 * 1024 * 1024;
/// Un envoi sans nouvelles depuis plus longtemps est abandonné.
const STALE_UPLOAD_SECONDS: i64 = 24 * 3600;
/// En-tête qui donne au navigateur le nombre d'octets déjà reçus.
pub const RECEIVED_HEADER: &str = "x-upload-received";
/// En-tête de la réponse au dernier morceau : l'identifiant du fichier.
pub const FILE_ID_HEADER: &str = "x-file-id";

/// Fin redemandée d'un envoi dont le fichier n'est plus là.
pub(crate) const GONE: &str =
    "Ce fichier a déjà été reçu ; il est supprimé, ou son espace ne t'est plus accessible.";

/// Envois dont un morceau est en train d'arriver : un seul à la fois par
/// envoi, sinon deux morceaux pourraient s'écrire au même endroit.
pub type Busy = Arc<Mutex<HashSet<String>>>;

struct BusyGuard {
    set: Busy,
    id: String,
}

impl BusyGuard {
    fn take(set: &Busy, id: &str) -> Option<Self> {
        let mut busy = set.lock().unwrap_or_else(|e| e.into_inner());
        busy.insert(id.to_string()).then(|| Self {
            set: set.clone(),
            id: id.to_string(),
        })
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.set
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.id);
    }
}

/// Empreinte des octets déjà reçus d'un envoi, d'un morceau au suivant : leur
/// nombre, et le calcul en cours. Perdue (redémarrage), ou si ce nombre n'est
/// pas celui de la base et du disque, le fichier entier est relu à la fin
/// ([`hash_file`]).
pub type Empreintes = Arc<Mutex<HashMap<String, (u64, Sha256)>>>;
/// Au-delà, on les oublie toutes : elles ne font que gagner du temps.
const EMPREINTES_MAX: usize = 1000;

fn retenir(empreintes: &Empreintes, id: &str, octets: u64, calcul: Sha256) {
    let mut empreintes = empreintes.lock().unwrap_or_else(|e| e.into_inner());
    if empreintes.len() >= EMPREINTES_MAX {
        empreintes.clear();
    }
    empreintes.insert(id.to_string(), (octets, calcul));
}

fn reprendre(empreintes: &Empreintes, id: &str) -> Option<(u64, Sha256)> {
    empreintes
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(id)
}

fn too_large(max: u64) -> AppError {
    AppError::TooLarge(format!(
        "Fichier trop volumineux : {} au plus.",
        human_size(i64::try_from(max).unwrap_or(i64::MAX))
    ))
}

#[derive(Deserialize)]
pub struct StartQuery {
    name: String,
    size: u64,
    /// Espace du fichier ; l'espace actif sans précision.
    space: Option<i64>,
    /// Dossier du fichier (qui donne son espace) ; la racine sans précision.
    folder: Option<i64>,
    /// `1` : fichier de l'onglet Outils, pas encore rangé.
    #[serde(default)]
    tools: u8,
}

/// `POST /files/uploads?name=…&size=…&space=…&folder=…` : ouvre un envoi
/// dans l'espace et le dossier choisis (la racine de l'espace actif par
/// défaut) et renvoie son identifiant.
pub async fn start_upload(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(query): Query<StartQuery>,
) -> AppResult<Response> {
    state.config.files.as_ref().ok_or(AppError::NotFound)?;
    // Un fichier de l'onglet Outils n'a pas de dossier.
    let folder = query.folder.filter(|_| query.tools != 1);
    let (space_id, folder_id) = destination(&ctx, &state.db, query.space, folder).await?;
    let id = open_upload(
        &state,
        ctx.user.id,
        (space_id, folder_id),
        &query.name,
        query.size,
        query.tools == 1,
    )
    .await?;
    Ok((StatusCode::CREATED, id).into_response())
}

/// Où arrive un envoi du site : le dossier demandé, qui donne son espace, sinon
/// la racine de l'espace demandé, sinon celle de l'espace actif. 404 pour ce que
/// le compte ne voit pas.
async fn destination(
    ctx: &Ctx,
    db: &SqlitePool,
    space: Option<i64>,
    folder: Option<i64>,
) -> AppResult<(i64, Option<i64>)> {
    if let Some(id) = folder {
        let folder = crate::folders::find(db, ctx.user.id, id)
            .await?
            .ok_or(AppError::NotFound)?;
        if space.is_some_and(|space| space != folder.space_id) {
            return Err(AppError::NotFound);
        }
        return Ok((folder.space_id, Some(folder.id)));
    }
    Ok(match space {
        Some(id) => (ctx.space_by_id(id).ok_or(AppError::NotFound)?.id, None),
        None => (ctx.active.id, None),
    })
}

/// Ouvre un envoi, dans un espace et un dossier déjà vérifiés, et rend son
/// identifiant. Aussi pour l'API.
pub(crate) async fn open_upload(
    state: &AppState,
    user: i64,
    (space_id, folder_id): (i64, Option<i64>),
    raw_name: &str,
    size: u64,
    for_tools: bool,
) -> AppResult<String> {
    let files = state.config.files.as_ref().ok_or(AppError::NotFound)?;
    if size > files.max_upload_bytes {
        return Err(too_large(files.max_upload_bytes));
    }
    let size = i64::try_from(size).map_err(|_| too_large(files.max_upload_bytes))?;
    if quota::disk_nearly_full(&files.dir).await {
        return Err(quota::disk_full_message());
    }
    let name = clean_name(raw_name);

    let id = web::csrf::random_token();
    let part = part_path(&files.dir, &id);
    if let Some(parent) = part.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .context("dossier des envois")?;
    }
    tokio::fs::File::create(&part)
        .await
        .context("création d'un envoi")?;
    let now = time::now();
    let for_tools = i64::from(for_tools);
    // Quota : la taille annoncée doit tenir avec l'usage, les fichiers de
    // l'onglet Outils et les autres envois ouverts (`quota::reserved`), pour
    // tout envoi, Outils compris. Vérifié et réservé sous verrou d'écriture :
    // deux ouvertures en parallèle ne passent pas à deux.
    let opened = async {
        let mut tx = quota::begin(&state.db).await?;
        if for_tools == 0 {
            quota::arrivee(&mut tx, user, space_id, files.default_quota_bytes).await?;
        }
        let usage = quota::reserved(&mut *tx, user, files.default_quota_bytes).await?;
        if !usage.fits(size) {
            return Err(usage.full());
        }
        sqlx::query!(
            "INSERT INTO uploads (id, user_id, space_id, folder_id, name, size, received, for_tools, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, 0, ?, ?, ?)",
            id,
            user,
            space_id,
            folder_id,
            name,
            size,
            for_tools,
            now,
            now
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok::<_, AppError>(())
    }
    .await;
    if let Err(error) = opened {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(error);
    }
    Ok(id)
}

#[derive(Deserialize)]
pub struct ChunkQuery {
    offset: u64,
    /// `1` : envoi d'une page du site, voir [`arrivee`] (pas l'image collée
    /// dans une note, qui garde son nom et son fichier).
    #[serde(default)]
    site: u8,
    /// Ce que le fichier remplace : « note-12 » ou « fichier-12 ».
    remplace: Option<String>,
}

/// `PUT /files/uploads/{id}?offset=…` : ajoute un morceau. `offset` doit être
/// le nombre d'octets déjà reçus ; sinon la réponse 409 donne le bon dans
/// l'en-tête `x-upload-received`, et le navigateur reprend de là.
pub async fn upload_chunk(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ChunkQuery>,
    body: Body,
) -> AppResult<Response> {
    let site = (query.site == 1).then(|| arrivee::Site::new(&ctx, query.remplace.as_deref()));
    let recu = receive(&state, ctx.user.id, &id, query.offset, body, site.as_ref()).await?;
    if let (Some(site), Received::Done(file_id) | Received::Gone(Some(file_id))) = (&site, &recu)
        && let Some(bilan) = arrivee::bilan(&ctx, &state, *file_id, site).await?
    {
        return Ok((
            StatusCode::CREATED,
            [(FILE_ID_HEADER, file_id.to_string())],
            axum::Json(bilan),
        )
            .into_response());
    }
    Ok(match recu {
        Received::OutOfOrder(received) => out_of_order(received),
        Received::Partial(received) => (
            StatusCode::OK,
            [(RECEIVED_HEADER, received.to_string())],
            "Morceau reçu",
        )
            .into_response(),
        // L'identifiant du fichier : l'éditeur de notes s'en sert pour
        // insérer une image collée.
        Received::Done(file_id) => (
            StatusCode::CREATED,
            [(FILE_ID_HEADER, file_id.to_string())],
            "Fichier reçu",
        )
            .into_response(),
        Received::Gone(_) => (
            StatusCode::GONE,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            format!(r#"<p class="frag-error" role="alert">{GONE}</p>"#),
        )
            .into_response(),
    })
}

/// Ce que donne un morceau reçu.
pub(crate) enum Received {
    /// Ce n'était pas le morceau attendu : reprendre à cet octet.
    OutOfOrder(u64),
    /// Morceau écrit ; octets reçus jusqu'ici.
    Partial(u64),
    /// Dernier morceau : le fichier est rangé, avec cet identifiant. Aussi pour
    /// une fin redemandée dans les 24 heures.
    Done(i64),
    /// Fin redemandée, mais le fichier est supprimé ou n'est plus accessible :
    /// rien n'est recréé. Son numéro, s'il est à la corbeille ou hors d'accès.
    Gone(Option<i64>),
}

/// Le fichier d'un envoi de ce compte déjà terminé ; 404 si l'envoi est inconnu,
/// à un autre, ou fini depuis plus de 24 heures.
async fn deja_fini(db: &SqlitePool, user: i64, id: &str) -> AppResult<Received> {
    let fichier: Option<(Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT f.id, e.file_id FROM uploads_finis e
           LEFT JOIN files f ON f.id = e.file_id
                AND f.space_id IN (SELECT space_id FROM space_access WHERE user_id = e.user_id)
          WHERE e.id = ? AND e.user_id = ? AND e.fini_le >= ?",
    )
    .bind(id)
    .bind(user)
    .bind(time::now() - STALE_UPLOAD_SECONDS)
    .fetch_optional(db)
    .await?;
    match fichier {
        None => Err(AppError::NotFound),
        Some((None, parti)) => Ok(Received::Gone(parti)),
        Some((Some(file_id), _)) => Ok(Received::Done(file_id)),
    }
}

/// Abandonne un envoi ouvert du compte : la ligne et le fichier partiel
/// disparaissent. Aussi pour l'API.
pub(crate) async fn abandon_upload(state: &AppState, user: i64, id: &str) -> AppResult<()> {
    let files = state.config.files.as_ref().ok_or(AppError::NotFound)?;
    if !is_token(id) {
        return Err(AppError::NotFound);
    }
    let Some(_busy) = BusyGuard::take(&state.uploads_busy, id) else {
        return Err(AppError::BadRequest(
            "Un morceau de ce fichier est en cours d'envoi : réessaie dans quelques secondes."
                .into(),
        ));
    };
    let deleted = sqlx::query!("DELETE FROM uploads WHERE id = ? AND user_id = ?", id, user)
        .execute(&state.db)
        .await?
        .rows_affected();
    if deleted == 0 {
        return Err(AppError::NotFound);
    }
    reprendre(&state.empreintes, id);
    let _ = tokio::fs::remove_file(part_path(&files.dir, id)).await;
    Ok(())
}

/// Ajoute un morceau à un envoi du compte. Aussi pour l'API, sans `site` : le
/// fichier garde alors son nom, même déjà pris.
pub(crate) async fn receive(
    state: &AppState,
    user: i64,
    id: &str,
    offset: u64,
    body: Body,
    site: Option<&arrivee::Site>,
) -> AppResult<Received> {
    let files = state.config.files.as_ref().ok_or(AppError::NotFound)?;
    if !is_token(id) {
        return Err(AppError::NotFound);
    }
    let Some(_busy) = BusyGuard::take(&state.uploads_busy, id) else {
        // 503 et non 400 : la première demande finit peut-être de ranger le
        // fichier. Réessayer rendra le bon état, renvoyer tout ferait un double.
        return Err(AppError::Unavailable(
            "Un morceau de ce fichier est déjà en cours d'envoi : attends quelques secondes et réessaie.".into(),
        ));
    };
    let Some(upload) = sqlx::query!(
        "SELECT space_id, folder_id, name, size, received, for_tools FROM uploads WHERE id = ? AND user_id = ?",
        id,
        user
    )
    .fetch_optional(&state.db)
    .await?
    else {
        return deja_fini(&state.db, user, id).await;
    };
    let (size, received) = (upload.size as u64, upload.received as u64);
    if offset != received {
        return Ok(Received::OutOfOrder(received));
    }

    let part = part_path(&files.dir, id);
    let Ok(mut out) = tokio::fs::OpenOptions::new().append(true).open(&part).await else {
        // Fichier partiel disparu : l'envoi ne peut pas reprendre.
        sqlx::query!("DELETE FROM uploads WHERE id = ?", id)
            .execute(&state.db)
            .await?;
        return Err(AppError::BadRequest("Envoi perdu : recommence-le.".into()));
    };
    // Coupure entre l'écriture d'un morceau et l'enregistrement en base : on
    // revient à ce que la base connaît.
    let intact = out.metadata().await?.len() == received;
    if !intact {
        out.set_len(received).await?;
    }
    // Retirée d'ici : elle n'y revient que pour un nombre d'octets enregistré.
    let avant = match reprendre(&state.empreintes, id) {
        _ if received == 0 => Some(Sha256::new()),
        Some((octets, calcul)) if intact && octets == received => Some(calcul),
        _ => None,
    };
    let mut calcul = avant.clone();

    let room = (size - received).min(CHUNK_MAX_BYTES);
    // Quota : les octets sont comptés pendant la réception (jamais d'après
    // Content-Length). D'autres envois ont pu se terminer depuis l'ouverture :
    // la place restante est relue à chaque morceau, octets déjà reçus de cet
    // envoi compris.
    let for_tools = upload.for_tools == 1;
    let quota_room = if for_tools {
        None
    } else {
        let usage = quota::usage(&state.db, user, files.default_quota_bytes).await?;
        Some((
            usage,
            u64::try_from(usage.room() - received as i64).unwrap_or(0),
        ))
    };
    let limit = match quota_room {
        Some((_, left)) => room.min(left),
        None => room,
    };
    let written = match append(body, &mut out, limit, calcul.as_mut()).await {
        Ok(written) => written,
        Err(error) => {
            if let (Receive::TooLarge, Some((usage, left))) = (&error, quota_room)
                && left < room
            {
                // Plafond dépassé : l'envoi s'arrête là, et son fichier
                // partiel disparaît.
                drop(out);
                let _ = tokio::fs::remove_file(&part).await;
                sqlx::query!("DELETE FROM uploads WHERE id = ?", id)
                    .execute(&state.db)
                    .await?;
                return Err(usage.full());
            }
            let _ = out.set_len(received).await;
            if let Some(avant) = avant.filter(|_| received > 0) {
                retenir(&state.empreintes, id, received, avant);
            }
            return Err(match error {
                Receive::TooLarge if room < CHUNK_MAX_BYTES => {
                    AppError::TooLarge("Le fichier est plus gros qu'annoncé.".into())
                }
                Receive::TooLarge => AppError::TooLarge("Morceau trop gros.".into()),
                Receive::Interrupted => AppError::BadRequest("Envoi interrompu.".into()),
                Receive::Disk(error) => {
                    AppError::Internal(anyhow::Error::new(error).context("écriture d'un envoi"))
                }
            });
        }
    };
    out.sync_data().await?;
    drop(out);

    let received = received + written;
    if received < size {
        let (received_db, now) = (received as i64, time::now());
        sqlx::query!(
            "UPDATE uploads SET received = ?, updated_at = ? WHERE id = ?",
            received_db,
            now,
            id
        )
        .execute(&state.db)
        .await?;
        if let Some(calcul) = calcul {
            retenir(&state.empreintes, id, received, calcul);
        }
        return Ok(Received::Partial(received));
    }

    let empreinte = calcul.map(|calcul| (received, calcul));
    let recu = (upload.name.as_str(), empreinte);
    let file_id = finish(state, files, id, recu, user, for_tools, site).await?;
    Ok(Received::Done(file_id))
}

/// Dernier morceau reçu : le fichier partiel prend sa place définitive et
/// rejoint la liste.
async fn finish(
    state: &AppState,
    files: &FilesConfig,
    id: &str,
    (name, empreinte): (&str, Option<(u64, Sha256)>),
    user_id: i64,
    for_tools: bool,
    site: Option<&arrivee::Site>,
) -> AppResult<i64> {
    let part = part_path(&files.dir, id);
    let size = tokio::fs::metadata(&part).await?.len();
    let sha256 = match empreinte {
        Some((octets, calcul)) if octets == size => to_hex(&calcul.finalize()),
        _ => hash_file(part.clone())
            .await
            .context("empreinte d'un fichier reçu")?,
    };
    let size = size as i64;

    let contenu = Contenu::nouveau();
    let key = contenu.cle();
    let dest = contenu.chemin(files);
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::rename(&part, &dest)
        .await
        .context("mise en place d'un fichier reçu")?;

    let mime = mime_for(name);
    let now = time::now();
    // Déposé dans Convertir : pas encore rangé, effacé au bout de 24 heures.
    let expires_at = for_tools.then_some(now + crate::tools::TOOLS_KEEP_SECONDS);
    let saved = async {
        // Verrou d'écriture pris d'entrée : l'usage relu ici ne peut pas
        // changer avant l'enregistrement (deux envois en parallèle).
        let mut tx = quota::begin(&state.db).await?;
        // L'espace (ou le dossier) a pu être quitté, supprimé ou retiré depuis
        // le début de l'envoi, ou pendant ce morceau : sa place est relue ici, et
        // on ne range que dans ce qui reste accessible.
        let (space_id, folder_id): (i64, Option<i64>) =
            sqlx::query_as("SELECT space_id, folder_id FROM uploads WHERE id = ?")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(AppError::NotFound)?;
        crate::folders::target(&mut *tx, user_id, space_id, folder_id).await?;
        if !for_tools {
            quota::arrivee(&mut tx, user_id, space_id, files.default_quota_bytes).await?;
            let usage = quota::usage(&mut *tx, user_id, files.default_quota_bytes).await?;
            if !usage.fits(size) {
                return Ok(Err(usage));
            }
        }
        let (name, lecture_seule) = match site {
            Some(site) if !for_tools => {
                let lieu = (space_id, folder_id);
                arrivee::placer(state, &mut tx, user_id, lieu, name, site).await?
            }
            _ => (name.to_string(), false),
        };
        let file_id = sqlx::query!(
            "INSERT INTO files (user_id, space_id, folder_id, name, mime, size, sha256, storage_key, expires_at, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            user_id,
            space_id,
            folder_id,
            name,
            mime,
            size,
            sha256,
            key,
            expires_at,
            now,
            now
        )
        .execute(&mut *tx)
        .await?
        .last_insert_rowid();
        if lecture_seule {
            sqlx::query("UPDATE files SET lecture_seule = 1 WHERE id = ?")
                .bind(file_id)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query!("DELETE FROM uploads WHERE id = ?", id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO uploads_finis (id, user_id, file_id, fini_le) VALUES (?, ?, ?, ?)",
        )
        .bind(id)
        .bind(user_id)
        .bind(file_id)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok::<_, AppError>(Ok(file_id))
    }
    .await;
    match saved {
        Ok(Err(usage)) => {
            // Refusé par le quota au dernier moment : rien ne reste, ni le
            // fichier ni l'envoi.
            let _ = tokio::fs::remove_file(&dest).await;
            sqlx::query!("DELETE FROM uploads WHERE id = ?", id)
                .execute(&state.db)
                .await?;
            Err(usage.full())
        }
        Ok(Ok(file_id)) => {
            // La vignette et les règles sont inscrites ici ; la copie du fichier
            // pour le service de conversion se fait ensuite, sans faire attendre
            // l'envoi.
            if let Err(error) =
                crate::tools::enqueue_thumbnail(state, file_id, crate::tools::Copie::Ensuite).await
            {
                tracing::warn!(error = format!("{error:#}"), "demande de vignette");
            }
            // Règles de l'espace (vidéo en MP4, HEIC doublée d'un JPEG). Un
            // fichier de l'onglet Outils n'est encore dans aucun espace.
            if !for_tools
                && let Err(error) = crate::tools::apply_rules(state, user_id, file_id).await
            {
                tracing::warn!(error = format!("{error:?}"), "règles de l'espace");
            }
            Ok(file_id)
        }
        Err(error) => {
            // Le fichier reçu s'en va : l'envoi ne peut plus reprendre.
            let _ = tokio::fs::remove_file(&dest).await;
            sqlx::query!("DELETE FROM uploads WHERE id = ?", id)
                .execute(&state.db)
                .await?;
            Err(error)
        }
    }
}

/// Réponse 409 : le morceau n'est pas celui attendu. Le corps est du HTML
/// (comme un fragment htmx) pour que l'en-tête arrive tel quel au navigateur.
fn out_of_order(received: u64) -> Response {
    (
        StatusCode::CONFLICT,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8".to_string()),
            (
                header::HeaderName::from_static(RECEIVED_HEADER),
                received.to_string(),
            ),
        ],
        r#"<p class="frag-error" role="alert">Morceau inattendu : reprise de l'envoi.</p>"#,
    )
        .into_response()
}

enum Receive {
    TooLarge,
    Interrupted,
    Disk(std::io::Error),
}

impl From<std::io::Error> for Receive {
    fn from(error: std::io::Error) -> Self {
        Self::Disk(error)
    }
}

/// Ajoute le corps de la requête à `out`, au fil de l'eau, `room` octets au
/// plus, et à l'empreinte en cours. Renvoie le nombre d'octets écrits.
async fn append(
    mut body: Body,
    out: &mut tokio::fs::File,
    room: u64,
    mut empreinte: Option<&mut Sha256>,
) -> Result<u64, Receive> {
    let mut written: u64 = 0;
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| Receive::Interrupted)?;
        let Ok(data) = frame.into_data() else {
            continue;
        };
        written += data.len() as u64;
        if written > room {
            return Err(Receive::TooLarge);
        }
        out.write_all(&data).await?;
        if let Some(empreinte) = &mut empreinte {
            empreinte.update(&data);
        }
    }
    out.flush().await?;
    Ok(written)
}

/// Empreinte SHA-256 d'un fichier, lu par blocs de 1 Mo hors du fil
/// asynchrone (un fichier de 2 Go prend quelques secondes).
pub(crate) async fn hash_file(path: PathBuf) -> std::io::Result<String> {
    tokio::task::spawn_blocking(move || {
        use std::io::Read;
        let mut file = std::fs::File::open(path)?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 1 << 20];
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        Ok(to_hex(&hasher.finalize()))
    })
    .await
    .map_err(std::io::Error::other)?
}

/// Efface les envois abandonnés (24 heures sans nouvelles) et les fichiers
/// partiels qu'aucun envoi ne référence plus. Ceux de moins d'une heure sont
/// laissés : un envoi peut être en train de s'ouvrir.
pub async fn cleanup_stale(db: &SqlitePool, config: &FilesConfig) -> anyhow::Result<()> {
    // Fichiers de l'onglet Outils jamais gardés : effacés à leur échéance.
    let now = time::now();
    let expired = sqlx::query_scalar!(
        r#"DELETE FROM files WHERE expires_at IS NOT NULL AND expires_at < ?
           RETURNING storage_key AS "storage_key!""#,
        now
    )
    .fetch_all(db)
    .await?;
    for key in expired {
        remove_stored(config, &key).await;
    }

    // Liens de partage expirés ou révoqués depuis plus de 30 jours.
    let old = now - 30 * 24 * 3600;
    sqlx::query!(
        "DELETE FROM share_links WHERE expires_at < ?1 OR revoked_at < ?1",
        old
    )
    .execute(db)
    .await?;

    let limit = now - STALE_UPLOAD_SECONDS;
    sqlx::query!("DELETE FROM uploads WHERE updated_at < ?", limit)
        .execute(db)
        .await?;
    sqlx::query("DELETE FROM uploads_finis WHERE fini_le < ?")
        .bind(limit)
        .execute(db)
        .await?;
    let live: HashSet<String> = sqlx::query_scalar!(r#"SELECT id AS "id!" FROM uploads"#)
        .fetch_all(db)
        .await?
        .into_iter()
        .collect();

    let Ok(mut entries) = tokio::fs::read_dir(config.dir.join(INCOMING)).await else {
        return Ok(());
    };
    let recent = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    while let Some(entry) = entries.next_entry().await? {
        let path = entry.path();
        let id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let young = entry
            .metadata()
            .await
            .and_then(|m| m.modified())
            .is_ok_and(|modified| modified > recent);
        if !live.contains(id) && !young {
            let _ = tokio::fs::remove_file(&path).await;
        }
    }
    Ok(())
}

/// Nettoyage des envois abandonnés : au démarrage, puis toutes les heures.
pub fn spawn_cleanup(state: AppState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            tick.tick().await;
            if let Some(files) = &state.config.files
                && let Err(error) = cleanup_stale(&state.db, files).await
            {
                tracing::warn!(error = format!("{error:#}"), "nettoyage des envois");
            }
            if let Some(files) = &state.config.files {
                let mut empreintes = state.empreintes.lock().unwrap_or_else(|e| e.into_inner());
                empreintes.retain(|id, _| part_path(&files.dir, id).exists());
            }
        }
    });
}

/// Fichier partiel d'un envoi : `<dossier>/.envois/<id>.part`.
pub(crate) fn part_path(dir: &FsPath, id: &str) -> PathBuf {
    dir.join(INCOMING).join(format!("{id}.part"))
}

/// Vrai pour un identifiant tel que dashu les fabrique : 64 caractères
/// hexadécimaux. Rien d'autre ne peut donc atteindre un chemin.
pub(crate) fn is_token(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

// ---------------------------------------------------------------------
// Téléchargement et suppression
// ---------------------------------------------------------------------

/// `GET /files/{id}/download`
pub async fn download(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let files = state.config.files.as_ref().ok_or(AppError::NotFound)?;
    let row = voir(&state.db, ctx.user.id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    attachment_response(files, &row.name, row.size, &row.contenu).await
}

/// Un fichier servi en téléchargement, jamais comme une page : type
/// générique, `Content-Disposition: attachment`, CSP `sandbox`, pas de cache
/// partagé. Aussi pour un lien de partage (`share`).
pub(crate) async fn attachment_response(
    files: &FilesConfig,
    name: &str,
    size: i64,
    contenu: &Contenu,
) -> AppResult<Response> {
    let file = tokio::fs::File::open(contenu.chemin(files))
        .await
        .context("fichier absent du disque")?;

    let mut response = Body::from_stream(tokio_util::io::ReaderStream::new(file)).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(size));
    headers.insert(header::CONTENT_DISPOSITION, attachment(name));
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(FILE_CSP),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    Ok(response)
}

#[derive(Deserialize)]
pub struct DeleteForm {
    /// Page où revenir (l'onglet Outils) ; la liste sans précision.
    pub(crate) next: Option<String>,
}

/// `POST /files/{id}/note` : le fichier Markdown devient une note (voir
/// [`en_note`]) ; un refus s'affiche sur la page du fichier.
pub async fn to_note(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    match en_note::en_note(&state, crate::trash::Who::site(ctx.user.id), id).await {
        Ok(fait) => {
            let message = if fait.deja_fait {
                "Ce fichier est déjà devenu une note".to_string()
            } else {
                format!(
                    "Le fichier est devenu une note ; l'original reste {} jours dans la corbeille",
                    fait.jours
                )
            };
            ctx.flash_link(
                "ok",
                &message,
                crate::trash::page::PLACE,
                "Ouvrir la corbeille",
            )
            .await?;
            Ok(see_other(&format!("/notes/{}", fait.note)))
        }
        Err(en_note::Echec::Interne(error)) => Err(error.into()),
        Err(en_note::Echec::NotFound) => Err(AppError::NotFound),
        Err(en_note::Echec::Protege(message)) => Err(AppError::Protege(message)),
        Err(
            en_note::Echec::Mauvais(message)
            | en_note::Echec::Gros(message)
            | en_note::Echec::Conflit(message),
        ) => {
            ctx.flash_error(message).await?;
            Ok(see_other(&format!("/files/{id}")))
        }
        // La page du fichier dit déjà pourquoi.
        Err(en_note::Echec::Partage) => Ok(see_other(&format!("/files/{id}"))),
    }
}

/// `POST /files/{id}/copier` : une copie du fichier dans Perso, au nom de ce
/// compte (et dans son quota). L'original ne change pas.
pub async fn copier(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let user = ctx.user.id;
    let source = voir(&state.db, user, id)
        .await?
        .filter(|f| f.expires_at.is_none())
        .ok_or(AppError::NotFound)?;
    let perso = ctx
        .spaces
        .iter()
        .find(|s| s.is_overview())
        .ok_or(AppError::NotFound)?;
    // Dans sa propre tâche : si le navigateur s'en va, la copie se termine ou
    // s'efface quand même.
    let copie = tokio::spawn({
        let (state, perso) = (state.clone(), perso.id);
        async move { copier_dans(&state, user, id, &source, perso).await }
    })
    .await
    .context("copie d'un fichier")??;
    if let Err(error) =
        crate::tools::enqueue_thumbnail(&state, copie, crate::tools::Copie::Ensuite).await
    {
        tracing::warn!(error = format!("{error:#}"), "demande de vignette");
    }
    ctx.flash_ok(format!("Fichier copié dans {}", perso.name))
        .await?;
    Ok(see_other(&crate::spaces::url::prefixed(
        &perso.slug,
        &format!("/files/{copie}"),
    )))
}

/// Copie un fichier dans l'espace `perso` du compte. La place est réservée comme
/// celle d'un envoi ([`open_upload`]) avant d'écrire le premier octet, et la
/// copie se fait dans le dossier des envois : arrêt du serveur compris,
/// [`cleanup_stale`] efface ce qui n'a pas abouti.
async fn copier_dans(
    state: &AppState,
    user: i64,
    id: i64,
    source: &Fichier,
    perso: i64,
) -> AppResult<i64> {
    let files = state.config.files.as_ref().ok_or(AppError::NotFound)?;
    let taille = source.size.unsigned_abs();
    let envoi = open_upload(state, user, (perso, None), &source.name, taille, false).await?;
    let part = part_path(&files.dir, &envoi);
    let contenu = Contenu::nouveau();
    let dest = contenu.chemin(files);
    let copie = async {
        tokio::fs::copy(source.contenu.chemin(files), &part)
            .await
            .context("copie d'un fichier")?;
        if let Some(parent) = dest.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let now = time::now();
        let mut tx = quota::begin(&state.db).await?;
        // La ligne de l'envoi garde la place jusqu'ici ; la copie la prend.
        let reserve = sqlx::query!("DELETE FROM uploads WHERE id = ?", envoi)
            .execute(&mut *tx)
            .await?;
        let copie = sqlx::query(concat!(
            "INSERT INTO files (user_id, space_id, name, mime, size, sha256, storage_key, from_link, created_at, updated_at)
             SELECT ?1, ?2, name, mime, size, sha256, ?3, from_link, ?4, ?4 FROM files WHERE id = ?5 AND ",
            fichier_visible!()
        ))
        .bind(user)
        .bind(perso)
        .bind(contenu.cle())
        .bind(now)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        if reserve.rows_affected() == 0 || copie.rows_affected() == 0 {
            return Err(AppError::NotFound);
        }
        tokio::fs::rename(&part, &dest)
            .await
            .context("mise en place d'une copie")?;
        tx.commit().await?;
        Ok(copie.last_insert_rowid())
    }
    .await;
    if copie.is_err() {
        let _ = tokio::fs::remove_file(&part).await;
        let _ = tokio::fs::remove_file(&dest).await;
        sqlx::query!("DELETE FROM uploads WHERE id = ?", envoi)
            .execute(&state.db)
            .await?;
    }
    copie
}

/// `POST /files/{id}/delete`
pub async fn delete(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<DeleteForm>,
) -> AppResult<Response> {
    // Un fichier rangé part dans la corbeille ; un fichier de Temporaire
    // (onglet Outils, effacé de toute façon au bout de 24 heures) est effacé.
    let temporary = sqlx::query_scalar!(
        r#"DELETE FROM files WHERE id = ? AND expires_at IS NOT NULL AND user_id = ?
           RETURNING storage_key AS "storage_key!""#,
        id,
        ctx.user.id
    )
    .fetch_optional(&state.db)
    .await?;
    let retour = match form.next.as_deref() {
        Some(next) => web::local_path(Some(next)),
        None => "/files",
    };
    match temporary {
        Some(key) => {
            if let Some(files) = &state.config.files {
                remove_stored(files, &key).await;
            }
            ctx.flash_ok("Fichier supprimé").await?;
        }
        None => {
            crate::trash::file(&state.db, crate::trash::Who::site(ctx.user.id), id).await?;
            let days = crate::trash::days_of_file(&state.db, id).await?;
            let nom = crate::trash::nom(&state.db, crate::trash::Kind::File, id).await?;
            ctx.flash_annuler(
                format!("Fichier « {nom} » mis dans la corbeille, pour {days} jours"),
                format!("/settings/trash/fichier/{id}/restore"),
                retour,
            )
            .await?;
        }
    }
    Ok(see_other(retour))
}

// ---------------------------------------------------------------------
// Aperçu
// ---------------------------------------------------------------------

/// Texte montré dans l'aperçu : les 200 premiers Ko.
const TEXT_PREVIEW_BYTES: u64 = 200 * 1024;

#[derive(Template)]
#[template(path = "files/view.html")]
struct ViewPage {
    shell: Shell,
    id: i64,
    /// Lecture seule : ce compte ne modifie pas le fichier, ou choisit si les
    /// autres le modifient.
    verrou: verrou::Etat,
    /// Qui peut le modifier, quand il est en lecture seule pour ce compte.
    mention: String,
    /// Espace du fichier quand il s'ouvre depuis Perso sans en changer.
    space: Option<crate::spaces::SpaceTag>,
    /// Le dossier du fichier (ou Temporaire) : adresse et nom, pour revenir.
    back: String,
    back_label: String,
    /// Adresse de cette page, origine comprise : retour après une action.
    here: String,
    /// Où aller après la suppression du fichier.
    after_delete: String,
    /// Adresse de la fenêtre « Ranger ».
    picker: String,
    /// Le nom sans son extension, et l'extension (renommage).
    stem: String,
    ext: String,
    /// Ses tags, et ceux qui existent déjà (proposés à la saisie).
    tags: Vec<crate::notes::NoteTag>,
    suggestions: Vec<String>,
    /// Le bloc « Partager » (déjà rendu), vide pour un fichier de l'onglet
    /// Outils, qui ne se partage pas.
    share_html: String,
    /// Photo ou vidéo : la phrase qui prévient que le lieu de la prise de vue
    /// peut s'y trouver. Hors du bloc, que chaque action remplace.
    share_note: Option<&'static str>,
    name: String,
    /// « Vidéo · 98 Mo · il y a 2 min »
    meta: String,
    /// Menu « Convertir » : (valeur, libellé), extraction de pages comprise.
    conversions: Vec<(&'static str, &'static str)>,
    /// Fichier de l'onglet Outils pas encore gardé : « encore 23 h ».
    expires: Option<String>,
    /// Copie compressée ou convertie dont l'original existe encore : la
    /// tâche, pour « Remplacer l'original ».
    replace_job: Option<i64>,
    /// Ce que la page montre : `image` (le fichier), `picture` (le grand
    /// aperçu), `pdf` (le lecteur de PDF), `video`, `audio`, `text`,
    /// `markdown`, `pending` (aperçu en préparation) ou `none`.
    show: &'static str,
    /// Vidéo : image affichée avant la lecture. PDF : la première page en
    /// image, montrée le temps que le lecteur se charge.
    poster: bool,
    /// Vidéo .mov d'iPhone (HEVC) : tous les navigateurs ne la lisent pas.
    quicktime: bool,
    /// Fichier Markdown qui peut devenir une note : « Modifier », avec les
    /// jours de garde de l'original dans la corbeille.
    note_days: Option<i64>,
    /// Fichier Markdown qui ne le peut pas : pourquoi.
    reste: Option<String>,
    /// Texte échappé, ou HTML du Markdown nettoyé par ammonia.
    text_html: String,
    truncated: bool,
    icon: &'static str,
}

/// Types que le navigateur affiche tels quels : images bitmap, vidéos, sons.
/// Jamais le HTML, le SVG ni le PDF, qui peuvent contenir du code.
fn inline_safe(mime: &str) -> bool {
    image_sure(mime) || mime.starts_with("video/") || mime.starts_with("audio/")
}

/// Les images que le navigateur affiche telles quelles, sans code dedans.
pub(crate) fn image_sure(mime: &str) -> bool {
    matches!(
        mime,
        "image/jpeg" | "image/png" | "image/gif" | "image/webp"
    )
}

/// Comment `/files/{id}/raw` sert un type : `Content-Type` et
/// `Content-Disposition`. Les types sans code s'affichent dans la page
/// (`<img>`, `<video>`, `<audio>`). Un PDF part comme une simple donnée,
/// lue par le lecteur de PDF (pdf.js, `frontend/pdf.js`) : type générique et
/// `attachment`, le navigateur ne l'affiche jamais lui-même, même ouvert à
/// la main. Le reste n'est pas servi.
fn raw_kind(mime: &str) -> Option<(&str, &'static str)> {
    if inline_safe(mime) {
        Some((mime, "inline"))
    } else if mime == "application/pdf" {
        Some(("application/octet-stream", "attachment"))
    } else {
        None
    }
}

/// Types montrés comme du texte (échappé : un HTML ou un SVG s'y lit, sans
/// jamais s'exécuter).
fn is_text(mime: &str) -> bool {
    mime.starts_with("text/") || mime == "application/json" || mime == "image/svg+xml"
}

#[derive(Deserialize)]
pub struct ViewQuery {
    /// Page d'où l'on a ouvert le fichier, posée par app.js (« Retour à la
    /// bonne place ») : le lien de retour y ramène.
    pub(crate) depuis: Option<String>,
    /// Une note : ouverte par « Prendre des notes » ou « Ouvrir ma note »
    /// (src/notes/mod.rs, edit_page).
    pub(crate) ecrire: Option<String>,
}

/// Une adresse `depuis` acceptée : un chemin de l'app (jamais un autre site),
/// de longueur raisonnable.
pub(crate) fn valid_origin(depuis: Option<&str>) -> Option<&str> {
    depuis.filter(|d| d.len() <= 2000 && web::local_path(Some(d)) == *d)
}

/// `path` avec son paramètre `depuis`, s'il y en a un.
pub(crate) fn with_origin(path: &str, depuis: Option<&str>) -> String {
    match depuis {
        Some(depuis) => format!(
            "{path}?{}",
            form_urlencoded::Serializer::new(String::new())
                .append_pair("depuis", depuis)
                .finish()
        ),
        None => path.to_string(),
    }
}

/// Nom de la page d'où l'on a ouvert un fichier, pour son lien de retour :
/// un endroit de l'onglet Fichiers (avec sa recherche ou son tag), le
/// dashboard, une note… `None` pour l'adresse d'un espace inconnu, d'un
/// dossier ou d'une note disparus : le retour se fait alors au dossier du
/// fichier.
pub(crate) async fn origin_label(
    ctx: &Ctx,
    db: &SqlitePool,
    all: &[crate::folders::Folder],
    depuis: &str,
) -> AppResult<Option<String>> {
    let (path, query) = depuis.split_once('?').unwrap_or((depuis, ""));
    let (space, tail) = match crate::spaces::url::split(path) {
        Some((slug, tail)) => match ctx.spaces.iter().find(|s| s.slug == slug) {
            Some(space) => (space, tail),
            None => return Ok(None),
        },
        None => (&ctx.active, path),
    };
    let params: Vec<(String, String)> = form_urlencoded::parse(query.as_bytes())
        .into_owned()
        .collect();
    let param = |key: &str| {
        params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.trim())
            .filter(|v| !v.is_empty())
    };
    let label = match tail {
        "/files" => {
            let place = match param("dossier") {
                Some("racine") => "Fichiers".to_string(),
                Some("temporaire") => "Temporaire".to_string(),
                Some("espace") => space.name.clone(),
                Some(raw) => {
                    let found = raw
                        .parse::<i64>()
                        .ok()
                        .and_then(|id| all.iter().find(|f| f.id == id && f.space_id == space.id));
                    match found {
                        Some(folder) => crate::folders::label(&space.name, all, Some(folder.id)),
                        None => return Ok(None),
                    }
                }
                None if param("seul") == Some("1") || !space.is_overview() => space.name.clone(),
                None => "Fichiers".to_string(),
            };
            let short = |text: &str| text.chars().take(40).collect::<String>();
            match (param("q"), param("tag")) {
                (Some(q), _) => format!("{place} · « {} »", short(q)),
                (None, Some(tag)) => format!("{place} · #{}", short(tag)),
                _ => place,
            }
        }
        "/" => "Accueil".to_string(),
        "/calendar" => "Agenda".to_string(),
        "/tools" => "Convertir".to_string(),
        other => {
            let note = other
                .strip_prefix("/notes/")
                .and_then(|n| n.parse::<i64>().ok());
            let file = other
                .strip_prefix("/files/")
                .and_then(|n| n.parse::<i64>().ok());
            let title = match (note, file) {
                (Some(id), _) => sqlx::query_scalar!(
                    "SELECT title FROM notes WHERE id = ?2
                       AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)",
                    ctx.user.id,
                    id
                )
                .fetch_optional(db)
                .await?
                .map(|t| crate::notes::cle::cle().titre(id, &t))
                .transpose()?,
                (None, Some(id)) => voir(db, ctx.user.id, id).await?.map(|f| f.name),
                _ => Some("Retour".to_string()),
            };
            match (title, note) {
                (Some(title), Some(id)) => crate::notes::nom_de(db, id, title).await?,
                (Some(title), None) => title,
                (None, _) => return Ok(None),
            }
        }
    };
    Ok(Some(label))
}

/// `GET /files/{id}` : la page d'aperçu d'un fichier.
pub async fn view(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<ViewQuery>,
) -> AppResult<Response> {
    let depuis = valid_origin(query.depuis.as_deref());
    let files = state.config.files.as_ref().ok_or(AppError::NotFound)?;
    let row = voir(&state.db, ctx.user.id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    // Fichier d'un autre espace : il s'ouvre dans le sien (sauf ceux de
    // l'onglet Outils, qui n'appartiennent encore à aucune liste). Depuis
    // Perso, la vue d'ensemble, il s'ouvre sur place, avec la pastille de son
    // espace : le retour ramène à Perso.
    let overview = ctx.active.is_overview();
    if row.space_id != ctx.active.id && row.expires_at.is_none() && !overview {
        let space = ctx.space_by_id(row.space_id).ok_or(AppError::NotFound)?;
        return Ok(see_other(&crate::spaces::url::prefixed(
            &space.slug,
            &with_origin(&format!("/files/{id}"), depuis),
        )));
    }
    let tools = state.config.work_dir.is_some();
    let (verrou, mention) = verrou::page(&state.db, ctx.user.id, Element::Fichier(id)).await?;
    // Pas de « Remplacer l'original » si l'original est à un autre membre.
    let replace_job: Option<i64> = sqlx::query_scalar(concat!(
        "SELECT j.id FROM jobs j JOIN files f ON f.id = j.file_id
          WHERE j.result_file_id = ?2 AND j.user_id = ?1 AND j.status = 'done' AND NOT ",
        verrou::a_un_autre!("f"),
        " ORDER BY j.id DESC LIMIT 1"
    ))
    .bind(ctx.user.id)
    .bind(id)
    .fetch_optional(&state.db)
    .await?;

    let mut text_html = String::new();
    let mut truncated = false;
    let show = match row.mime.as_str() {
        m if inline_safe(m) && m.starts_with("image/") => "image",
        m if m.starts_with("video/") => "video",
        m if m.starts_with("audio/") => "audio",
        // Le lecteur de PDF dessine toutes les pages dans le navigateur : il
        // ne dépend pas du service de conversion.
        "application/pdf" => "pdf",
        "image/heic" | "image/heif" => match (row.preview, row.thumb) {
            (1, _) => "picture",
            (_, 0) if tools => "pending",
            _ => "none",
        },
        m if is_text(m) => {
            let text = read_start(&row.contenu.chemin(files), TEXT_PREVIEW_BYTES).await?;
            truncated = row.size as u64 > TEXT_PREVIEW_BYTES;
            if m == "text/markdown" {
                text_html = crate::notes::markdown::render(&text);
                "markdown"
            } else {
                text_html = web::escape(&text);
                "text"
            }
        }
        _ => "none",
    };

    // Retour à la page d'où l'on vient ; à défaut, au dossier du fichier, ou
    // à Temporaire pour un fichier de l'onglet Outils pas encore rangé.
    let all = crate::folders::all(&state.db, ctx.user.id).await?;
    let origin = match depuis {
        Some(depuis) => origin_label(&ctx, &state.db, &all, depuis)
            .await?
            .map(|label| (depuis.to_string(), label)),
        None => None,
    };
    let (back, back_label) = match origin {
        Some(origin) => origin,
        None if row.expires_at.is_some() => (
            "/files?dossier=temporaire".to_string(),
            "Temporaire".to_string(),
        ),
        // Ouvert sur place depuis Perso : le dossier du fichier dans son
        // espace, vu depuis la racine de Perso.
        None if row.space_id != ctx.active.id => {
            let space = ctx.space_by_id(row.space_id).ok_or(AppError::NotFound)?;
            (
                "/files?dossier=racine".to_string(),
                crate::folders::label(&space.name, &all, row.folder_id),
            )
        }
        None => (
            crate::folders::view_url(&ctx.active.slug, row.folder_id),
            crate::folders::label(&ctx.active.name, &all, row.folder_id),
        ),
    };
    // Cette page, avec sa page d'origine : on y revient après une action
    // (renommer, convertir, ranger) sans perdre le chemin du retour.
    let here = with_origin(&format!("/files/{id}"), depuis);
    // Après une suppression, la page d'où l'on vient (l'onglet Outils pour
    // un fichier pas encore rangé ouvert sans origine).
    let after_delete = if depuis.is_none() && row.expires_at.is_some() {
        "/tools".to_string()
    } else {
        back.clone()
    };
    let (note_days, reste) =
        if row.mime == "text/markdown" && !ctx.tools.is_cut("notes") && !verrou.ferme {
            if verrou.supprimable() {
                reste_fichier(&state, id, &row).await?
            } else {
                (None, Some(en_note::A_UN_AUTRE.to_string()))
            }
        } else {
            (None, None)
        };
    // Pas de bloc « Partager » pour un fichier de Temporaire, ni pour un fichier
    // venu du téléchargeur de liens. En lecture seule pour ce compte, seulement
    // s'il lui reste un lien à couper.
    let share_html = match share::ShareFragment::pour(&state.db, ctx.user.id, id, &row).await? {
        Some(partage) => partage.render().context("bloc de partage")?,
        None => String::new(),
    };
    let page = ViewPage {
        verrou,
        mention,
        shell: ctx.shell("files").await?,
        space: if row.expires_at.is_none() {
            ctx.tag_of(row.space_id)
        } else {
            None
        },
        id,
        back,
        back_label,
        picker: crate::folders::picker_url("fichier", id, Some(&here)),
        here,
        after_delete,
        stem: split_name(&row.name).0.to_string(),
        ext: split_name(&row.name).1.to_string(),
        tags: tags::tags_of(&state.db, ctx.user.id, id).await?,
        share_html,
        share_note: share_note(&row.mime),
        suggestions: crate::notes::all_tag_names(&state.db, ctx.user.id).await?,
        meta: format!(
            "{} · {} · {}",
            kind_label(&row.mime),
            human_size(row.size),
            time::ago(row.updated_at, time::now())
        ),
        conversions: menu(tools, &row.mime, true),
        replace_job,
        expires: row.expires_at.map(|at| {
            format!(
                "Déposé dans Convertir : pas encore rangé, effacé dans {}",
                crate::tools::time_left(at, time::now())
            )
        }),
        show,
        poster: row.preview == 1,
        quicktime: row.mime == "video/quicktime",
        note_days,
        reste,
        text_html,
        truncated,
        icon: icon_for(&row.mime),
        name: row.name,
    };
    Ok(web::html(page))
}

/// Un fichier Markdown sur sa page : les jours de garde de l'original s'il peut
/// devenir une note, sinon la raison.
async fn reste_fichier(
    state: &AppState,
    id: i64,
    row: &Fichier,
) -> AppResult<(Option<i64>, Option<String>)> {
    let raison = match en_note::verifier(state, id, row).await {
        Ok(_) => {
            let jours = crate::trash::days_of_space(&state.db, row.space_id).await?;
            return Ok((Some(jours), None));
        }
        Err(en_note::Echec::Conflit(_)) if row.expires_at.is_some() => {
            "Il est dans Temporaire : garde-le dans un dossier pour le modifier ici.".to_string()
        }
        Err(en_note::Echec::Gros(_)) => format!(
            "Il est trop long pour devenir une note ({}\u{a0}; une note va jusqu'à 200\u{a0}000 caractères). Tu peux le lire ici et le télécharger. Rien n'a été perdu.",
            human_size(row.size).replace(' ', "\u{a0}")
        ),
        Err(en_note::Echec::Mauvais(_)) => {
            "Il n'est pas en UTF-8. Tu peux le télécharger. Rien n'a été perdu.".to_string()
        }
        Err(en_note::Echec::Partage) => {
            "Il est partagé par un lien\u{a0}: retire le lien pour le modifier ici.".to_string()
        }
        Err(en_note::Echec::Conflit(message)) => message,
        Err(echec) => return Err(echec.into()),
    };
    Ok((None, Some(raison)))
}

/// Début d'un fichier, en texte (les octets invalides deviennent « � »).
async fn read_start(path: &FsPath, max: u64) -> AppResult<String> {
    use tokio::io::AsyncReadExt;
    let file = tokio::fs::File::open(path)
        .await
        .context("fichier absent du disque")?;
    let mut bytes = Vec::new();
    file.take(max).read_to_end(&mut bytes).await?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// `GET /files/{id}/raw` : le fichier tel quel, pour `<img>`, `<video>` et
/// `<audio>` (types sans code seulement), et le PDF pour le lecteur de PDF,
/// en simple donnée (voir [`raw_kind`]). Accepte les demandes partielles
/// (`Range`) : sans elles, Safari ne lit pas une vidéo, et on ne peut pas
/// avancer dedans ; pdf.js s'en sert pour montrer les premières pages d'un
/// gros PDF avant la fin du téléchargement.
pub async fn raw(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> AppResult<Response> {
    let files = state.config.files.as_ref().ok_or(AppError::NotFound)?;
    let row = voir(&state.db, ctx.user.id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    raw_response(
        files,
        &headers,
        &row.name,
        &row.mime,
        row.size,
        &row.contenu,
    )
    .await
}

/// Le fichier tel quel (voir [`raw`]), une fois l'accès décidé : aussi pour
/// l'image d'un accès donné dans Messages.
pub(crate) async fn raw_response(
    files: &FilesConfig,
    headers: &HeaderMap,
    name: &str,
    mime: &str,
    size: i64,
    contenu: &Contenu,
) -> AppResult<Response> {
    let (content_type, disposition_kind) = raw_kind(mime).ok_or(AppError::NotFound)?;
    let total = size as u64;
    let wanted = parse_range(
        headers.get(header::RANGE).and_then(|v| v.to_str().ok()),
        total,
    );
    let (status, start, len) = match wanted {
        Wanted::Full => (StatusCode::OK, 0, total),
        Wanted::Part(start, end) => (StatusCode::PARTIAL_CONTENT, start, end - start + 1),
        Wanted::Unsatisfiable => {
            return Ok((
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{total}"))],
            )
                .into_response());
        }
    };

    let path = contenu.chemin(files);
    let mut response = (status, file_body(&path, start, len).await?).into_response();
    let h = response.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_str(content_type)?);
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if status == StatusCode::PARTIAL_CONTENT {
        let range = format!("bytes {start}-{}/{total}", start + len - 1);
        h.insert(header::CONTENT_RANGE, HeaderValue::from_str(&range)?);
    }
    h.insert(
        header::CONTENT_DISPOSITION,
        disposition(disposition_kind, name),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(FILE_CSP),
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=3600"),
    );
    Ok(response)
}

/// `len` octets d'un fichier à partir de `start`, servis en continu.
async fn file_body(path: &FsPath, start: u64, len: u64) -> AppResult<Body> {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let mut file = tokio::fs::File::open(path)
        .await
        .context("fichier absent du disque")?;
    if start > 0 {
        file.seek(std::io::SeekFrom::Start(start)).await?;
    }
    Ok(Body::from_stream(tokio_util::io::ReaderStream::new(
        file.take(len),
    )))
}

/// Partie demandée par l'en-tête `Range`.
#[derive(Debug, PartialEq, Eq)]
pub enum Wanted {
    /// Tout le fichier (pas d'en-tête, ou un en-tête qu'on ne gère pas).
    Full,
    /// Les octets `start` à `end`, inclus.
    Part(u64, u64),
    /// Hors du fichier : réponse 416.
    Unsatisfiable,
}

/// Lit `Range: bytes=…` (une seule plage ; plusieurs : tout le fichier).
pub fn parse_range(header: Option<&str>, total: u64) -> Wanted {
    let Some(spec) = header.and_then(|h| h.trim().strip_prefix("bytes=")) else {
        return Wanted::Full;
    };
    let Some((first, last)) = spec.trim().split_once('-') else {
        return Wanted::Full;
    };
    if spec.contains(',') {
        return Wanted::Full;
    }
    let (first, last) = (first.trim(), last.trim());
    let range = if first.is_empty() {
        // « bytes=-500 » : les 500 derniers octets.
        match last.parse::<u64>() {
            Ok(0) => return Wanted::Unsatisfiable,
            Ok(n) => (total.saturating_sub(n), total.saturating_sub(1)),
            Err(_) => return Wanted::Full,
        }
    } else {
        let Ok(start) = first.parse::<u64>() else {
            return Wanted::Full;
        };
        let end = if last.is_empty() {
            total.saturating_sub(1)
        } else {
            match last.parse::<u64>() {
                Ok(end) => end.min(total.saturating_sub(1)),
                Err(_) => return Wanted::Full,
            }
        };
        (start, end)
    };
    match range {
        (start, end) if total > 0 && start <= end && start < total => Wanted::Part(start, end),
        _ => Wanted::Unsatisfiable,
    }
}

/// Plus de vignettes que cela à la fois : le reste attend le prochain rechargement.
const VIGNETTES_MAX: usize = 30;
/// Une page ne redemande pas ses vignettes plus de ce nombre de fois (une par seconde).
const VIGNETTES_ESSAIS: u32 = 120;

/// Des numéros en adresse : « 3,7,12 ».
fn virgules(ids: &[i64]) -> String {
    ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
}

/// Les fichiers de la liste sans vignette.
fn vignettes_attendues(sections: &[Section]) -> String {
    let ids: Vec<i64> = sections
        .iter()
        .flat_map(|section| &section.rangees)
        .filter_map(|rangee| match rangee {
            Rangee::Fichier(f) if f.vignette_attendue => Some(f.id),
            _ => None,
        })
        .take(VIGNETTES_MAX)
        .collect();
    virgules(&ids)
}

#[derive(Deserialize)]
pub struct VignettesQuery {
    ids: String,
    /// Nombre de fois où la page les a déjà redemandées.
    #[serde(default)]
    n: u32,
}

/// `GET /files/thumbs?ids=3,7&n=0` : la liste redemande chaque seconde, d'un
/// seul appel, les vignettes qui manquaient. Celles qui sont prêtes remplacent
/// l'icône de leur ligne (`hx-swap-oob`) ; le suivi se redemande tant que
/// l'une est en cours de fabrication, dans la limite de [`VIGNETTES_ESSAIS`].
pub async fn thumbs(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(query): Query<VignettesQuery>,
) -> AppResult<Response> {
    let ids: Vec<i64> = query
        .ids
        .split(',')
        .filter_map(|id| id.parse().ok())
        .take(VIGNETTES_MAX)
        .collect();
    // Les tâches avant les fichiers : une vignette rangée entre les deux lectures est alors
    // vue prête. Dans l'autre ordre, elle passait pour abandonnée et l'icône restait.
    let en_cours: HashSet<i64> = sqlx::query_scalar(&format!(
        "SELECT DISTINCT file_id FROM jobs
          WHERE kind = 'thumbnail' AND status IN ('queued', 'running') AND file_id IN ({})",
        virgules(&ids)
    ))
    .fetch_all(&state.db)
    .await?
    .into_iter()
    .collect();
    let mut body = String::new();
    let mut attendues = Vec::new();
    for id in ids {
        // Comme la vignette elle-même : un fichier que le compte ne voit pas n'existe pas.
        match voir(&state.db, ctx.user.id, id).await? {
            Some(file) if file.thumb == 1 => {
                // Même image que `files/_rangees.html`.
                let _ = write!(
                    body,
                    r#"<img id="thumb-{id}" hx-swap-oob="outerHTML" class="file-thumb" src="/files/{id}/thumb" alt="" width="40" height="40" decoding="async">"#
                );
            }
            // Rien à attendre pour une vignette sans tâche en file ni en cours.
            Some(file) if file.thumb == 0 && en_cours.contains(&id) => attendues.push(id),
            _ => {}
        }
    }
    if attendues.is_empty() || query.n >= VIGNETTES_ESSAIS {
        body.push_str(r#"<div id="thumb-poll" hidden></div>"#);
    } else {
        let _ = write!(
            body,
            r#"<div id="thumb-poll" hidden hx-get="/files/thumbs?ids={}&amp;n={}" hx-trigger="every 1s" hx-swap="outerHTML"></div>"#,
            virgules(&attendues),
            query.n + 1
        );
    }
    Ok(axum::response::Html(body).into_response())
}

/// `GET /files/{id}/thumb` : la vignette de la liste.
pub async fn thumb(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    derived_image(&state, ctx.user.id, id, false).await
}

/// `GET /files/{id}/preview` : le grand aperçu (HEIC, PDF, image de vidéo).
pub async fn preview(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    derived_image(&state, ctx.user.id, id, true).await
}

/// Vignette ou grand aperçu : des JPEG fabriqués par le service de
/// conversion, donc sans risque à afficher.
/// Aussi servie par l'API (`/files/{id}/thumb` et `/preview`), pour un compte sans session.
pub(crate) async fn derived_image(
    state: &AppState,
    user: i64,
    id: i64,
    big: bool,
) -> AppResult<Response> {
    let files = state.config.files.as_ref().ok_or(AppError::NotFound)?;
    let row = voir(&state.db, user, id).await?.ok_or(AppError::NotFound)?;
    let ready = if big { row.preview } else { row.thumb };
    if ready != 1 {
        return Err(AppError::NotFound);
    }
    let path = if big {
        row.contenu.apercu(files)
    } else {
        row.contenu.vignette(files)
    };
    jpeg_response(&path).await
}

/// Une vignette ou un grand aperçu du disque, une fois l'accès décidé.
pub(crate) async fn jpeg_response(path: &FsPath) -> AppResult<Response> {
    let len = tokio::fs::metadata(path)
        .await
        .context("aperçu absent du disque")?
        .len();
    let mut response = file_body(path, 0, len).await?.into_response();
    let h = response.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(FILE_CSP),
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=86400"),
    );
    Ok(response)
}

// ---------------------------------------------------------------------
// Stockage
// ---------------------------------------------------------------------

/// Au démarrage : crée le dossier des envois. Un dossier inutilisable
/// n'empêche pas dashu de démarrer : seuls les fichiers sont touchés, et
/// l'erreur est signalée dans les logs. Les envois restés en plan sont
/// effacés plus tard, par `cleanup_stale` : un envoi en cours peut reprendre
/// après un redémarrage (une mise à jour, par exemple).
pub fn prepare_storage(config: &FilesConfig) {
    if let Err(error) = std::fs::create_dir_all(config.dir.join(INCOMING)) {
        tracing::warn!(%error, dir = %config.dir.display(), "dossier des fichiers inutilisable");
    }
}

// ---------------------------------------------------------------------
// Noms, types, tailles
// ---------------------------------------------------------------------

/// Nom affiché du fichier. Le navigateur n'envoie que le nom, mais on ne s'y
/// fie pas : on garde ce qui suit le dernier séparateur, sans caractère de
/// contrôle, et 200 caractères au plus.
pub fn clean_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control())
        .take(NAME_MAX_CHARS)
        .collect();
    let cleaned = cleaned.trim();
    match cleaned {
        "" | "." | ".." => "fichier".into(),
        _ => cleaned.into(),
    }
}

/// Nom et extension (avec son point) : « cours.pdf » -> (« cours », « .pdf »).
/// Sans extension (ou un nom qui commence par un point) : l'extension est vide.
pub fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 && at + 1 < name.len() => name.split_at(at),
        _ => (name, ""),
    }
}

/// Nom d'un fichier renommé : la partie tapée, nettoyée comme à l'envoi, et
/// l'extension d'origine, qui ne change jamais (le type du fichier, tiré de
/// l'extension, non plus). Une extension retapée n'est pas doublée. `None`
/// si la partie tapée est vide.
pub fn renamed(old: &str, typed: &str) -> Option<String> {
    let (_, ext) = split_name(old);
    let base = typed.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut stem: String = base.chars().filter(|c| !c.is_control()).collect();
    if !ext.is_empty() && stem.to_lowercase().ends_with(&ext.to_lowercase()) {
        stem.truncate(stem.len() - ext.len());
    }
    let stem = stem.trim().trim_end_matches('.').trim();
    if stem.is_empty() || stem == "." || stem == ".." {
        return None;
    }
    let room = NAME_MAX_CHARS.saturating_sub(ext.chars().count());
    let stem: String = stem.chars().take(room).collect();
    Some(format!("{}{ext}", stem.trim_end()))
}

/// Type MIME d'après l'extension. Celui annoncé par le navigateur n'est pas
/// utilisé : il ne prouve rien.
pub fn mime_for(name: &str) -> &'static str {
    let ext = name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "heif" => "image/heif",
        "svg" => "image/svg+xml",
        "txt" | "log" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "json" => "application/json",
        "zip" => "application/zip",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" | "opus" => "audio/ogg",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        _ => "application/octet-stream",
    }
}

/// Icône du sprite selon le type, quand il n'y a pas de vignette.
pub fn icon_for(mime: &str) -> &'static str {
    match mime {
        m if m.starts_with("image/") => "file-image",
        m if m.starts_with("video/") => "file-video",
        m if m.starts_with("audio/") => "file-audio",
        "application/zip" => "file-archive",
        "application/json" | "text/html" | "text/csv" => "file-code",
        m if m.contains("spreadsheetml") => "file-sheet",
        "application/pdf" => "file",
        m if m.starts_with("text/")
            || m.contains("wordprocessingml")
            || m.contains("opendocument") =>
        {
            "file"
        }
        _ => "file-blank",
    }
}

/// Libellé court affiché dans la liste.
/// Ce que l'on dit avant de partager une photo ou une vidéo : leur position GPS
/// vit dans le fichier, que le lien donne tel quel (l'original n'est jamais
/// modifié). Rien pour les autres types, le dessin SVG compris.
pub(crate) fn share_note(mime: &str) -> Option<&'static str> {
    match mime {
        "image/svg+xml" => None,
        m if m.starts_with("image/") => {
            Some("Une photo peut contenir le lieu où elle a été prise.")
        }
        m if m.starts_with("video/") => {
            Some("Une vidéo peut contenir le lieu où elle a été filmée.")
        }
        _ => None,
    }
}

pub fn kind_label(mime: &str) -> &'static str {
    match mime {
        "application/pdf" => "PDF",
        "application/zip" => "Archive",
        "text/markdown" => "Markdown",
        m if m.starts_with("image/") => "Image",
        m if m.starts_with("video/") => "Vidéo",
        m if m.starts_with("audio/") => "Audio",
        m if m.starts_with("text/") => "Texte",
        m if m.contains("wordprocessingml")
            || m.contains("opendocument")
            || m == "application/msword" =>
        {
            "Document"
        }
        m if m.contains("spreadsheetml") => "Tableur",
        m if m.contains("presentationml") => "Présentation",
        _ => "Fichier",
    }
}

/// Taille lisible, en français : « 512 o », « 1,5 Mo », « 34 Ko ».
pub fn human_size(bytes: i64) -> String {
    const UNITS: [&str; 4] = ["Ko", "Mo", "Go", "To"];
    if bytes < 1024 {
        return format!("{} o", bytes.max(0));
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let text = if value < 10.0 {
        format!("{value:.1}").replace('.', ",")
    } else {
        format!("{value:.0}")
    };
    let text = text.strip_suffix(",0").unwrap_or(&text).to_string();
    format!("{text} {}", UNITS[unit])
}

/// En-tête `Content-Disposition` d'un téléchargement.
pub(crate) fn attachment(name: &str) -> HeaderValue {
    disposition("attachment", name)
}

/// En-tête `Content-Disposition` : un nom ASCII de secours, puis le vrai nom
/// encodé (RFC 6266), accents compris.
fn disposition(kind: &str, name: &str) -> HeaderValue {
    let fallback: String = name
        .chars()
        .map(|c| {
            if c == ' ' || (c.is_ascii_graphic() && c != '"' && c != '\\') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut encoded = String::with_capacity(name.len() * 3);
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    HeaderValue::from_str(&format!(
        "{kind}; filename=\"{fallback}\"; filename*=UTF-8''{encoded}"
    ))
    .unwrap_or_else(|_| HeaderValue::from_static("attachment"))
}

pub(crate) fn to_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renommer_garde_l_extension() {
        assert_eq!(split_name("cours.pdf"), ("cours", ".pdf"));
        assert_eq!(split_name("archive.tar.gz"), ("archive.tar", ".gz"));
        assert_eq!(split_name(".bashrc"), (".bashrc", ""));
        assert_eq!(split_name("sans-extension"), ("sans-extension", ""));
        assert_eq!(
            renamed("cours.pdf", "  Cours VLAN "),
            Some("Cours VLAN.pdf".into())
        );
        // L'extension retapée n'est pas doublée ; une autre ne change pas le type.
        assert_eq!(renamed("cours.pdf", "vlan.PDF"), Some("vlan.pdf".into()));
        assert_eq!(
            renamed("cours.pdf", "vlan.html"),
            Some("vlan.html.pdf".into())
        );
        assert_eq!(renamed("notes", "idées"), Some("idées".into()));
        assert_eq!(
            renamed("cours.pdf", "../../etc/passwd"),
            Some("passwd.pdf".into())
        );
        assert_eq!(renamed("cours.pdf", "a\u{0}b"), Some("ab.pdf".into()));
        assert_eq!(renamed("cours.pdf", "  "), None);
        assert_eq!(renamed("cours.pdf", ".pdf"), None);
        assert_eq!(renamed("cours.pdf", ".."), None);
        let long = renamed("cours.pdf", &"é".repeat(300)).unwrap();
        assert!(long.ends_with(".pdf") && long.chars().count() == NAME_MAX_CHARS);
    }

    #[test]
    fn noms_nettoyes() {
        assert_eq!(clean_name("rapport.pdf"), "rapport.pdf");
        assert_eq!(clean_name("../../etc/passwd"), "passwd");
        assert_eq!(clean_name("C:\\Users\\moi\\photo.jpg"), "photo.jpg");
        assert_eq!(clean_name("a\u{0}b\nc.txt"), "abc.txt");
        assert_eq!(clean_name(".."), "fichier");
        assert_eq!(clean_name("   "), "fichier");
        assert_eq!(clean_name(&"é".repeat(300)).chars().count(), 200);
    }

    #[test]
    fn types_d_apres_l_extension() {
        assert_eq!(mime_for("Photo.JPG"), "image/jpeg");
        assert_eq!(mime_for("cours.pdf"), "application/pdf");
        assert_eq!(mime_for("page.html"), "text/html");
        assert_eq!(mime_for("sans-extension"), "application/octet-stream");
        assert_eq!(kind_label("image/png"), "Image");
        assert_eq!(kind_label("text/markdown"), "Markdown");
        assert_eq!(kind_label(mime_for("cv.docx")), "Document");
    }

    #[test]
    fn avertissement_de_partage_selon_le_type() {
        let note = |nom: &str| share_note(mime_for(nom));
        assert_eq!(
            note("Photo.JPG"),
            Some("Une photo peut contenir le lieu où elle a été prise.")
        );
        for nom in ["a.png", "a.heic", "a.webp"] {
            assert!(note(nom).unwrap().starts_with("Une photo"), "{nom}");
        }
        for nom in ["a.mp4", "a.mov", "a.webm"] {
            assert!(note(nom).unwrap().starts_with("Une vidéo"), "{nom}");
        }
        for nom in [
            "a.pdf",
            "a.svg",
            "a.mp3",
            "a.txt",
            "a.docx",
            "a.zip",
            "sans-extension",
        ] {
            assert_eq!(note(nom), None, "{nom}");
        }
    }

    #[test]
    fn tailles_en_francais() {
        assert_eq!(human_size(0), "0 o");
        assert_eq!(human_size(512), "512 o");
        assert_eq!(human_size(1024), "1 Ko");
        assert_eq!(human_size(1536), "1,5 Ko");
        assert_eq!(human_size(34 * 1024), "34 Ko");
        assert_eq!(human_size(2048 * 1024 * 1024), "2 Go");
    }

    #[test]
    fn nom_de_telechargement_encode() {
        let value = attachment("Résumé \"final\".pdf");
        assert_eq!(
            value.to_str().unwrap(),
            "attachment; filename=\"R_sum_ _final_.pdf\"; filename*=UTF-8''R%C3%A9sum%C3%A9%20%22final%22.pdf"
        );
    }

    #[test]
    fn plages_demandees() {
        assert_eq!(parse_range(None, 100), Wanted::Full);
        assert_eq!(parse_range(Some("bytes=0-"), 100), Wanted::Part(0, 99));
        assert_eq!(parse_range(Some("bytes=10-19"), 100), Wanted::Part(10, 19));
        assert_eq!(parse_range(Some("bytes=90-500"), 100), Wanted::Part(90, 99));
        assert_eq!(parse_range(Some("bytes=-30"), 100), Wanted::Part(70, 99));
        assert_eq!(parse_range(Some("bytes=-300"), 100), Wanted::Part(0, 99));
        assert_eq!(parse_range(Some("bytes=100-"), 100), Wanted::Unsatisfiable);
        assert_eq!(parse_range(Some("bytes=20-10"), 100), Wanted::Unsatisfiable);
        assert_eq!(parse_range(Some("bytes=-0"), 100), Wanted::Unsatisfiable);
        assert_eq!(parse_range(Some("bytes=0-1,5-6"), 100), Wanted::Full);
        assert_eq!(parse_range(Some("octets=0-1"), 100), Wanted::Full);
        assert_eq!(parse_range(Some("bytes=0-"), 0), Wanted::Unsatisfiable);
    }
}
