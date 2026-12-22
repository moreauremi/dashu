//! Empreinte de l'adresse d'un compte supprimé pendant sa suspension : la même
//! adresse ne rouvre pas de compte tant qu'elle est gardée (SPEC, « Signaler et
//! bloquer » ; migration 0069).
//!
//! Le refus ne se dit qu'à qui a prouvé que l'adresse est la sienne (jeton reçu
//! par courriel, Google, Microsoft) : ailleurs, il révélerait la suspension.

use sqlx::{SqliteConnection, SqlitePool};

use crate::notes::cle::cle;
use crate::organisations::adresse_canonique;

/// Ce que lit la personne, son adresse une fois prouvée.
pub const REFUS: &str =
    "Cette adresse ne peut pas ouvrir de compte pour le moment. Écris à support@survol.dev.";
/// Titre de la page qui porte [`REFUS`].
pub const TITRE: &str = "Compte non créé";

/// Garde au plus : 12 mois après la suspension.
const GARDE: i64 = 365 * 86_400;

/// `Prenom+2@Ecole.test` et `prenom@ecole.test` ont la même empreinte.
fn empreinte(email: &str) -> String {
    let adresse = adresse_canonique(email).unwrap_or_else(|| email.trim().to_lowercase());
    cle().empreinte("empreinte-suspension", &adresse)
}

/// À la suppression d'un compte, avant que sa ligne parte : garde son empreinte
/// s'il est suspendu depuis moins de 12 mois. Rien pour un autre compte, ni
/// pour une école qui ferme (tout y est effacé).
pub async fn garder(
    db: &mut SqliteConnection,
    user: i64,
    email: &str,
    now: i64,
) -> sqlx::Result<()> {
    let suspension: Option<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT u.suspended_at, u.organisation_id FROM users u
          WHERE u.id = ? AND u.suspended_at > ?
            AND NOT EXISTS (SELECT 1 FROM organisations o
                             WHERE o.id = u.organisation_id AND o.closed_at IS NOT NULL)",
    )
    .bind(user)
    .bind(now - GARDE)
    .fetch_optional(&mut *db)
    .await?;
    let Some((suspended_at, organisation)) = suspension else {
        return Ok(());
    };
    // Deux comptes de la même boîte (`+alias`) : la suspension la plus récente.
    sqlx::query(
        "INSERT INTO empreintes_suspension (empreinte, suspended_at, organisation_id)
         VALUES (?, ?, ?)
         ON CONFLICT (empreinte) DO UPDATE
            SET suspended_at = excluded.suspended_at, organisation_id = excluded.organisation_id
          WHERE excluded.suspended_at > suspended_at",
    )
    .bind(empreinte(email))
    .bind(suspended_at)
    .bind(organisation)
    .execute(db)
    .await?;
    Ok(())
}

/// Cette adresse, prouvée, est-elle refusée ? À vérifier avant toute création
/// de compte par la personne elle-même. Un compte qui existe déjà n'est pas
/// concerné.
pub async fn refusee(db: &mut SqliteConnection, email: &str, now: i64) -> sqlx::Result<bool> {
    let une: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM empreintes_suspension)")
        .fetch_one(&mut *db)
        .await?;
    if !une {
        return Ok(false);
    }
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM empreintes_suspension
                         WHERE empreinte = ? AND suspended_at > ?)
            AND NOT EXISTS (SELECT 1 FROM users WHERE email = ?)",
    )
    .bind(empreinte(email))
    .bind(now - GARDE)
    .bind(email.trim().to_lowercase())
    .fetch_one(db)
    .await
}

/// Lève la suspension d'une adresse dont le compte est déjà supprimé
/// (console). Faux si rien n'était gardé.
pub async fn lever(db: &SqlitePool, email: &str) -> sqlx::Result<bool> {
    let effacees = sqlx::query("DELETE FROM empreintes_suspension WHERE empreinte = ?")
        .bind(empreinte(email))
        .execute(db)
        .await?
        .rows_affected();
    Ok(effacees > 0)
}

/// Clôture d'une école : ses empreintes partent avec elle.
pub async fn oublier_ecole(db: &mut SqliteConnection, organisation: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM empreintes_suspension WHERE organisation_id = ?")
        .bind(organisation)
        .execute(db)
        .await?;
    Ok(())
}

/// Ménage : 12 mois après la suspension (et non après la suppression du
/// compte). Aussi ce qu'une sauvegarde ancienne ramènerait.
pub async fn purger(db: &SqlitePool, now: i64) -> sqlx::Result<u64> {
    Ok(
        sqlx::query("DELETE FROM empreintes_suspension WHERE suspended_at <= ?")
            .bind(now - GARDE)
            .execute(db)
            .await?
            .rows_affected(),
    )
}
