//! Tableaux : des tableaux blancs (dessin, formes, flèches, textes, post-it)
//! qu'un espace partage et modifie en direct. SPEC, « Tableaux ».
//!
//! Un module que chaque compte allume lui-même, comme Révisions
//! (`actif_par_defaut: false` dans le registre) : coupé, le middleware répond
//! 404 à toute adresse en `/tableaux`.
//!
//! Un tableau appartient à un espace, comme une note : lu et modifié par tous
//! ses membres (vue `space_access`), 404 pour les autres. Le titre et le
//! contenu sont chiffrés avec la clé des notes ; la recherche déchiffre les
//! titres, elle n'a pas d'index. Aucun texte ne va dans les journaux.
//!
//! `objets` relit chaque objet reçu, `live` arbitre le direct et enregistre,
//! `pages` porte les pages. Les requêtes sont écrites sans macro, comme celles
//! de Révisions (pas de `.sqlx/` à régénérer).

use sqlx::{Sqlite, SqliteExecutor, SqlitePool, Transaction};

use crate::notes::cle::cle;
use crate::time;
use crate::trash::Who;
use crate::verrou::{self, a_un_autre};
use crate::web::{AppError, AppResult};

pub mod live;
pub mod objets;
pub mod pages;

pub const TITRE_MAX: usize = 200;
/// Contenu d'un tableau, objets supprimés non compris.
pub const TABLEAU_MAX: usize = 2 * 1024 * 1024;
pub const OBJETS_MAX: usize = 5000;
/// Par espace, et dans tous ceux d'un même propriétaire, corbeille comprise.
pub const TABLEAUX_PAR_ESPACE: i64 = 50;
pub const TABLEAUX_MAX: i64 = 200;

/// Un tableau, sans son contenu.
#[derive(Debug, Clone)]
pub struct Tableau {
    pub id: i64,
    pub space_id: i64,
    pub titre: String,
    pub updated_at: i64,
}

type Ligne = (i64, i64, String, i64);

fn ouvrir((id, space_id, titre, updated_at): Ligne) -> Tableau {
    Tableau {
        id,
        space_id,
        titre: match cle().titre_de_tableau(id, &titre) {
            Ok(titre) if titre.is_empty() => "Sans titre".to_string(),
            Ok(titre) => titre,
            // Un titre abîmé ne cache pas les autres tableaux.
            Err(erreur) => {
                tracing::error!(%erreur, "titre de tableau illisible");
                "Titre illisible".to_string()
            }
        },
        updated_at,
    }
}

/// Une ligne, sans espaces au bord ni caractère de contrôle, coupée à
/// [`TITRE_MAX`] signes. Vide : « Sans titre » à l'affichage.
fn titre_net(brut: &str) -> String {
    brut.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|mot| !mot.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(TITRE_MAX)
        .collect()
}

/// Les tableaux de l'espace `scope`, ou de tous les espaces visibles (hors
/// archivés) si `scope` est `None`, le dernier modifié en premier.
pub async fn liste(db: &SqlitePool, user: i64, scope: Option<i64>) -> AppResult<Vec<Tableau>> {
    let lignes: Vec<Ligne> = sqlx::query_as(
        "SELECT id, space_id, titre, updated_at FROM tableaux
          WHERE space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
            AND (?2 IS NULL AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL)
                 OR space_id = ?2)
          ORDER BY updated_at DESC, id DESC",
    )
    .bind(user)
    .bind(scope)
    .fetch_all(db)
    .await?;
    Ok(lignes.into_iter().map(ouvrir).collect())
}

/// Le tableau si le compte lit son espace, sinon 404.
pub async fn trouver(db: impl SqliteExecutor<'_>, user: i64, id: i64) -> AppResult<Tableau> {
    let ligne: Option<Ligne> = sqlx::query_as(
        "SELECT id, space_id, titre, updated_at FROM tableaux
          WHERE id = ?2 AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)",
    )
    .bind(user)
    .bind(id)
    .fetch_optional(db)
    .await?;
    ligne.map(ouvrir).ok_or(AppError::NotFound)
}

