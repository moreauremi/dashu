//! Lecture seule : dans un espace partagé, l'auteur d'une note ou d'un fichier
//! choisit si les autres membres peuvent le modifier (SPEC, « Lecture seule »).
//!
//! Le seul endroit qui décide qui écrit. Tout chemin qui change une note ou un
//! fichier passe par [`verifier`] ou [`ecrire`] ; un dossier, par [`dossier`] ;
//! la corbeille, par [`corbeille`]. L'auteur et le propriétaire de l'espace
//! écrivent toujours : personne ne reste bloqué si l'auteur s'en va.

use std::collections::{HashMap, HashSet};

use axum::extract::{Path, State};
use axum::response::Response;
use serde::Deserialize;
use sqlx::{Sqlite, SqliteExecutor, SqlitePool, Transaction};

use crate::AppState;
use crate::auth::session::Ctx;
use crate::files::fichier_visible;
use crate::spaces::nom_du_compte;
use crate::web::{self, AppError, AppResult, see_other};

/// La règle, en SQL : l'élément `$t` (une ligne de `notes` ou de `files`) est
/// en lecture seule pour le compte `?1`. La corbeille d'un espace a le même
/// propriétaire que lui : la règle y vaut aussi.
macro_rules! verrouille {
    ($t:literal) => {
        concat!(
            "(",
            $t,
            ".lecture_seule = 1 AND ",
            $t,
            ".user_id != ?1 AND NOT EXISTS (SELECT 1 FROM spaces chez WHERE chez.id = ",
            $t,
            ".space_id AND chez.user_id = ?1))"
        )
    };
}
pub(crate) use verrouille;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Element {
    Note(i64),
    Fichier(i64),
}

impl Element {
    fn id(self) -> i64 {
        match self {
            Self::Note(id) | Self::Fichier(id) => id,
        }
    }

    fn refus(self) -> AppError {
        AppError::Protege(match self {
            Self::Note(_) => "Cette note est en lecture seule\u{a0}: seul son auteur ou le propriétaire de l'espace peut la modifier.",
            Self::Fichier(_) => "Ce fichier est en lecture seule\u{a0}: seul son auteur ou le propriétaire de l'espace peut le modifier.",
        }.into())
    }
}

/// Le compte peut-il changer cet élément ? 404 s'il ne le voit pas, qu'il
/// existe ou non ; [`AppError::Protege`] s'il est en lecture seule pour lui.
pub(crate) async fn verifier(
    db: impl SqliteExecutor<'_>,
    user: i64,
    element: Element,
) -> AppResult<()> {
    let ferme: Option<bool> = sqlx::query_scalar(match element {
        Element::Note(_) => concat!(
            "SELECT ",
            verrouille!("notes"),
            " FROM notes WHERE id = ?2
                AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)"
        ),
        Element::Fichier(_) => concat!(
            "SELECT ",
            verrouille!("files"),
            " FROM files WHERE id = ?2 AND ",
            fichier_visible!()
        ),
    })
    .bind(user)
    .bind(element.id())
    .fetch_optional(db)
    .await?;
    match ferme {
        None => Err(AppError::NotFound),
        Some(true) => Err(element.refus()),
        Some(false) => Ok(()),
    }
}

/// [`verifier`], puis la transaction où écrire. Le verrou d'écriture est pris
/// d'entrée : la réponse vaut encore au moment d'écrire.
pub(crate) async fn ecrire(
    db: &SqlitePool,
    user: i64,
    element: Element,
) -> AppResult<Transaction<'static, Sqlite>> {
    let mut tx = crate::files::quota::begin(db).await?;
    verifier(&mut *tx, user, element).await?;
    Ok(tx)
}

/// Refuse si le dossier, à tous ses niveaux, garde un élément en lecture seule
/// pour ce compte : le supprimer ou le sortir de l'espace l'emporterait.
pub(crate) async fn dossier(db: impl SqliteExecutor<'_>, user: i64, folder: i64) -> AppResult<()> {
    let ferme: bool = sqlx::query_scalar(concat!(
        "WITH RECURSIVE dessous(id) AS (
           SELECT ?2 UNION SELECT f.id FROM folders f JOIN dessous d ON f.parent_id = d.id
         )
         SELECT EXISTS (SELECT 1 FROM notes n WHERE n.folder_id IN (SELECT id FROM dessous) AND ",
        verrouille!("n"),
        ") OR EXISTS (SELECT 1 FROM files f WHERE f.folder_id IN (SELECT id FROM dessous) AND ",
        verrouille!("f"),
        ")"
    ))
    .bind(user)
    .bind(folder)
    .fetch_one(db)
    .await?;
    if ferme {
        return Err(AppError::Protege(DOSSIER.into()));
    }
    Ok(())
}

