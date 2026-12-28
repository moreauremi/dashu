//! Lecture seule : dans un espace partagé, l'auteur d'une note ou d'un fichier
//! choisit si les autres membres peuvent le modifier (SPEC, « Lecture seule »).
//!
//! Le seul endroit qui décide qui écrit. Tout chemin qui change une note ou un
//! fichier passe par [`verifier`] ou [`ecrire`] ; un dossier, par [`dossier`] ;
//! la corbeille, par [`corbeille`]. L'auteur et le propriétaire de l'espace
//! écrivent toujours : personne ne reste bloqué si l'auteur s'en va.
//!
//! Le seul endroit aussi qui décide qui supprime dans un espace partagé
//! (SPEC, « Supprimer dans un espace partagé ») : l'auteur et le propriétaire
//! de l'espace. Tout chemin qui met à la corbeille, efface, ou sort un élément
//! de l'espace passe par [`retirer`], [`retirer_dossier`] ou [`corbeille`],
//! dans la transaction qui écrit.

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

/// Qui supprime, en SQL : l'élément `$t` est à un autre. Le compte `?1` n'en est
/// pas l'auteur (colonne `$auteur` ; vide, personne ne l'est) et l'espace n'est
/// pas à lui. Toujours faux dans un espace privé.
macro_rules! a_un_autre {
    ($t:literal) => {
        $crate::verrou::a_un_autre!($t, "user_id")
    };
    ($t:literal, $auteur:literal) => {
        concat!(
            "(",
            $t,
            ".",
            $auteur,
            " IS NOT ?1 AND NOT EXISTS (SELECT 1 FROM spaces chez WHERE chez.id = ",
            $t,
            ".space_id AND chez.user_id = ?1))"
        )
    };
}
pub(crate) use a_un_autre;

/// La règle, en SQL : l'élément `$t` (une ligne de `notes` ou de `files`) est
/// en lecture seule pour le compte `?1`. La corbeille d'un espace a le même
/// propriétaire que lui : la règle y vaut aussi.
macro_rules! verrouille {
    ($t:literal) => {
        concat!(
            "(",
            $t,
            ".lecture_seule = 1 AND ",
            $crate::verrou::a_un_autre!($t),
            ")"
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
/// pour ce compte : son contenu ne change pas de dossier.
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

/// Les refus de [`retirer`] et de [`retirer_dossier`] : pour l'élément, puis
/// pour un dossier à soi qui contient le travail d'un autre.
type Refus = (&'static str, &'static str);
pub(crate) const SUPPRIMER: Refus = (
    "Seul l'auteur ou le créateur du groupe peut supprimer cet élément.",
    "Ce dossier contient le travail d'un autre membre\u{a0}: seul le créateur du groupe peut le supprimer.",
);
pub(crate) const SORTIR: Refus = (
    "Seul l'auteur ou le créateur du groupe peut sortir cet élément du groupe.",
    "Ce dossier contient le travail d'un autre membre\u{a0}: seul le créateur du groupe peut le sortir du groupe.",
);

/// Ce qui se supprime un par un.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Sorte {
    Note,
    Fichier,
    Tableau,
    Tache,
}

/// Le compte peut-il supprimer cet élément (`vers` : `None`), ou le ranger dans
/// l'espace `vers` ? 404 s'il ne le voit pas, [`AppError::Protege`] s'il est à un
/// autre. Le ranger dans son propre espace ne le retire à personne : permis.
pub(crate) async fn retirer(
    db: impl SqliteExecutor<'_>,
    user: i64,
    sorte: Sorte,
    id: i64,
    vers: Option<i64>,
) -> AppResult<()> {
    let refuse: Option<bool> = sqlx::query_scalar(match sorte {
        Sorte::Note => concat!(
            "SELECT space_id IS NOT ?3 AND ",
            a_un_autre!("notes"),
            " FROM notes WHERE id = ?2
                AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)"
        ),
        Sorte::Fichier => concat!(
            "SELECT space_id IS NOT ?3 AND ",
            a_un_autre!("files"),
            " FROM files WHERE id = ?2 AND ",
            fichier_visible!()
        ),
        Sorte::Tableau => concat!(
            "SELECT space_id IS NOT ?3 AND ",
            a_un_autre!("tableaux", "created_by"),
            " FROM tableaux WHERE id = ?2
                AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)"
        ),
        Sorte::Tache => concat!(
            "SELECT space_id IS NOT ?3 AND ",
            a_un_autre!("tasks"),
            " FROM tasks WHERE id = ?2
                AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)"
        ),
    })
    .bind(user)
    .bind(id)
    .bind(vers)
    .fetch_optional(db)
    .await?;
    let refus = if vers.is_some() { SORTIR } else { SUPPRIMER };
    match refuse {
        None => Err(AppError::NotFound),
        Some(true) => Err(AppError::Protege(refus.0.into())),
        Some(false) => Ok(()),
    }
}

