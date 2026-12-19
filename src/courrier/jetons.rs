//! Les jetons des liens envoyés par courriel : table `email_tokens`.
//!
//! * Le jeton en clair (64 hexadécimaux) n'est jamais gardé : la base n'a que
//!   son empreinte SHA-256.
//! * « `GET` vérifie, `POST` consomme » : [`verifier`] lit sans rien changer
//!   (les analyseurs de liens des messageries ouvrent le lien avant la
//!   personne), [`consommer`] marque l'usage en une seule requête : deux
//!   consommations simultanées ne réussissent jamais toutes les deux.
//! * Un nouveau jeton annule les précédents non utilisés de la même adresse
//!   et du même genre.
//! * [`purger`] efface les lignes 30 jours après leur usage ou leur
//!   expiration, `user_id` ou non (une inscription n'en a pas).

use sqlx::{SqliteExecutor, SqlitePool};

use super::Echec;
use crate::auth::tokens::hash;
use crate::organisations::LIEN_PAR_HEURE;
use crate::web::csrf;

/// Les lignes sont gardées 30 jours après l'usage ou l'expiration.
pub const PURGE_APRES: i64 = 30 * 24 * 3600;
/// Les lignes de `courrier_envois` ne servent que sur 24 heures.
const ENVOIS_APRES: i64 = 2 * 24 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Genre {
    /// Vérification de l'adresse d'une inscription par le lien d'une école.
    InscriptionOrg,
    /// Réinitialisation du mot de passe.
    Reinit,
    /// Invitation d'un compte préparé.
    Invitation,
}

impl Genre {
    /// Le genre tel qu'il est en base (contrainte `CHECK` de la migration).
    pub fn as_str(self) -> &'static str {
        match self {
            Genre::InscriptionOrg => "inscription_org",
            Genre::Reinit => "reinit",
            Genre::Invitation => "invitation",
        }
    }

    /// Durée de validité, en secondes : 24 heures, 1 heure, 7 jours.
    pub fn duree(self) -> i64 {
        match self {
            Genre::InscriptionOrg => 24 * 3600,
            Genre::Reinit => 3600,
            Genre::Invitation => 7 * 24 * 3600,
        }
    }
}

/// D'où vient une inscription : l'organisation et le lien d'école qui l'ont
/// permise. Gardé sur le jeton, jamais lu dans un formulaire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Origine {
    pub organisation_id: i64,
    pub lien_id: i64,
}

/// Ce que dit un jeton valable.
#[derive(Debug, PartialEq, Eq)]
pub struct Verifie {
    pub email: String,
    pub user_id: Option<i64>,
    /// L'organisation du lien d'école d'une inscription (`inscription_org`).
    pub organisation_id: Option<i64>,
}

type Ligne = (String, Option<i64>, Option<i64>);

/// Crée un jeton et rend sa valeur en clair, à mettre dans le lien et nulle
/// part ailleurs. Les jetons non utilisés de la même adresse et du même
/// genre disparaissent dans la même transaction. Avec une `origine`, le
/// plafond du lien (par heure et par jour) est compté dans la requête même
/// qui insère le jeton : une rafale ne le dépasse pas ([`Echec::PlafondLien`],
/// rien n'est écrit).
pub async fn creer(
    db: &SqlitePool,
    genre: Genre,
    email: &str,
    user_id: Option<i64>,
    origine: Option<Origine>,
    now: i64,
) -> Result<String, Echec> {
    let email = email.trim().to_lowercase();
    let clair = csrf::random_token();
    let mut tx = db.begin().await?;
    sqlx::query("DELETE FROM email_tokens WHERE email = ? AND kind = ? AND used_at IS NULL")
        .bind(&email)
        .bind(genre.as_str())
        .execute(&mut *tx)
        .await?;
    let inseres = sqlx::query(
        "INSERT INTO email_tokens
            (token_hash, kind, email, user_id, organisation_id, lien_id, created_at, expires_at)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8
          WHERE ?6 IS NULL OR (
                (SELECT COUNT(*) FROM email_tokens WHERE lien_id = ?6 AND created_at > ?7 - 86400)
                  < (SELECT max_par_jour FROM organisation_liens WHERE id = ?6)
            AND (SELECT COUNT(*) FROM email_tokens WHERE lien_id = ?6 AND created_at > ?7 - 3600)
                  < ?9)",
    )
    .bind(hash(&clair))
    .bind(genre.as_str())
    .bind(&email)
    .bind(user_id)
    .bind(origine.map(|o| o.organisation_id))
    .bind(origine.map(|o| o.lien_id))
    .bind(now)
    .bind(now + genre.duree())
    .bind(LIEN_PAR_HEURE)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if inseres == 0 {
        // La transaction s'annule : le jeton précédent de l'adresse reste.
        return Err(Echec::PlafondLien);
    }
    tx.commit().await?;
    Ok(clair)
}