pub(crate) const DOSSIER: &str = "Ce dossier contient une note ou un fichier en lecture seule\u{a0}: seul son auteur ou le propriétaire de l'espace peut l'emporter.";

pub(crate) const CORBEILLE: &str = "Lecture seule\u{a0}: seul l'auteur ou le propriétaire de l'espace peut restaurer ou effacer cet élément.";

/// Dans les corbeilles que le compte voit, les opérations (`trash_op`) qui ont
/// emporté un élément en lecture seule pour lui : il ne les restaure pas et ne
/// les efface pas.
pub(crate) async fn corbeille(
    db: impl SqliteExecutor<'_>,
    user: i64,
) -> sqlx::Result<HashSet<i64>> {
    let ops: Vec<i64> = sqlx::query_scalar(concat!(
        "SELECT n.trash_op FROM notes n JOIN trash_access a ON a.trash_id = n.space_id
          WHERE a.user_id = ?1 AND n.trash_op IS NOT NULL AND ",
        verrouille!("n"),
        " UNION
         SELECT f.trash_op FROM files f JOIN trash_access a ON a.trash_id = f.space_id
          WHERE a.user_id = ?1 AND f.trash_op IS NOT NULL AND ",
        verrouille!("f")
    ))
    .bind(user)
    .fetch_all(db)
    .await?;
    Ok(ops.into_iter().collect())
}

// ---------------------------------------------------------------------
// Le réglage, et ce que les pages en montrent
// ---------------------------------------------------------------------

/// Ce qu'une page montre d'un élément. Rien, dans un espace privé.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Etat {
    /// Dans un espace à plusieurs : le supprimer le retire aussi aux autres.
    pub partage: bool,
    /// Un autre l'a mis en lecture seule : ce compte ne le modifie pas.
    pub ferme: bool,
    /// Le compte choisit ; vrai : il a choisi « Lecture seule pour les autres ».
    pub choix: Option<bool>,
}

const NOTES: &str = "SELECT t.id, t.lecture_seule, t.user_id = ?1 OR s.user_id = ?1
       FROM notes t JOIN spaces s ON s.id = t.space_id
      WHERE t.id IN (SELECT value FROM json_each(?2))
        AND EXISTS (SELECT 1 FROM space_members m WHERE m.space_id = t.space_id)";
/// Un fichier de Temporaire n'est vu que de son auteur : rien à régler.
const FICHIERS: &str = "SELECT t.id, t.lecture_seule, t.user_id = ?1 OR s.user_id = ?1
       FROM files t JOIN spaces s ON s.id = t.space_id
      WHERE t.id IN (SELECT value FROM json_each(?2)) AND t.expires_at IS NULL
        AND EXISTS (SELECT 1 FROM space_members m WHERE m.space_id = t.space_id)";

/// L'état d'éléments que le compte voit déjà.
async fn etats(
    db: impl SqliteExecutor<'_>,
    user: i64,
    sql: &'static str,
    ids: &[i64],
) -> AppResult<HashMap<i64, Etat>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(i64, bool, bool)> = sqlx::query_as(sql)
        .bind(user)
        .bind(serde_json::to_string(ids)?)
        .fetch_all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(id, seule, decide)| {
            let etat = Etat {
                partage: true,
                ferme: seule && !decide,
                choix: decide.then_some(seule),
            };
            (id, etat)
        })
        .collect())
}

pub(crate) async fn notes(
    db: impl SqliteExecutor<'_>,
    user: i64,
    ids: &[i64],
) -> AppResult<HashMap<i64, Etat>> {
    etats(db, user, NOTES, ids).await
}

pub(crate) async fn fichiers(
    db: impl SqliteExecutor<'_>,
    user: i64,
    ids: &[i64],
) -> AppResult<HashMap<i64, Etat>> {
    etats(db, user, FICHIERS, ids).await
}

async fn etat(db: impl SqliteExecutor<'_>, user: i64, element: Element) -> AppResult<Etat> {
    let id = element.id();
    let mut etats = match element {
        Element::Note(_) => notes(db, user, &[id]).await?,
        Element::Fichier(_) => fichiers(db, user, &[id]).await?,
    };
    Ok(etats.remove(&id).unwrap_or_default())
}

