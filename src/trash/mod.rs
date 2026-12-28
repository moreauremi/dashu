//! Corbeille (SPEC, « API complète et corbeille »).
//!
//! Supprimer une note, un fichier, un dossier ou un espace, depuis le site
//! comme depuis l'API, le met de côté (30 jours par défaut) au lieu de
//! l'effacer : une erreur, la sienne ou celle d'un assistant, se rattrape.
//!
//! Comment ce qui est dans la corbeille disparaît de partout : une note, un
//! fichier ou un dossier supprimé passe dans l'espace « corbeille » de son
//! espace, un espace caché (`spaces.trash_of`) que la vue `space_access` ne
//! donne à personne. Toutes les requêtes de contenu passent par cette vue
//! (listes, recherche, barre de commandes, Perso, widgets, API, liens de
//! partage). Un espace supprimé reste en place, marqué `deleted_at` : la vue
//! le cache avec tout son contenu (migration 0020).
//!
//! * Un dossier part avec tout ce qu'il contient, sous un même numéro
//!   d'opération (`trash_op`) : le restaurer ramène l'ensemble, sans ramener
//!   ce qui avait été supprimé à part avant.
//! * Dans un espace partagé, la corbeille de l'espace est commune : tout
//!   membre voit ce qui y a été supprimé et peut le restaurer. Seuls l'auteur
//!   d'un élément et le propriétaire de l'espace le suppriment ou l'effacent
//!   (src/verrou.rs). Un espace supprimé ne se voit et ne se restaure que par
//!   son propriétaire.
//! * Supprimer définitivement et vider la corbeille : sur le site seulement.
//! * Au bout de 30 jours (7 ou 90 selon le réglage du propriétaire de
//!   l'espace, Réglages › Données), dashu efface tout seul, fichiers du
//!   disque compris. La corbeille d'un espace suit son propriétaire, y
//!   compris pour ce qu'un membre y a supprimé.
//! * Les tâches, les événements et les fichiers de Temporaire (onglet
//!   Outils) ne passent pas par la corbeille.

pub mod page;

use sqlx::{Sqlite, SqlitePool, Transaction};

use crate::AppState;
use crate::folders::{self, Folder};
use crate::time;
use crate::verrou::{self, Sorte};
use crate::web::{AppError, AppResult};

/// Jours avant l'effacement définitif, par défaut (`users.trash_days`).
pub const KEEP_DAYS: i64 = 30;
/// Durées possibles, réglées par compte.
pub const KEEP_CHOICES: &[i64] = &[7, 30, 90];

/// Jours de garde dans la corbeille d'un espace (ou de son espace
/// corbeille, qui a le même propriétaire) : le réglage de son propriétaire.
pub async fn days_of_space(db: &SqlitePool, space_id: i64) -> sqlx::Result<i64> {
    Ok(sqlx::query_scalar!(
        r#"SELECT u.trash_days AS "days!: i64"
           FROM spaces s JOIN users u ON u.id = s.user_id WHERE s.id = ?"#,
        space_id
    )
    .fetch_optional(db)
    .await?
    .unwrap_or(KEEP_DAYS))
}

/// Jours de garde d'une note mise à la corbeille (pour le message).
pub async fn days_of_note(db: &SqlitePool, note_id: i64) -> sqlx::Result<i64> {
    let space = sqlx::query_scalar!("SELECT space_id FROM notes WHERE id = ?", note_id)
        .fetch_optional(db)
        .await?;
    match space {
        Some(space) => days_of_space(db, space).await,
        None => Ok(KEEP_DAYS),
    }
}

/// Jours de garde d'un fichier mis à la corbeille (pour le message).
pub async fn days_of_file(db: &SqlitePool, file_id: i64) -> sqlx::Result<i64> {
    let space = sqlx::query_scalar!("SELECT space_id FROM files WHERE id = ?", file_id)
        .fetch_optional(db)
        .await?;
    match space {
        Some(space) => days_of_space(db, space).await,
        None => Ok(KEEP_DAYS),
    }
}
/// Le nom d'une note ou d'un fichier qu'on vient de mettre à la corbeille (pour le message). À n'appeler
/// qu'après [`note`] ou [`file`], qui contrôlent l'accès.
pub(crate) async fn nom(db: &SqlitePool, kind: Kind, id: i64) -> AppResult<String> {
    let sql = match kind {
        Kind::Note => "SELECT title FROM notes WHERE id = ?",
        _ => "SELECT name FROM files WHERE id = ?",
    };
    let nom: String = sqlx::query_scalar(sql).bind(id).fetch_one(db).await?;
    match kind {
        Kind::Note => crate::notes::nom_de(db, id, crate::notes::cle::cle().titre(id, &nom)?).await,
        _ => Ok(nom),
    }
}

/// Ce qui passe par le site (par opposition à un jeton ou une application).
pub const VIA_SITE: &str = "le site";