/// La liste JSON des objets du tableau. L'accès est vérifié par l'appelant.
async fn contenu(db: &SqlitePool, id: i64) -> AppResult<String> {
    let range: String = sqlx::query_scalar("SELECT contenu FROM tableaux WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or(AppError::NotFound)?;
    let clair = cle().contenu_de_tableau(id, &range)?;
    Ok(if clair.is_empty() {
        "[]".to_string()
    } else {
        clair
    })
}

pub async fn creer(db: &SqlitePool, user: i64, espace: i64, titre: &str) -> AppResult<i64> {
    let titre = titre_net(titre);
    // Le numéro entre dans le chiffrement : la ligne d'abord, le titre ensuite.
    // IMMEDIATE : personne n'écrit entre le compte et l'ajout.
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let proprietaire: i64 = sqlx::query_scalar(
        "SELECT user_id FROM spaces
          WHERE id = ?2 AND id IN (SELECT space_id FROM space_access WHERE user_id = ?1)",
    )
    .bind(user)
    .bind(espace)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(AppError::NotFound)?;
    let (n, ici): (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(CASE WHEN ?2 IN (s.id, s.trash_of) THEN 1 END)
           FROM tableaux t JOIN spaces s ON s.id = t.space_id
          WHERE s.user_id = ?1",
    )
    .bind(proprietaire)
    .bind(espace)
    .fetch_one(&mut *tx)
    .await?;
    if ici >= TABLEAUX_PAR_ESPACE || n >= TABLEAUX_MAX {
        return Err(AppError::BadRequest(format!(
            "{TABLEAUX_PAR_ESPACE} tableaux au plus par espace, {TABLEAUX_MAX} en tout, corbeille comprise : supprimes-en avant d'en créer un."
        )));
    }
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO tableaux (space_id, created_by, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?3) RETURNING id",
    )
    .bind(espace)
    .bind(user)
    .bind(time::now())
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("UPDATE tableaux SET titre = ? WHERE id = ?")
        .bind(cle().titre_de_tableau_scelle(id, &titre))
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!("tableau créé");
    Ok(id)
}

/// Rend le titre retenu.
pub async fn renommer(db: &SqlitePool, user: i64, id: i64, titre: &str) -> AppResult<String> {
    trouver(db, user, id).await?;
    let titre = titre_net(titre);
    sqlx::query("UPDATE tableaux SET titre = ?, updated_at = ? WHERE id = ?")
        .bind(cle().titre_de_tableau_scelle(id, &titre))
        .bind(time::now())
        .bind(id)
        .execute(db)
        .await?;
    Ok(titre)
}

/// Range le contenu (déjà relu par `objets`). Faux : le tableau n'existe plus.
async fn enregistrer(db: &SqlitePool, id: i64, contenu: &str) -> sqlx::Result<bool> {
    let fait = sqlx::query(
        "UPDATE tableaux SET contenu = ?, version = version + 1, updated_at = ? WHERE id = ?",
    )
    .bind(cle().contenu_de_tableau_scelle(id, contenu))
    .bind(time::now())
    .bind(id)
    .execute(db)
    .await?;
    Ok(fait.rows_affected() == 1)
}

/// Le fichier `.excalidraw` d'un tableau : s'ouvre dans Survol comme sur
/// excalidraw.com. L'accès est vérifié par l'appelant.
pub async fn fichier(db: &SqlitePool, id: i64) -> AppResult<String> {
    Ok(format!(
        r#"{{"type":"excalidraw","version":2,"source":"survol","elements":{},"appState":{{}},"files":{{}}}}"#,
        contenu(db, id).await?
    ))
}

