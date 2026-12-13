//! Bascule entre les comptes de l'atelier (SPEC, « dashu — Bascule entre les
//! comptes de l'atelier »), sur le modèle de la validation : dashu range un
//! souhait, l'hôte le lit et agit seul.
//!
//! * Rémi clique « Passer à compteX » (onglet Quota de l'outil Mémoire, ou la
//!   notification de bascule), confirme, et la page `POST /memoire/bascule`
//!   (session web d'un administrateur, jeton CSRF ; jamais l'API, le MCP ni
//!   Hermès) appelle [`demander`] : une ligne `vers` + date, rien d'autre.
//! * L'agent de l'hôte lit le souhait par `dashu-validation bascule-lire`
//!   ([`lire`], une fois), lance sa commande fixe dans l'atelier, puis
//!   dépose le résultat par `bascule-resultat` ([`resultat`]).
//! * [`remind`] (boucle des rappels) notifie « Bascule faite » ou « Bascule
//!   refusée », une fois.

use anyhow::ensure;
use sqlx::SqlitePool;

use super::{clean, envoyer, truncate};
use crate::AppState;
use crate::push::Payload;

/// Les deux comptes de l'atelier : rien d'autre n'est accepté.
pub const COMPTES: [&str; 2] = ["compte1", "compte2"];
/// Un souhait non lu à temps n'est plus rendu (l'hôte refuse aussi au-delà).
pub const VIE: i64 = 5 * 60;
/// Plafonds : une bascule toutes les 10 minutes, 6 par 24 heures.
pub const PAUSE: i64 = 10 * 60;
pub const PLAFOND: i64 = 6;
/// Texte du résultat, sur l'entrée standard.
pub const MAX_ENTREE: usize = 512;
const MAX_TEXTE: usize = 200;
/// Les lignes plus vieilles sont effacées.
const GARDE: i64 = 30 * 24 * 3600;

pub fn compte_valide(compte: &str) -> bool {
    COMPTES.contains(&compte)
}

/// Ce que donne un clic.
#[derive(Debug, PartialEq, Eq)]
pub enum Demande {
    Deposee,
    /// Une bascule déjà demandée il y a moins de 10 minutes.
    TropTot,
    /// 6 bascules dans les dernières 24 heures.
    Plafond,
}

/// Range le souhait de basculer vers `vers`, si les plafonds le permettent.
/// Les contrôles et l'insertion forment une seule requête : deux clics qui
/// se croisent ne passent pas tous les deux.
pub async fn demander(db: &SqlitePool, vers: &str, now: i64) -> anyhow::Result<Demande> {
    ensure!(compte_valide(vers), "compte inconnu : compte1 ou compte2");
    let fait = sqlx::query(
        "INSERT INTO bascules (vers, cree_le)
         SELECT ?1, ?2
         WHERE NOT EXISTS (SELECT 1 FROM bascules WHERE cree_le > ?2 - ?3)
           AND (SELECT count(*) FROM bascules WHERE cree_le > ?2 - 86400) < ?4",
    )
    .bind(vers)
    .bind(now)
    .bind(PAUSE)
    .bind(PLAFOND)
    .execute(db)
    .await?
    .rows_affected();
    if fait == 1 {
        return Ok(Demande::Deposee);
    }
    let recente: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM bascules WHERE cree_le > ? - ?)")
            .bind(now)
            .bind(PAUSE)
            .fetch_one(db)
            .await?;
    Ok(if recente {
        Demande::TropTot
    } else {
        Demande::Plafond
    })
}

/// `bascule-lire` : le souhait le plus récent, non lu et de moins de
/// 5 minutes, en une ligne `compte1|compte2 <date>`, une seule fois ; `None`
/// sinon. Toute autre ligne en attente expire.
pub async fn lire(db: &SqlitePool, now: i64) -> anyhow::Result<Option<String>> {
    let mut tx = db.begin().await?;
    let souhait: Option<(i64, String, i64)> = sqlx::query_as(
        "SELECT id, vers, cree_le FROM bascules
         WHERE statut = 'attente' AND cree_le > ? AND cree_le <= ?
         ORDER BY id DESC LIMIT 1",
    )
    .bind(now - VIE)
    .bind(now)
    .fetch_optional(&mut *tx)
    .await?;
    let lu = souhait.as_ref().map_or(0, |s| s.0);
    sqlx::query(
        "UPDATE bascules SET statut = CASE WHEN id = ? THEN 'lue' ELSE 'expiree' END
         WHERE statut = 'attente'",
    )
    .bind(lu)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(souhait
        .filter(|(_, vers, _)| compte_valide(vers))
        .map(|(_, vers, cree)| format!("{vers} {cree}")))
}