/// Qui supprime, et par où : la trace montrée par la page Corbeille.
#[derive(Debug, Clone, Copy)]
pub struct Who<'a> {
    pub user: i64,
    /// « le site », ou le nom du jeton ou de l'application.
    pub via: &'a str,
}

impl<'a> Who<'a> {
    pub fn site(user: i64) -> Self {
        Self {
            user,
            via: VIA_SITE,
        }
    }
}

/// L'espace corbeille d'un espace, créé à sa première suppression. Caché :
/// slug hors de portée des noms d'espace, jamais dans `space_access`.
pub(crate) async fn bin_of(tx: &mut Transaction<'_, Sqlite>, space_id: i64) -> sqlx::Result<i64> {
    if let Some(id) = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM spaces WHERE trash_of = ?"#,
        space_id
    )
    .fetch_optional(&mut **tx)
    .await?
    {
        return Ok(id);
    }
    Ok(sqlx::query!(
        "INSERT INTO spaces (user_id, slug, name, color, icon, position, trash_of)
         SELECT user_id, '~corbeille-' || id, 'Corbeille', color, icon, 1000000 + id, id
         FROM spaces WHERE id = ?",
        space_id
    )
    .execute(&mut **tx)
    .await?
    .last_insert_rowid())
}

/// Nouveau numéro d'opération. `deleted_at IS NOT NULL` (toujours vrai avec un
/// `trash_op`), ici et plus bas : sans lui, SQLite lit toutes les notes et tous
/// les fichiers de tous les comptes au lieu de l'index de la corbeille.
async fn next_op(tx: &mut Transaction<'_, Sqlite>) -> sqlx::Result<i64> {
    sqlx::query_scalar!(
        r#"SELECT 1 + max(coalesce((SELECT max(trash_op) FROM notes WHERE deleted_at IS NOT NULL), 0),
                          coalesce((SELECT max(trash_op) FROM files WHERE deleted_at IS NOT NULL), 0),
                          coalesce((SELECT max(trash_op) FROM folders WHERE deleted_at IS NOT NULL), 0)) AS "n!: i64""#
    )
    .fetch_one(&mut **tx)
    .await
}

// ---------------------------------------------------------------------
// Mettre dans la corbeille
// ---------------------------------------------------------------------

