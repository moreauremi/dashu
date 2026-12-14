//! La table `morceaux` de l'index : les morceaux de texte et leurs vecteurs.
//!
//! Compilée avec ou sans l'option `vecteurs` : les morceaux se préparent
//! toujours, seul le calcul des vecteurs demande un encodeur.

use sqlx::{SqliteConnection, SqlitePool};

use super::morceaux::decouper;
use crate::memoire::vault::revision;

/// Sources d'un morceau : une note ou un run.
pub const NOTE: &str = "note";
pub const RUN: &str = "run";

/// Un vecteur en BLOB : des f32 little-endian bout à bout.
pub fn vers_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// L'inverse de `vers_blob` ; `None` si la longueur n'est pas celle de `dims` f32.
pub fn depuis_blob(blob: &[u8], dims: usize) -> Option<Vec<f32>> {
    if blob.len() != dims * 4 {
        return None;
    }
    Some(
        blob.as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect(),
    )
}

/// Recalcule les morceaux d'une note d'après son texte. Un morceau dont
/// l'empreinte ne change pas garde son vecteur ; un morceau changé repart à
/// NULL ; les morceaux en trop sont effacés. Une note archivée n'en a plus.
pub async fn mettre_a_jour_note(
    conn: &mut SqliteConnection,
    note_id: i64,
    titre: &str,
    corps: &str,
    archivee: bool,
) -> sqlx::Result<()> {
    let voulus = if archivee {
        Vec::new()
    } else {
        decouper(titre, corps)
    };
    mettre_a_jour(conn, NOTE, note_id, &voulus).await
}

/// Rattrapage du démarrage : une note non archivée sans aucun morceau
/// (indexée avant la migration 0005 et inchangée depuis, donc jamais relue
/// par le balayage) reçoit les siens. Le texte vient de `notes_fts` (titre
/// et corps, ceux que l'indexation découpe) : le vault n'est pas relu. Une
/// note au corps vide n'a pas de morceau : elle repasse à chaque démarrage,
/// sans rien écrire. Rend le nombre de notes qui ont reçu des morceaux.
pub async fn rattraper_notes(pool: &SqlitePool) -> sqlx::Result<usize> {
    let manquantes: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT n.id, f.title, f.body FROM notes n JOIN notes_fts f ON f.rowid = n.id
         WHERE n.archived_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM morceaux m WHERE m.source = ? AND m.ref = n.id)",
    )
    .bind(NOTE)
    .fetch_all(pool)
    .await?;
    let mut tx = pool.begin().await?;
    let mut rattrapees = 0;
    for (id, titre, corps) in &manquantes {
        let voulus = decouper(titre, corps);
        if !voulus.is_empty() {
            mettre_a_jour(&mut tx, NOTE, *id, &voulus).await?;
            rattrapees += 1;
        }
    }
    tx.commit().await?;
    Ok(rattrapees)
}

/// Recalcule les morceaux d'un run : sa tâche (en tête de chaque morceau)
/// et son rapport, jamais sa transcription. Même règle que pour les notes.
/// Un run effacé perd les siens par le déclencheur `runs_efface`.
pub async fn mettre_a_jour_run(
    conn: &mut SqliteConnection,
    run_id: i64,
    tache: &str,
    rapport: &str,
) -> sqlx::Result<()> {
    mettre_a_jour(conn, RUN, run_id, &decouper(tache, rapport)).await
}