/// Pour la page de l'élément : son état, et la phrase qui dit aux autres qui
/// peut le modifier (vide : ils le peuvent aussi).
pub(crate) async fn page(
    db: &SqlitePool,
    user: i64,
    element: Element,
) -> AppResult<(Etat, String)> {
    let etat = etat(db, user, element).await?;
    if !etat.ferme {
        return Ok((etat, String::new()));
    }
    // L'auteur parti de l'espace n'y peut plus rien : on ne le nomme pas.
    let (sql, la) = match element {
        Element::Note(_) => (
            "SELECT u.id, u.first_name, u.last_name, u.id = s.user_id
               FROM notes t JOIN spaces s ON s.id = t.space_id
               JOIN users u ON u.id IN (t.user_id, s.user_id)
              WHERE t.id = ? AND u.id IN (SELECT user_id FROM space_access WHERE space_id = s.id)",
            "la",
        ),
        Element::Fichier(_) => (
            "SELECT u.id, u.first_name, u.last_name, u.id = s.user_id
               FROM files t JOIN spaces s ON s.id = t.space_id
               JOIN users u ON u.id IN (t.user_id, s.user_id)
              WHERE t.id = ? AND u.id IN (SELECT user_id FROM space_access WHERE space_id = s.id)",
            "le",
        ),
    };
    let personnes: Vec<(i64, String, String, bool)> =
        sqlx::query_as(sql).bind(element.id()).fetch_all(db).await?;
    let (mut auteur, mut proprietaire) = (None, String::new());
    for (id, prenom, nom, chez_lui) in personnes {
        let nom = nom_du_compte(db, id, &prenom, &nom).await?;
        if chez_lui {
            proprietaire = nom;
        } else {
            auteur = Some(nom);
        }
    }
    let qui = match auteur {
        Some(auteur) => {
            format!("Seul son auteur ({auteur}) ou le propriétaire de l'espace ({proprietaire})")
        }
        None => format!("Seul le propriétaire de l'espace ({proprietaire})"),
    };
    Ok((etat, format!("{qui} peut {la} modifier.")))
}

#[derive(Deserialize)]
pub struct Reglage {
    /// `oui` : lecture seule pour les autres ; `non` : ils peuvent modifier.
    seule: String,
    /// Page où revenir ; celle de l'élément sans précision.
    next: Option<String>,
}

/// Enregistre le choix de l'auteur, ou du propriétaire de l'espace.
async fn regler(db: &SqlitePool, user: i64, element: Element, seule: bool) -> AppResult<()> {
    let mut tx = ecrire(db, user, element).await?;
    // `ecrire` laisse passer tout membre quand l'élément est modifiable, et
    // l'état dit si celui-ci décide.
    if etat(&mut *tx, user, element).await?.choix.is_none() {
        return Err(AppError::Protege(
            "Dans un espace partagé, seul l'auteur ou le propriétaire de l'espace choisit qui peut modifier.".into(),
        ));
    }
    sqlx::query(match element {
        Element::Note(_) => "UPDATE notes SET lecture_seule = ? WHERE id = ?",
        Element::Fichier(_) => "UPDATE files SET lecture_seule = ? WHERE id = ?",
    })
    .bind(seule)
    .bind(element.id())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn choisir(
    ctx: &Ctx,
    state: &AppState,
    element: Element,
    form: Reglage,
) -> AppResult<Response> {
    let seule = match form.seule.as_str() {
        "oui" => true,
        "non" => false,
        _ => return Err(AppError::BadRequest("Choix inconnu.".into())),
    };
    regler(&state.db, ctx.user.id, element, seule).await?;
    let ici = match element {
        Element::Note(id) => {
            state.live.doute(id);
            if seule {
                state.live.lecture_seule(&state.db, id).await;
            }
            format!("/notes/{id}")
        }
        Element::Fichier(id) => format!("/files/{id}"),
    };
    ctx.flash_ok(match (element, seule) {
        (Element::Note(_), true) => "Note en lecture seule pour les autres",
        (Element::Fichier(_), true) => "Fichier en lecture seule pour les autres",
        (Element::Note(_), false) => "Les autres peuvent modifier cette note",
        (Element::Fichier(_), false) => "Les autres peuvent modifier ce fichier",
    })
    .await?;
    Ok(see_other(match form.next.as_deref() {
        Some(next) => web::local_path(Some(next)),
        None => &ici,
    }))
}

/// `POST /notes/{id}/lecture-seule`
pub async fn note(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<Reglage>,
) -> AppResult<Response> {
    choisir(&ctx, &state, Element::Note(id), form).await
}

/// `POST /files/{id}/lecture-seule`
pub async fn fichier(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<Reglage>,
) -> AppResult<Response> {
    choisir(&ctx, &state, Element::Fichier(id), form).await
}
