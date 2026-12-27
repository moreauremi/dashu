//! Le lien iCal d'un agenda, chiffré au repos avec la clé des notes
//! (`notes::cle`) : `ical_url` est lié au numéro de l'agenda, `ical_empreinte`
//! (à clé) sert à toutes les comparaisons.

use sqlx::{SqliteConnection, SqlitePool};

use crate::notes::cle::cle;

/// Noté sur un agenda dont le lien chiffré ne s'ouvre pas.
pub const ILLISIBLE: &str =
    "son lien enregistré est abîmé\u{a0}: retire cet agenda, puis colle son lien à nouveau";

pub fn empreinte(url: &str) -> String {
    cle().empreinte("lien-agenda", url)
}

/// Range le lien de l'agenda `id`. Son numéro n'est connu qu'une fois la ligne
/// ajoutée : l'ajout et cet appel vont dans la même transaction.
pub async fn poser(conn: &mut SqliteConnection, id: i64, url: &str) -> sqlx::Result<()> {
    sqlx::query("UPDATE calendar_sources SET ical_url = ?, ical_empreinte = ? WHERE id = ?")
        .bind(cle().lien_d_agenda_scelle(id, url))
        .bind(empreinte(url))
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Chiffre les liens encore en clair (d'avant 0091), en une transaction : une
/// coupure n'en perd aucun, le démarrage suivant reprend. Demande aussi
/// d'effacer l'ancien clair (`notes::cle::clair_a_effacer`).
pub async fn chiffrer_existants(db: &SqlitePool) -> sqlx::Result<()> {
    let clairs: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, ical_url FROM calendar_sources WHERE ical_empreinte IS NULL")
            .fetch_all(db)
            .await?;
    if clairs.is_empty() {
        return Ok(());
    }
    let mut tx = db.begin().await?;
    sqlx::query("INSERT INTO clair_a_effacer DEFAULT VALUES")
        .execute(&mut *tx)
        .await?;
    for (id, url) in &clairs {
        poser(&mut tx, *id, url).await?;
    }
    tx.commit().await?;
    tracing::info!(agendas = clairs.len(), "liens d'agenda chiffrés au repos");
    Ok(())
}