/// Parmi ces tâches ou ces tableaux que le compte voit déjà, ceux qu'il ne
/// supprime pas : les pages n'y montrent pas le bouton.
pub(crate) async fn aux_autres(
    db: impl SqliteExecutor<'_>,
    user: i64,
    sorte: Sorte,
    ids: &[i64],
) -> AppResult<HashSet<i64>> {
    let sql = match sorte {
        Sorte::Tableau => concat!(
            "SELECT id FROM tableaux WHERE id IN (SELECT value FROM json_each(?2)) AND ",
            a_un_autre!("tableaux", "created_by")
        ),
        Sorte::Tache => concat!(
            "SELECT id FROM tasks WHERE id IN (SELECT value FROM json_each(?2)) AND ",
            a_un_autre!("tasks")
        ),
        // Leur [`Etat`] le dit déjà.
        Sorte::Note | Sorte::Fichier => return Ok(HashSet::new()),
    };
    let ids: Vec<i64> = sqlx::query_scalar(sql)
        .bind(user)
        .bind(serde_json::to_string(ids)?)
        .fetch_all(db)
        .await?;
    Ok(ids.into_iter().collect())
}

/// Dans les espaces rejoints, les dossiers que le compte ne supprime pas avec
/// leur contenu : vrai si le dossier lui-même est à un autre, faux si c'est ce
/// qu'il contient, à n'importe quel niveau. Le `+` : par l'index des espaces,
/// jamais par celui des dossiers de tous les comptes.
pub(crate) async fn dossiers(
    db: impl SqliteExecutor<'_>,
    user: i64,
) -> AppResult<HashMap<i64, bool>> {
    let rows: Vec<(i64, bool)> = sqlx::query_as(concat!(
        "WITH RECURSIVE rejoint(id) AS (SELECT space_id FROM space_members WHERE user_id = ?1),
         touche(id) AS (
           SELECT d.id FROM folders d WHERE d.space_id IN (SELECT id FROM rejoint) AND ",
        a_un_autre!("d"),
        " UNION SELECT n.folder_id FROM notes n
             WHERE n.space_id IN (SELECT id FROM rejoint) AND +n.folder_id IS NOT NULL AND ",
        a_un_autre!("n"),
        " UNION SELECT f.folder_id FROM files f
             WHERE f.space_id IN (SELECT id FROM rejoint) AND +f.folder_id IS NOT NULL AND ",
        a_un_autre!("f"),
        " UNION SELECT p.parent_id FROM touche t JOIN folders p ON p.id = t.id
             WHERE p.parent_id IS NOT NULL
         )
         SELECT d.id, ",
        a_un_autre!("d"),
        " FROM touche t JOIN folders d ON d.id = t.id"
    ))
    .bind(user)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().collect())
}