/// Une valeur qui n'a pas la forme d'un jeton ne coûte aucune requête.
pub(crate) fn forme_valable(clair: &str) -> bool {
    clair.len() == 64 && clair.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `GET` : le jeton existe, est de ce genre, n'est ni utilisé ni expiré.
/// Ne change rien.
pub async fn verifier<'e>(
    db: impl SqliteExecutor<'e>,
    genre: Genre,
    clair: &str,
    now: i64,
) -> sqlx::Result<Option<Verifie>> {
    if !forme_valable(clair) {
        return Ok(None);
    }
    let ligne: Option<Ligne> = sqlx::query_as(
        "SELECT email, user_id, organisation_id FROM email_tokens
          WHERE token_hash = ? AND kind = ? AND used_at IS NULL AND expires_at > ?",
    )
    .bind(hash(clair))
    .bind(genre.as_str())
    .bind(now)
    .fetch_optional(db)
    .await?;
    Ok(ligne.map(|(email, user_id, organisation_id)| Verifie {
        email,
        user_id,
        organisation_id,
    }))
}

/// `POST` : consomme le jeton, une seule fois. `None` si un autre l'a déjà
/// consommé, s'il a expiré, s'il est d'un autre genre ou inconnu : la même
/// réponse dans tous les cas. Appelée dans la transaction qui écrit la suite
/// (création du compte), pour que l'usage et ses effets réussissent ou
/// échouent ensemble.
pub async fn consommer<'e>(
    db: impl SqliteExecutor<'e>,
    genre: Genre,
    clair: &str,
    now: i64,
) -> sqlx::Result<Option<Verifie>> {
    if !forme_valable(clair) {
        return Ok(None);
    }
    let ligne: Option<Ligne> = sqlx::query_as(
        "UPDATE email_tokens SET used_at = ?1
          WHERE token_hash = ?2 AND kind = ?3 AND used_at IS NULL AND expires_at > ?1
          RETURNING email, user_id, organisation_id",
    )
    .bind(now)
    .bind(hash(clair))
    .bind(genre.as_str())
    .fetch_optional(db)
    .await?;
    Ok(ligne.map(|(email, user_id, organisation_id)| Verifie {
        email,
        user_id,
        organisation_id,
    }))
}

/// Note le résultat d'un envoi sur la ligne du jeton : l'heure s'il est
/// parti, un code court sinon (jamais l'adresse ni le texte du relais).
pub async fn marquer_envoi(
    db: &SqlitePool,
    clair: &str,
    now: i64,
    essais: u8,
    echec: Option<&Echec>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE email_tokens SET sent_at = ?, send_error = ?, attempts = ? WHERE token_hash = ?",
    )
    .bind(echec.is_none().then_some(now))
    .bind(echec.map(Echec::code))
    .bind(i64::from(essais))
    .bind(hash(clair))
    .execute(db)
    .await?;
    Ok(())
}

/// Efface les jetons dont l'usage ou l'expiration date de plus de 30 jours,
/// et les lignes de plafonds de plus de deux jours. Rend le nombre de jetons
/// effacés. Lancée chaque heure (`main.rs`).
pub async fn purger(db: &SqlitePool, now: i64) -> sqlx::Result<u64> {
    let jetons = sqlx::query("DELETE FROM email_tokens WHERE COALESCE(used_at, expires_at) < ?")
        .bind(now - PURGE_APRES)
        .execute(db)
        .await?
        .rows_affected();
    sqlx::query("DELETE FROM courrier_envois WHERE envoye_le < ?")
        .bind(now - ENVOIS_APRES)
        .execute(db)
        .await?;
    Ok(jetons)
}