/// `bascule-resultat <faite|refusee>` : le texte court de l'hôte (nettoyé,
/// 200 caractères au plus), pour le dernier souhait lu ; une seule fois.
pub async fn resultat(db: &SqlitePool, statut: &str, texte: &[u8]) -> anyhow::Result<()> {
    ensure!(
        matches!(statut, "faite" | "refusee"),
        "résultat inconnu : faite ou refusee attendus"
    );
    ensure!(
        texte.len() <= MAX_ENTREE,
        "plus de {MAX_ENTREE} octets de texte"
    );
    let texte = truncate(&clean(&String::from_utf8_lossy(texte)), MAX_TEXTE);
    let fait = sqlx::query(
        "UPDATE bascules SET statut = ?, resultat = ?
         WHERE id = (SELECT max(id) FROM bascules WHERE statut = 'lue')",
    )
    .bind(statut)
    .bind(texte)
    .execute(db)
    .await?
    .rows_affected();
    ensure!(fait == 1, "aucune bascule lue en attente de résultat");
    Ok(())
}

fn payload(id: i64, vers: &str, statut: &str, texte: &str) -> Payload {
    let (title, defaut) = if statut == "faite" {
        ("Bascule faite", format!("{vers} reprend le travail."))
    } else {
        ("Bascule refusée", "Raison inconnue.".to_string())
    };
    Payload {
        title: title.into(),
        body: if texte.is_empty() {
            defaut
        } else {
            texte.to_string()
        },
        url: "/memoire/quota".into(),
        tag: format!("bascule-{id}"),
    }
}

/// Une passe, appelée chaque minute par `push::remind` : la notification de
/// chaque résultat, une fois, aux appareils des administrateurs (réessayée
/// pendant 24 heures si aucun n'est atteint) ; puis efface les lignes de
/// plus de 30 jours.
pub async fn remind(state: &AppState, now: i64) -> anyhow::Result<()> {
    let db = &state.db;
    let resultats: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
        "SELECT id, vers, statut, resultat FROM bascules
         WHERE statut IN ('faite', 'refusee') AND notifie_le IS NULL AND cree_le > ?",
    )
    .bind(now - 24 * 3600)
    .fetch_all(db)
    .await?;
    if !resultats.is_empty() {
        let admins: Vec<i64> = sqlx::query_scalar("SELECT id FROM users WHERE is_admin = 1")
            .fetch_all(db)
            .await?;
        for (id, vers, statut, texte) in resultats {
            let payload = payload(id, &vers, &statut, texte.as_deref().unwrap_or_default());
            if envoyer(state, &admins, &payload).await > 0 {
                sqlx::query("UPDATE bascules SET notifie_le = ? WHERE id = ?")
                    .bind(now)
                    .bind(id)
                    .execute(db)
                    .await?;
            }
        }
    }
    sqlx::query("DELETE FROM bascules WHERE cree_le < ?")
        .bind(now - GARDE)
        .execute(db)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comptes() {
        assert!(compte_valide("compte1") && compte_valide("compte2"));
        for c in ["compte3", "compte1; rm", "", "Compte1", "compte1 "] {
            assert!(!compte_valide(c), "{c}");
        }
    }

    #[test]
    fn textes() {
        let p = payload(3, "compte2", "faite", "");
        assert_eq!(
            (p.title.as_str(), p.body.as_str()),
            ("Bascule faite", "compte2 reprend le travail.")
        );
        let p = payload(3, "compte2", "refusee", "la session travaille");
        assert_eq!(
            (p.title.as_str(), p.body.as_str()),
            ("Bascule refusée", "la session travaille")
        );
        assert_eq!(p.tag, "bascule-3");
    }
}