/// Les tableaux des espaces du compte (export de ses données), module éteint
/// ou non ; ni la corbeille, ni les espaces rejoints.
pub async fn a_exporter(db: &SqlitePool, user: i64) -> AppResult<Vec<Tableau>> {
    let lignes: Vec<Ligne> = sqlx::query_as(
        "SELECT t.id, t.space_id, t.titre, t.updated_at
           FROM tableaux t JOIN spaces s ON s.id = t.space_id
          WHERE s.user_id = ? AND s.trash_of IS NULL AND s.deleted_at IS NULL
          ORDER BY t.id",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    Ok(lignes.into_iter().map(ouvrir).collect())
}

// ---------------------------------------------------------------------
// Corbeille (src/trash)
// ---------------------------------------------------------------------

/// Un tableau dans la corbeille.
#[derive(sqlx::FromRow)]
pub struct Jete {
    pub id: i64,
    pub titre: String,
    pub space_id: i64,
    pub origin: String,
    pub color: String,
    pub created_by: Option<i64>,
    pub deleted_by: Option<i64>,
    pub deleted_via: Option<String>,
    pub deleted_at: i64,
    /// Celui qui l'a supprimé, si son compte existe encore.
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    /// À un autre : ce compte ne l'efface pas.
    pub garde: bool,
}

/// Les tableaux des corbeilles que le compte voit, titres déchiffrés.
pub async fn jetes(db: &SqlitePool, user: i64) -> AppResult<Vec<Jete>> {
    let mut lignes: Vec<Jete> = sqlx::query_as(concat!(
        "SELECT t.id, t.titre, s.id AS space_id, s.name AS origin, s.color, t.created_by,
                t.deleted_by, t.deleted_via, t.deleted_at, u.first_name, u.last_name, ",
        a_un_autre!("t", "created_by"),
        " AS garde
           FROM tableaux t JOIN trash_access a ON a.trash_id = t.space_id
           JOIN spaces s ON s.id = a.space_id
           LEFT JOIN users u ON u.id = t.deleted_by
          WHERE a.user_id = ?1 AND t.deleted_at IS NOT NULL",
    ))
    .bind(user)
    .fetch_all(db)
    .await?;
    for ligne in &mut lignes {
        ligne.titre = ouvrir((ligne.id, 0, std::mem::take(&mut ligne.titre), 0)).titre;
    }
    Ok(lignes)
}

/// Met le tableau dans l'espace corbeille `bin` de son espace.
pub(crate) async fn jeter(
    tx: &mut Transaction<'_, Sqlite>,
    who: Who<'_>,
    id: i64,
    bin: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE tableaux SET space_id = ?, deleted_at = ?, deleted_by = ?, deleted_via = ? WHERE id = ?",
    )
    .bind(bin)
    .bind(time::now())
    .bind(who.user)
    .bind(who.via)
    .bind(id)
    .execute(&mut **tx)
    .await
    .map(|_| ())
}

/// Le remet dans son espace. Rend son titre et cet espace ; 404 hors des
/// corbeilles du compte.
pub(crate) async fn reprendre(db: &SqlitePool, user: i64, id: i64) -> AppResult<(String, i64)> {
    let jete = jetes(db, user)
        .await?
        .into_iter()
        .find(|t| t.id == id)
        .ok_or(AppError::NotFound)?;
    let repris = sqlx::query(
        "UPDATE tableaux SET space_id = ?, deleted_at = NULL, deleted_by = NULL, deleted_via = NULL
          WHERE id = ? AND space_id IN (SELECT trash_id FROM trash_access WHERE user_id = ?)",
    )
    .bind(jete.space_id)
    .bind(id)
    .bind(user)
    .execute(db)
    .await?;
    if repris.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    Ok((jete.titre, jete.space_id))
}

/// Efface un tableau de la corbeille ; 404 hors de celles du compte, refus s'il
/// est à un autre.
pub(crate) async fn effacer(db: &SqlitePool, user: i64, id: i64) -> AppResult<()> {
    let mut tx = crate::files::quota::begin(db).await?;
    let garde: Option<bool> = sqlx::query_scalar(concat!(
        "SELECT ",
        a_un_autre!("tableaux", "created_by"),
        " FROM tableaux WHERE id = ?2 AND deleted_at IS NOT NULL
            AND space_id IN (SELECT trash_id FROM trash_access WHERE user_id = ?1)"
    ))
    .bind(user)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if garde.ok_or(AppError::NotFound)? {
        return Err(AppError::Protege(verrou::SUPPRIMER.0.into()));
    }
    sqlx::query("DELETE FROM tableaux WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Efface ce qui dépasse la durée de garde du propriétaire de l'espace.
pub(crate) async fn purger(db: &SqlitePool, now: i64) -> sqlx::Result<()> {
    sqlx::query(
        "DELETE FROM tableaux WHERE deleted_at < ?1 - 86400 * (
             SELECT u.trash_days FROM spaces s JOIN users u ON u.id = s.user_id
              WHERE s.id = tableaux.space_id)",
    )
    .bind(now)
    .execute(db)
    .await
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_titre_tient_sur_une_ligne() {
        assert_eq!(
            titre_net("  Réseaux,\n 12\tjanvier \u{7}"),
            "Réseaux, 12 janvier"
        );
        assert_eq!(titre_net(" \r\n "), "");
        assert_eq!(titre_net(&"é".repeat(300)).chars().count(), TITRE_MAX);
    }
}