async fn mettre_a_jour(
    conn: &mut SqliteConnection,
    source: &str,
    id: i64,
    voulus: &[String],
) -> sqlx::Result<()> {
    let connus: Vec<(i64, String)> =
        sqlx::query_as("SELECT numero, hash FROM morceaux WHERE source = ? AND ref = ?")
            .bind(source)
            .bind(id)
            .fetch_all(&mut *conn)
            .await?;
    for (numero, texte) in voulus.iter().enumerate() {
        let hash = revision(texte.as_bytes());
        if connus
            .iter()
            .any(|(n, h)| *n == numero as i64 && *h == hash)
        {
            continue;
        }
        sqlx::query(
            "INSERT INTO morceaux (source, ref, numero, texte, hash) VALUES (?, ?, ?, ?, ?)
             ON CONFLICT (source, ref, numero) DO UPDATE SET
                texte = excluded.texte, hash = excluded.hash, vecteur = NULL, modele = NULL",
        )
        .bind(source)
        .bind(id)
        .bind(numero as i64)
        .bind(texte)
        .bind(hash)
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query("DELETE FROM morceaux WHERE source = ? AND ref = ? AND numero >= ?")
        .bind(source)
        .bind(id)
        .bind(voulus.len() as i64)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Efface les morceaux d'une note retirée de l'index.
pub async fn retirer_note(conn: &mut SqliteConnection, note_id: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM morceaux WHERE source = ? AND ref = ?")
        .bind(NOTE)
        .bind(note_id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Un morceau à calculer : id, empreinte du texte, texte.
pub type ACalculer = (i64, String, String);

/// Les `n` premiers morceaux sans vecteur.
pub async fn a_calculer(pool: &SqlitePool, n: i64) -> sqlx::Result<Vec<ACalculer>> {
    sqlx::query_as("SELECT id, hash, texte FROM morceaux WHERE vecteur IS NULL ORDER BY id LIMIT ?")
        .bind(n)
        .fetch_all(pool)
        .await
}

/// Range le vecteur d'un morceau, sauf si son texte a changé depuis
/// (empreinte différente). Rend vrai si le vecteur est rangé.
pub async fn ranger(
    pool: &SqlitePool,
    id: i64,
    hash: &str,
    vecteur: &[f32],
    modele: &str,
) -> sqlx::Result<bool> {
    let r = sqlx::query("UPDATE morceaux SET vecteur = ?, modele = ? WHERE id = ? AND hash = ?")
        .bind(vers_blob(vecteur))
        .bind(modele)
        .bind(id)
        .bind(hash)
        .execute(pool)
        .await?;
    Ok(r.rows_affected() > 0)
}

/// Un morceau calculé : id, référence (note ou run), vecteur en BLOB.
pub type Calcule = (i64, i64, Vec<u8>);

/// Les morceaux d'une source dont le vecteur vient du modèle `modele`.
pub async fn calcules(pool: &SqlitePool, source: &str, modele: &str) -> sqlx::Result<Vec<Calcule>> {
    sqlx::query_as(
        "SELECT id, ref, vecteur FROM morceaux WHERE source = ? AND modele = ? AND vecteur IS NOT NULL",
    )
    .bind(source)
    .bind(modele)
    .fetch_all(pool)
    .await
}

/// Le texte d'un morceau.
pub async fn texte(pool: &SqlitePool, id: i64) -> sqlx::Result<Option<String>> {
    let ligne: Option<(String,)> = sqlx::query_as("SELECT texte FROM morceaux WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(ligne.map(|(t,)| t))
}

/// Remet à NULL les vecteurs calculés par un autre modèle que `modele`.
pub async fn invalider_autres_modeles(pool: &SqlitePool, modele: &str) -> sqlx::Result<u64> {
    let r = sqlx::query(
        "UPDATE morceaux SET vecteur = NULL, modele = NULL WHERE vecteur IS NOT NULL AND modele IS NOT ?",
    )
    .bind(modele)
    .execute(pool)
    .await?;
    Ok(r.rows_affected())
}

/// Où en sont les vecteurs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Etat {
    pub morceaux: i64,
    pub calcules: i64,
    pub en_attente: i64,
}

pub async fn etat(pool: &SqlitePool) -> sqlx::Result<Etat> {
    let (morceaux, calcules): (i64, i64) =
        sqlx::query_as("SELECT COUNT(*), COUNT(vecteur) FROM morceaux")
            .fetch_one(pool)
            .await?;
    Ok(Etat {
        morceaux,
        calcules,
        en_attente: morceaux - calcules,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blob_aller_retour() {
        let v = vec![0.5, -1.0, 3.25];
        let b = vers_blob(&v);
        assert_eq!(b.len(), 12);
        assert_eq!(depuis_blob(&b, 3), Some(v));
        assert_eq!(depuis_blob(&b, 4), None);
    }
}