/// Met une note dans la corbeille. 404 si elle n'est pas accessible.
pub async fn note(db: &SqlitePool, who: Who<'_>, id: i64) -> AppResult<()> {
    // Le verrou d'écriture dès l'ouverture : la transaction lit d'abord, et un
    // enregistrement arrivé entre-temps la ferait échouer (« database is locked »).
    let mut tx = crate::files::quota::begin(db).await?;
    verrou::retirer(&mut *tx, who.user, Sorte::Note, id, None).await?;
    let space = sqlx::query_scalar!(
        "SELECT space_id FROM notes WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
        id,
        who.user
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(AppError::NotFound)?;
    note_in(&mut tx, who, id, space).await?;
    tx.commit().await?;
    tracing::info!("note mise dans la corbeille");
    Ok(())
}

/// Le travail de [`note`] dans la transaction de l'appelant (`space` : l'espace
/// de la note, déjà vérifié).
pub(crate) async fn note_in(
    tx: &mut Transaction<'_, Sqlite>,
    who: Who<'_>,
    id: i64,
    space: i64,
) -> sqlx::Result<()> {
    let now = time::now();
    let bin = bin_of(tx, space).await?;
    let op = next_op(tx).await?;
    sqlx::query!(
        "UPDATE notes SET space_id = ?, trash_folder_id = folder_id, folder_id = NULL,
           deleted_at = ?, deleted_by = ?, deleted_via = ?, trash_op = ?, trash_root = 1
         WHERE id = ?",
        bin,
        now,
        who.user,
        who.via,
        op,
        id
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Met un fichier rangé dans la corbeille ; ses liens de partage sont
/// révoqués (ils ne reviennent pas avec lui). 404 s'il n'est pas accessible
/// ou s'il est encore dans Temporaire.
pub async fn file(db: &SqlitePool, who: Who<'_>, id: i64) -> AppResult<()> {
    let mut tx = crate::files::quota::begin(db).await?;
    let space = sqlx::query_scalar!(
        "SELECT space_id FROM files WHERE id = ? AND expires_at IS NULL
           AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
        id,
        who.user
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(AppError::NotFound)?;
    verrou::retirer(&mut *tx, who.user, Sorte::Fichier, id, None).await?;
    file_in(&mut tx, who, id, space).await?;
    tx.commit().await?;
    tracing::info!("fichier mis dans la corbeille");
    Ok(())
}

/// Le travail de [`file`] dans la transaction de l'appelant (`space` : l'espace
/// du fichier, déjà vérifié).
pub(crate) async fn file_in(
    tx: &mut Transaction<'_, Sqlite>,
    who: Who<'_>,
    id: i64,
    space: i64,
) -> sqlx::Result<()> {
    let now = time::now();
    let bin = bin_of(tx, space).await?;
    let op = next_op(tx).await?;
    sqlx::query!(
        "UPDATE files SET space_id = ?, trash_folder_id = folder_id, folder_id = NULL,
           deleted_at = ?, deleted_by = ?, deleted_via = ?, trash_op = ?, trash_root = 1
         WHERE id = ?",
        bin,
        now,
        who.user,
        who.via,
        op,
        id
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "UPDATE share_links SET revoked_at = ? WHERE file_id = ? AND revoked_at IS NULL",
        now,
        id
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Met un tableau (src/tableaux) dans la corbeille. 404 s'il n'est pas
/// accessible. Rend son espace d'origine.
pub async fn tableau(db: &SqlitePool, who: Who<'_>, id: i64) -> AppResult<i64> {
    let mut tx = crate::files::quota::begin(db).await?;
    let space = crate::tableaux::trouver(&mut *tx, who.user, id)
        .await?
        .space_id;
    verrou::retirer(&mut *tx, who.user, Sorte::Tableau, id, None).await?;
    let bin = bin_of(&mut tx, space).await?;
    crate::tableaux::jeter(&mut tx, who, id, bin).await?;
    tx.commit().await?;
    tracing::info!("tableau mis dans la corbeille");
    Ok(space)
}

/// Met un dossier dans la corbeille avec tout ce qu'il contient :
/// sous-dossiers, notes, fichiers. Ses liens de partage sont révoqués. 404
/// s'il n'est pas accessible.
pub async fn folder(db: &SqlitePool, who: Who<'_>, id: i64) -> AppResult<()> {
    let mut tx = crate::files::quota::begin(db).await?;
    let folder = folders::find(&mut *tx, who.user, id)
        .await?
        .ok_or(AppError::NotFound)?;
    verrou::retirer_dossier(&mut *tx, who.user, id, true, verrou::SUPPRIMER).await?;
    folder_in(&mut tx, who, &folder).await?;
    tx.commit().await?;
    Ok(())
}

/// Le travail de [`folder`] dans la transaction de l'appelant, qui y a lu le
/// dossier et vérifié son contenu ([`verrou::retirer_dossier`]).
pub(crate) async fn folder_in(
    tx: &mut Transaction<'_, Sqlite>,
    who: Who<'_>,
    folder: &Folder,
) -> sqlx::Result<()> {
    let now = time::now();
    let bin = bin_of(tx, folder.space_id).await?;
    let op = next_op(tx).await?;
    // Le dossier lui-même : à la racine de la corbeille, son parent noté, son
    // nom mis de côté (un autre « Math » peut déjà y être).
    sqlx::query!(
        "UPDATE folders SET space_id = ?, trash_folder_id = parent_id, parent_id = NULL,
           trash_name = ?, name = char(1) || id,
           deleted_at = ?, deleted_by = ?, deleted_via = ?, trash_op = ?, trash_root = 1
         WHERE id = ?",
        bin,
        folder.name,
        now,
        who.user,
        who.via,
        op,
        folder.id
    )
    .execute(&mut **tx)
    .await?;
    // Ses sous-dossiers, à tous les niveaux (cinq niveaux de dossiers au plus),
    // le suivent. `UNION` plutôt que `UNION ALL` : une boucle dans la base,
    // qui ne devrait pas exister, ne ferait pas tourner la requête sans fin.
    sqlx::query!(
        "UPDATE folders SET space_id = ?1, deleted_at = ?2, deleted_by = ?3, deleted_via = ?4,
           trash_op = ?5, trash_root = 0
         WHERE id IN (
           WITH RECURSIVE below(id) AS (
             SELECT id FROM folders WHERE parent_id = ?6
             UNION SELECT f.id FROM folders f JOIN below b ON f.parent_id = b.id
           )
           SELECT id FROM below
         )",
        bin,
        now,
        who.user,
        who.via,
        op,
        folder.id
    )
    .execute(&mut **tx)
    .await?;
    // Ce qu'ils contiennent : rangé dans le même dossier, à l'abri.
    sqlx::query!(
        "UPDATE notes SET space_id = ?1, deleted_at = ?2, deleted_by = ?3, deleted_via = ?4,
           trash_op = ?5, trash_root = 0
         WHERE folder_id IN (SELECT id FROM folders WHERE trash_op = ?5)",
        bin,
        now,
        who.user,
        who.via,
        op
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "UPDATE files SET space_id = ?1, deleted_at = ?2, deleted_by = ?3, deleted_via = ?4,
           trash_op = ?5, trash_root = 0
         WHERE folder_id IN (SELECT id FROM folders WHERE trash_op = ?5) AND expires_at IS NULL",
        bin,
        now,
        who.user,
        who.via,
        op
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "UPDATE share_links SET revoked_at = ?1
         WHERE revoked_at IS NULL AND file_id IN (
           SELECT id FROM files WHERE trash_op = ?2 AND deleted_at IS NOT NULL)",
        now,
        op
    )
    .execute(&mut **tx)
    .await?;
    // Un envoi en cours vers ce dossier arrivera à la racine de l'espace.
    sqlx::query!(
        "UPDATE uploads SET folder_id = NULL WHERE folder_id IN (SELECT id FROM folders WHERE trash_op = ?)",
        op
    )
    .execute(&mut **tx)
    .await?;
    tracing::info!("dossier mis dans la corbeille");
    Ok(())
}

/// Met un espace dans la corbeille, avec tout son contenu. Les membres s'en
/// vont d'abord (comme s'ils étaient retirés : leurs agendas rentrent chez
/// eux) ; ils ne reviennent pas si l'espace est restauré. Le slug est libéré
/// pour un nouvel espace, et repris à la restauration s'il est encore libre.
pub async fn space(db: &SqlitePool, who: Who<'_>, space_id: i64) -> AppResult<()> {
    crate::spaces::vider(db, space_id).await?;
    let now = time::now();
    let mut tx = db.begin().await?;
    sqlx::query!("DELETE FROM space_invitations WHERE space_id = ?", space_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query!(
        "UPDATE share_links SET revoked_at = ?
         WHERE revoked_at IS NULL AND file_id IN (SELECT id FROM files WHERE space_id = ?)",
        now,
        space_id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE users SET moment_space = NULL WHERE moment_space = ?",
        space_id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE spaces SET deleted_at = ?, deleted_by = ?, deleted_via = ?, slug = slug || '~' || id
         WHERE id = ? AND deleted_at IS NULL",
        now,
        who.user,
        who.via,
        space_id
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    tracing::info!("espace mis dans la corbeille");
    Ok(())
}

// ---------------------------------------------------------------------
// Restaurer
// ---------------------------------------------------------------------

/// Sorte d'élément de la corbeille.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Note,
    File,
    Folder,
    Space,
    Tableau,
}

impl Kind {
    /// Le module du registre dont dépend l'élément. Un dossier garde des notes
    /// et des fichiers, un espace les deux : aucun module ne les ferme.
    pub fn module(self) -> Option<&'static str> {
        match self {
            Self::Note => Some("notes"),
            Self::File => Some("files"),
            Self::Tableau => Some("tableaux"),
            Self::Folder | Self::Space => None,
        }
    }

    /// Refuse (404) un élément d'un module que le compte a coupé.
    async fn open(self, db: &SqlitePool, user: i64) -> AppResult<()> {
        let cut = crate::registry::cut(db, user).await?;
        match self.module() {
            Some(module) if cut.contains(&module) => Err(AppError::NotFound),
            _ => Ok(()),
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "note" => Some(Self::Note),
            "fichier" => Some(Self::File),
            "dossier" => Some(Self::Folder),
            "espace" => Some(Self::Space),
            "tableau" => Some(Self::Tableau),
            _ => None,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::File => "fichier",
            Self::Folder => "dossier",
            Self::Space => "espace",
            Self::Tableau => "tableau",
        }
    }
}

/// Refuse de restaurer un élément que son auteur a laissé en lecture seule, et
/// d'effacer (`effacer`) un élément d'un autre ; de même pour un dossier qui en a
/// emporté un. Un élément que le compte ne voit pas passe : la suite répond
/// 404. Rend la transaction où écrire, verrou pris d'entrée : l'accès s'y relit.
async fn modifiable(
    db: &SqlitePool,
    user: i64,
    kind: Kind,
    id: i64,
    effacer: bool,
) -> AppResult<Transaction<'static, Sqlite>> {
    let mut tx = crate::files::quota::begin(db).await?;
    let sql = match kind {
        Kind::Note => "SELECT trash_op FROM notes WHERE id = ? AND trash_root = 1",
        Kind::File => "SELECT trash_op FROM files WHERE id = ? AND trash_root = 1",
        Kind::Folder => "SELECT trash_op FROM folders WHERE id = ? AND trash_root = 1",
        Kind::Space | Kind::Tableau => return Ok(tx),
    };
    let op: Option<Option<i64>> = sqlx::query_scalar(sql)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    let Some(op) = op.flatten() else {
        return Ok(tx);
    };
    match verrou::corbeille(&mut *tx, user).await?.get(&op) {
        Some(true) => Err(AppError::Protege(verrou::CORBEILLE.into())),
        Some(false) if effacer => Err(AppError::Protege(verrou::SUPPRIMER.0.into())),
        _ => Ok(tx),
    }
}

/// Où revient un élément restauré : son espace d'origine, et son dossier
/// s'il existe encore (sinon la racine).
struct Origin {
    space_id: i64,
    folder_id: Option<i64>,
}

/// L'espace d'origine d'un élément de la corbeille accessible au compte, et
/// son dossier s'il est encore là, dans cet espace, hors de la corbeille.
async fn origin(
    tx: &mut Transaction<'_, Sqlite>,
    user: i64,
    bin: i64,
    folder: Option<i64>,
) -> AppResult<Origin> {
    let space_id = sqlx::query_scalar!(
        r#"SELECT space_id AS "space_id!: i64" FROM trash_access WHERE user_id = ? AND trash_id = ?"#,
        user,
        bin
    )
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(AppError::NotFound)?;
    let folder_id = match folder {
        Some(folder) => sqlx::query_scalar!(
            r#"SELECT id AS "id!" FROM folders WHERE id = ? AND space_id = ? AND deleted_at IS NULL"#,
            folder,
            space_id
        )
        .fetch_optional(&mut **tx)
        .await?,
        None => None,
    };
    Ok(Origin {
        space_id,
        folder_id,
    })
}

/// Ce qu'une restauration a remis en place, pour le message : le nom, et
/// l'endroit où l'élément est revenu.
pub struct Restored {
    pub name: String,
    pub space_id: i64,
    pub folder_id: Option<i64>,
    /// Son dossier d'origine n'existe plus (ou ne le reçoit plus) : il est
    /// revenu à la racine de l'espace.
    pub at_root: bool,
    /// Liens de partage révoqués quand il est parti dans la corbeille.
    pub revoked_links: i64,
}

impl Restored {
    fn at(name: String, wanted: Option<i64>, to: &Origin) -> Self {
        Self {
            name,
            space_id: to.space_id,
            folder_id: to.folder_id,
            at_root: wanted.is_some() && to.folder_id.is_none(),
            revoked_links: 0,
        }
    }
}

/// Restaure un élément de la corbeille à sa place, ou à la racine de son
/// espace si son dossier n'existe plus. Renvoie où il est revenu.
pub async fn restore(db: &SqlitePool, user: i64, kind: Kind, id: i64) -> AppResult<Restored> {
    kind.open(db, user).await?;
    match kind {
        Kind::Note => {
            let mut tx = modifiable(db, user, kind, id, false).await?;
            let row = sqlx::query!(
                r#"SELECT space_id, trash_folder_id, title FROM notes WHERE id = ? AND trash_root = 1"#,
                id
            )
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(AppError::NotFound)?;
            let to = origin(&mut tx, user, row.space_id, row.trash_folder_id).await?;
            sqlx::query!(
                "UPDATE notes SET space_id = ?, folder_id = ?, deleted_at = NULL, deleted_by = NULL,
                   deleted_via = NULL, trash_op = NULL, trash_root = 0, trash_folder_id = NULL
                 WHERE id = ?",
                to.space_id,
                to.folder_id,
                id
            )
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok(Restored::at(
                crate::notes::nom_de(db, id, crate::notes::cle::cle().titre(id, &row.title)?)
                    .await?,
                row.trash_folder_id,
                &to,
            ))
        }
        Kind::File => {
            let mut tx = modifiable(db, user, kind, id, false).await?;
            let row = sqlx::query!(
                r#"SELECT space_id, trash_folder_id, name FROM files WHERE id = ? AND trash_root = 1"#,
                id
            )
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(AppError::NotFound)?;
            let to = origin(&mut tx, user, row.space_id, row.trash_folder_id).await?;
            // Ses liens de partage ont été révoqués à la suppression : on le
            // dira, ils ne reviennent pas.
            let revoked_links = sqlx::query_scalar!(
                r#"SELECT count(*) AS "n!: i64" FROM share_links l JOIN files f ON f.id = l.file_id
                   WHERE l.file_id = ? AND l.revoked_at IS NOT NULL AND l.revoked_at >= f.deleted_at"#,
                id
            )
            .fetch_one(&mut *tx)
            .await?;
            sqlx::query!(
                "UPDATE files SET space_id = ?, folder_id = ?, deleted_at = NULL, deleted_by = NULL,
                   deleted_via = NULL, trash_op = NULL, trash_root = 0, trash_folder_id = NULL
                 WHERE id = ?",
                to.space_id,
                to.folder_id,
                id
            )
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok(Restored {
                revoked_links,
                ..Restored::at(row.name, row.trash_folder_id, &to)
            })
        }
        Kind::Folder => {
            restore_folder(modifiable(db, user, kind, id, false).await?, user, id).await
        }
        Kind::Tableau => {
            let (name, space_id) = crate::tableaux::reprendre(db, user, id).await?;
            Ok(Restored {
                name,
                space_id,
                folder_id: None,
                at_root: false,
                revoked_links: 0,
            })
        }
        Kind::Space => {
            let name = restore_space(db, user, id).await?;
            Ok(Restored {
                name,
                space_id: id,
                folder_id: None,
                at_root: false,
                revoked_links: 0,
            })
        }
    }
}

async fn restore_folder(
    mut tx: Transaction<'static, Sqlite>,
    user: i64,
    id: i64,
) -> AppResult<Restored> {
    let row = sqlx::query!(
        r#"SELECT space_id, trash_folder_id, coalesce(trash_name, name) AS "name!: String",
                  trash_op AS "op!: i64"
           FROM folders WHERE id = ? AND trash_root = 1 AND trash_op IS NOT NULL"#,
        id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(AppError::NotFound)?;
    let mut to = origin(&mut tx, user, row.space_id, row.trash_folder_id).await?;
    let wanted = row.trash_folder_id;
    // Cinq niveaux de dossiers au plus : s'il ne tient plus dans son ancien dossier avec
    // ses sous-dossiers (ce dossier a pu descendre entre-temps), il revient à
    // la racine de l'espace. Sa hauteur se lit dans la corbeille, où ses
    // sous-dossiers ont gardé leur parent.
    // Garde-fou contre une boucle dans la base : on ne descend pas plus bas
    // que ce que la règle permet.
    let limit = folders::MAX_DEPTH as i64;
    let height = sqlx::query_scalar!(
        r#"WITH RECURSIVE below(id, level) AS (
             SELECT ?1, 1
             UNION SELECT f.id, b.level + 1 FROM folders f JOIN below b ON f.parent_id = b.id
               WHERE b.level <= ?2
           )
           SELECT max(level) AS "height!: i64" FROM below"#,
        id,
        limit
    )
    .fetch_one(&mut *tx)
    .await?;
    let all = folders::all(&mut *tx, user).await?;
    let height = usize::try_from(height).unwrap_or(usize::MAX);
    if to.folder_id.is_some()
        && folders::depth(&all, to.folder_id).saturating_add(height) > folders::MAX_DEPTH
    {
        to.folder_id = None;
    }
    // Un voisin a pris son nom entre-temps : « Math (2) ».
    let taken = folders::neighbours(&all, to.space_id, to.folder_id, None);
    let name = folders::free_name(&taken, &row.name);

    sqlx::query!(
        "UPDATE folders SET space_id = ?, parent_id = ?, name = ?, trash_name = NULL WHERE id = ?",
        to.space_id,
        to.folder_id,
        name,
        id
    )
    .execute(&mut *tx)
    .await?;
    for statement in [
        "UPDATE folders SET space_id = ?1, deleted_at = NULL, deleted_by = NULL, deleted_via = NULL,
           trash_op = NULL, trash_root = 0, trash_folder_id = NULL
         WHERE trash_op = ?2 AND deleted_at IS NOT NULL",
        "UPDATE notes SET space_id = ?1, deleted_at = NULL, deleted_by = NULL, deleted_via = NULL,
           trash_op = NULL, trash_root = 0, trash_folder_id = NULL
         WHERE trash_op = ?2 AND deleted_at IS NOT NULL",
        "UPDATE files SET space_id = ?1, deleted_at = NULL, deleted_by = NULL, deleted_via = NULL,
           trash_op = NULL, trash_root = 0, trash_folder_id = NULL
         WHERE trash_op = ?2 AND deleted_at IS NOT NULL",
    ] {
        sqlx::query(statement)
            .bind(to.space_id)
            .bind(row.op)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Restored::at(name, wanted, &to))
}

async fn restore_space(db: &SqlitePool, user: i64, id: i64) -> AppResult<String> {
    let row = sqlx::query!(
        r#"SELECT name, slug FROM spaces WHERE id = ? AND user_id = ? AND deleted_at IS NOT NULL"#,
        id,
        user
    )
    .fetch_optional(db)
    .await?
    .ok_or(AppError::NotFound)?;
    let spaces = crate::spaces::list(db, user).await?;
    if spaces.len() >= crate::spaces::MAX_SPACES {
        return Err(AppError::BadRequest(format!(
            "{} espaces au plus : supprimes-en un avant de restaurer « {} ».",
            crate::spaces::MAX_SPACES,
            row.name
        )));
    }
    // Son ancien slug s'il est libre, sinon un nouveau tiré de son nom.
    let wanted = row
        .slug
        .rsplit_once('~')
        .map(|(slug, _)| slug.to_string())
        .unwrap_or(row.slug.clone());
    let taken: Vec<String> = sqlx::query_scalar!(
        r#"SELECT slug AS "slug!" FROM spaces WHERE user_id = ?1
           UNION SELECT slug FROM space_members WHERE user_id = ?1"#,
        user
    )
    .fetch_all(db)
    .await?;
    let slug = if taken.contains(&wanted) {
        let taken: Vec<&str> = taken.iter().map(String::as_str).collect();
        crate::spaces::new_slug(&row.name, &taken)
    } else {
        wanted
    };
    // Un nom repris entre-temps : « École (2) ».
    let name = if spaces
        .iter()
        .any(|s| s.name.to_lowercase() == row.name.to_lowercase())
    {
        format!("{} (2)", row.name)
    } else {
        row.name.clone()
    };
    sqlx::query!(
        "UPDATE spaces SET deleted_at = NULL, deleted_by = NULL, deleted_via = NULL, slug = ?, name = ?
         WHERE id = ?",
        slug,
        name,
        id
    )
    .execute(db)
    .await?;
    Ok(name)
}

// ---------------------------------------------------------------------
// Effacer pour de bon
// ---------------------------------------------------------------------

/// Efface un élément de la corbeille, fichiers du disque compris. Le compte
/// doit y avoir accès (sa corbeille, celle d'un espace partagé, ou un espace
/// à lui) et, dans un espace partagé, en être l'auteur ou le propriétaire.
pub async fn erase(state: &AppState, user: i64, kind: Kind, id: i64) -> AppResult<()> {
    let db = &state.db;
    kind.open(db, user).await?;
    let keys = match kind {
        Kind::Note => {
            let mut tx = modifiable(db, user, kind, id, true).await?;
            let deleted = sqlx::query!(
                "DELETE FROM notes WHERE id = ? AND trash_root = 1
                   AND space_id IN (SELECT trash_id FROM trash_access WHERE user_id = ?)",
                id,
                user
            )
            .execute(&mut *tx)
            .await?
            .rows_affected();
            if deleted == 0 {
                return Err(AppError::NotFound);
            }
            tx.commit().await?;
            crate::notes::prune_orphan_tags(db, user).await?;
            Vec::new()
        }
        Kind::Tableau => {
            crate::tableaux::effacer(db, user, id).await?;
            Vec::new()
        }
        Kind::File => {
            let mut tx = modifiable(db, user, kind, id, true).await?;
            let key = sqlx::query_scalar!(
                r#"DELETE FROM files WHERE id = ? AND trash_root = 1
                 AND space_id IN (SELECT trash_id FROM trash_access WHERE user_id = ?)
               RETURNING storage_key AS "storage_key!""#,
                id,
                user
            )
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(AppError::NotFound)?;
            tx.commit().await?;
            vec![key]
        }
        Kind::Folder => {
            let mut tx = modifiable(db, user, kind, id, true).await?;
            let op = sqlx::query_scalar!(
                r#"SELECT trash_op AS "op!: i64" FROM folders WHERE id = ? AND trash_root = 1
                     AND trash_op IS NOT NULL
                     AND space_id IN (SELECT trash_id FROM trash_access WHERE user_id = ?)"#,
                id,
                user
            )
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(AppError::NotFound)?;
            let keys = erase_op(&mut tx, op).await?;
            tx.commit().await?;
            crate::notes::prune_orphan_tags(db, user).await?;
            keys
        }
        Kind::Space => {
            sqlx::query_scalar!(
                r#"SELECT id AS "id!" FROM spaces WHERE id = ? AND user_id = ? AND deleted_at IS NOT NULL"#,
                id,
                user
            )
            .fetch_optional(db)
            .await?
            .ok_or(AppError::NotFound)?;
            erase_space(db, id).await?
        }
    };
    remove_from_disk(state, keys).await;
    tracing::info!(kind = kind.key(), "effacé de la corbeille");
    Ok(())
}

/// Efface tout ce qu'une opération a mis dans la corbeille (un dossier et
/// son contenu). Renvoie les clés des fichiers à effacer du disque.
async fn erase_op(tx: &mut Transaction<'_, Sqlite>, op: i64) -> sqlx::Result<Vec<String>> {
    let keys = sqlx::query_scalar!(
        r#"DELETE FROM files WHERE trash_op = ? AND deleted_at IS NOT NULL
           RETURNING storage_key AS "storage_key!""#,
        op
    )
    .fetch_all(&mut **tx)
    .await?;
    sqlx::query!(
        "DELETE FROM notes WHERE trash_op = ? AND deleted_at IS NOT NULL",
        op
    )
    .execute(&mut **tx)
    .await?;
    // Les sous-dossiers d'abord, puis le dossier mis dans la corbeille.
    sqlx::query!(
        "DELETE FROM folders WHERE trash_op = ? AND parent_id IS NOT NULL",
        op
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!("DELETE FROM folders WHERE trash_op = ?", op)
        .execute(&mut **tx)
        .await?;
    Ok(keys)
}

/// Efface un espace et tout son contenu (sa corbeille comprise). Les notes,
/// tâches, agendas et fichiers sont supprimés un par un (les déclencheurs de
/// la recherche plein texte suivent), puis l'espace : la cascade emporte le
/// reste (étiquettes des notes, événements, envois en cours, conversions).
/// Les agendas et les événements des autres personnes leur reviennent d'abord.
pub(crate) async fn erase_space(db: &SqlitePool, id: i64) -> AppResult<Vec<String>> {
    let mut tx = crate::files::quota::begin(db).await?;
    let keys = erase_space_in(&mut tx, id).await?;
    tx.commit().await?;
    crate::notes::prune_orphan_tags(db, 0).await?;
    Ok(keys)
}

/// [`erase_space`] dans la transaction de l'appelant (suppression d'un
/// compte), sans le ménage des tags : à l'appelant de le faire après.
pub(crate) async fn erase_space_in(
    tx: &mut Transaction<'_, Sqlite>,
    id: i64,
) -> AppResult<Vec<String>> {
    let mut keys = Vec::new();
    // L'espace et sa corbeille.
    let ids = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM spaces WHERE id = ?1 OR trash_of = ?1"#,
        id
    )
    .fetch_all(&mut **tx)
    .await?;
    for space in ids {
        crate::calendar::groupe::rendre(tx, space).await?;
        keys.extend(
            sqlx::query_scalar!("SELECT storage_key FROM files WHERE space_id = ?", space)
                .fetch_all(&mut **tx)
                .await?,
        );
        sqlx::query!("DELETE FROM notes WHERE space_id = ?", space)
            .execute(&mut **tx)
            .await?;
        sqlx::query!("DELETE FROM tasks WHERE space_id = ?", space)
            .execute(&mut **tx)
            .await?;
        sqlx::query!("DELETE FROM calendar_sources WHERE space_id = ?", space)
            .execute(&mut **tx)
            .await?;
        // Les copies dans Google Agenda partent avec eux (au prochain envoi
        // à Google, voir src/calendar/google.rs).
        sqlx::query!(
            "INSERT OR IGNORE INTO google_deletions (user_id, google_event_id)
             SELECT user_id, google_event_id FROM events
             WHERE space_id = ? AND google_event_id IS NOT NULL",
            space
        )
        .execute(&mut **tx)
        .await?;
        sqlx::query!("DELETE FROM events WHERE space_id = ?", space)
            .execute(&mut **tx)
            .await?;
        sqlx::query!("DELETE FROM files WHERE space_id = ?", space)
            .execute(&mut **tx)
            .await?;
    }
    sqlx::query!("DELETE FROM spaces WHERE id = ?", id)
        .execute(&mut **tx)
        .await?;
    Ok(keys)
}

/// Le disque après la base : un fichier dont la ligne a disparu n'est plus
/// servi, même si son effacement échoue.
pub(crate) async fn remove_from_disk(state: &AppState, keys: Vec<String>) {
    if let Some(config) = &state.config.files {
        for key in keys {
            crate::files::remove_stored(config, &key).await;
        }
    }
}

/// Efface ce qui est dans la corbeille depuis plus longtemps que le réglage
/// du propriétaire de son espace (30 jours par défaut). Un élément de la
/// corbeille est rangé dans l'espace corbeille de son espace, qui a le même
/// propriétaire.
pub async fn purge(state: &AppState) -> AppResult<()> {
    purge_at(state, time::now()).await
}

/// [`purge`], à l'heure donnée (tests).
pub async fn purge_at(state: &AppState, now: i64) -> AppResult<()> {
    let db = &state.db;
    crate::notes::historique::purger(db, now).await?;
    let mut keys = sqlx::query_scalar!(
        r#"DELETE FROM files WHERE trash_root = 1 AND deleted_at < ?1 - 86400 * (
               SELECT u.trash_days FROM spaces s JOIN users u ON u.id = s.user_id
               WHERE s.id = files.space_id)
           RETURNING storage_key AS "storage_key!""#,
        now
    )
    .fetch_all(db)
    .await?;
    let notes_gone = sqlx::query!(
        "DELETE FROM notes WHERE trash_root = 1 AND deleted_at < ?1 - 86400 * (
             SELECT u.trash_days FROM spaces s JOIN users u ON u.id = s.user_id
             WHERE s.id = notes.space_id)",
        now
    )
    .execute(db)
    .await?
    .rows_affected();
    crate::tableaux::purger(db, now).await?;
    let ops = sqlx::query_scalar!(
        r#"SELECT trash_op AS "op!: i64" FROM folders
           WHERE trash_root = 1 AND trash_op IS NOT NULL AND deleted_at < ?1 - 86400 * (
               SELECT u.trash_days FROM spaces s JOIN users u ON u.id = s.user_id
               WHERE s.id = folders.space_id)"#,
        now
    )
    .fetch_all(db)
    .await?;
    let erased_some = notes_gone > 0 || !keys.is_empty() || !ops.is_empty();
    for op in ops {
        let mut tx = crate::files::quota::begin(db).await?;
        keys.extend(erase_op(&mut tx, op).await?);
        tx.commit().await?;
    }
    let spaces = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM spaces WHERE deleted_at < ?1 - 86400 * (
               SELECT trash_days FROM users WHERE id = spaces.user_id)"#,
        now
    )
    .fetch_all(db)
    .await?;
    let erased_some = erased_some || !spaces.is_empty();
    for space in spaces {
        keys.extend(erase_space(db, space).await?);
    }
    crate::notes::prune_orphan_tags(db, 0).await?;
    if erased_some {
        // Les mots des notes et des noms effacés quittent aussi l'index (sinon
        // ils y restent jusqu'à une fusion de ses segments).
        crate::notes::cle::compacter_index(&mut *db.acquire().await?).await?;
    }
    let count = keys.len();
    remove_from_disk(state, keys).await;
    if count > 0 {
        tracing::info!(
            files = count,
            "corbeille : effacement des éléments trop anciens"
        );
    }
    Ok(())
}

/// L'effacement des éléments trop anciens : au démarrage, puis toutes les heures.
pub fn spawn_purge(state: AppState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            tick.tick().await;
            if let Err(error) = purge(&state).await {
                tracing::warn!(error = ?error, "effacement de la corbeille");
            }
        }
    });
}