/// Le compte peut-il retirer ce dossier, qu'il voit déjà ? Avec son contenu
/// (`contenu`), tout doit être à lui ; sans, le dossier seulement.
pub(crate) async fn retirer_dossier(
    db: impl SqliteExecutor<'_>,
    user: i64,
    folder: i64,
    contenu: bool,
    refus: Refus,
) -> AppResult<()> {
    match dossiers(db, user).await?.get(&folder) {
        Some(true) => Err(AppError::Protege(refus.0.into())),
        Some(false) if contenu => Err(AppError::Protege(refus.1.into())),
        _ => Ok(()),
    }
}

/// Dans les corbeilles que le compte voit, les opérations (`trash_op`) qui ont
/// emporté un élément d'un autre : il ne les efface pas. Vrai : l'un d'eux est en
/// lecture seule pour lui, il ne les restaure pas non plus.
pub(crate) async fn corbeille(
    db: impl SqliteExecutor<'_>,
    user: i64,
) -> sqlx::Result<HashMap<i64, bool>> {
    let ops: Vec<(i64, bool)> = sqlx::query_as(concat!(
        "SELECT op, max(seule) FROM (
         SELECT n.trash_op AS op, n.lecture_seule AS seule
           FROM notes n JOIN trash_access a ON a.trash_id = n.space_id
          WHERE a.user_id = ?1 AND n.trash_op IS NOT NULL AND ",
        a_un_autre!("n"),
        " UNION ALL
         SELECT f.trash_op, f.lecture_seule
           FROM files f JOIN trash_access a ON a.trash_id = f.space_id
          WHERE a.user_id = ?1 AND f.trash_op IS NOT NULL AND ",
        a_un_autre!("f"),
        " UNION ALL
         SELECT d.trash_op, 0
           FROM folders d JOIN trash_access a ON a.trash_id = d.space_id
          WHERE a.user_id = ?1 AND d.trash_op IS NOT NULL AND ",
        a_un_autre!("d"),
        ") GROUP BY op"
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

impl Etat {
    /// Ce compte peut le supprimer et le sortir de l'espace : ceux qui
    /// choisissent (l'auteur, le propriétaire), et chacun chez soi.
    pub fn supprimable(&self) -> bool {
        !self.partage || self.choix.is_some()
    }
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
    let sql = match element {
        Element::Note(_) => {
            "SELECT u.id, u.first_name, u.last_name, u.id = s.user_id
               FROM notes t JOIN spaces s ON s.id = t.space_id
               JOIN users u ON u.id IN (t.user_id, s.user_id)
              WHERE t.id = ? AND u.id IN (SELECT user_id FROM space_access WHERE space_id = s.id)"
        }
        Element::Fichier(_) => {
            "SELECT u.id, u.first_name, u.last_name, u.id = s.user_id
               FROM files t JOIN spaces s ON s.id = t.space_id
               JOIN users u ON u.id IN (t.user_id, s.user_id)
              WHERE t.id = ? AND u.id IN (SELECT user_id FROM space_access WHERE space_id = s.id)"
        }
    };
    let personnes: Vec<(i64, String, String, bool)> =
        sqlx::query_as(sql).bind(element.id()).fetch_all(db).await?;
    // Le prénom suffit ; le nom entier si l'auteur et le propriétaire ont le même.
    let meme = personnes.len() == 2 && personnes[0].1 == personnes[1].1;
    let (mut auteur, mut proprietaire) = (None, String::new());
    for (id, prenom, nom, chez_lui) in personnes {
        let nom = if prenom.is_empty() || meme {
            nom_du_compte(db, id, &prenom, &nom).await?
        } else {
            prenom
        };
        if chez_lui {
            proprietaire = nom;
        } else {
            auteur = Some(nom);
        }
    }
    let qui = match auteur {
        Some(auteur) => format!("{auteur} ou {proprietaire}"),
        None => proprietaire,
    };
    Ok((etat, format!("Modifiable seulement par {qui}.")))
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
