//! Mots de passe : hachage et vérification en Argon2id.
//!
//! Argon2 est volontairement lent et gourmand en mémoire ; les calculs
//! partent donc dans `spawn_blocking` pour ne pas figer le serveur.

use std::sync::LazyLock;

use tokio::sync::Semaphore;

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};

pub const MIN_LENGTH: usize = 12;

/// Deux calculs à la fois au plus, hachages et vérifications ensemble : chacun
/// prend 19 Mio, et une vague de connexions ou d'inscriptions (une classe) ne
/// doit pas en lancer des dizaines sous la limite de mémoire du service. Les
/// suivants attendent leur tour, sans être refusés.
static CALCULS: Semaphore = Semaphore::const_new(2);
/// Plus grand nombre de calculs vus en même temps (test).
#[cfg(test)]
static PIC: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(test)]
static EN_COURS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Lance un calcul Argon2 quand une place se libère. La place est rendue à la
/// fin du calcul lui-même : une requête abandonnée ne l'arrête pas.
async fn calcul<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> anyhow::Result<T> {
    let place = CALCULS.acquire().await?;
    Ok(tokio::task::spawn_blocking(move || {
        let _place = place;
        #[cfg(test)]
        {
            use std::sync::atomic::Ordering::SeqCst;
            PIC.fetch_max(EN_COURS.fetch_add(1, SeqCst) + 1, SeqCst);
        }
        let resultat = f();
        #[cfg(test)]
        EN_COURS.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        resultat
    })
    .await?)
}

/// Hache un mot de passe. Le résultat (« $argon2id$v=19$… ») contient
/// l'algorithme, ses paramètres et un sel aléatoire propre à ce hachage.
pub async fn hash(password: String) -> anyhow::Result<String> {
    calcul(move || hash_blocking(&password)).await?
}

fn hash_blocking(password: &str) -> anyhow::Result<String> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|e| anyhow::anyhow!("hachage du mot de passe : {e}"))
}

/// Hachage d'un mot de passe que personne ne connaît, calculé une fois.
static DUMMY_HASH: LazyLock<String> =
    LazyLock::new(|| hash_blocking(&crate::web::csrf::random_token()).expect("hachage factice"));

/// Vérifie un mot de passe.
///
/// Si le compte n'existe pas ou n'a pas de mot de passe (`stored` vaut
/// `None`), on fait quand même un calcul Argon2 complet contre un hachage
/// factice : la réponse met le même temps, ce qui empêche de deviner quels
/// emails ont un compte en chronométrant le formulaire.
pub async fn verify(password: String, stored: Option<String>) -> bool {
    calcul(move || {
        let (hash, known) = match stored.as_deref() {
            Some(hash) => (hash, true),
            None => (DUMMY_HASH.as_str(), false),
        };
        let Ok(parsed) = PasswordHash::new(hash) else {
            return false;
        };
        let matches = Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok();
        matches && known
    })
    .await
    .unwrap_or(false)
}

/// Mot de passe redemandé à quelqu'un de déjà connecté : est-ce celui de ce
/// compte ? Un refus va au journal, comme à la connexion.
pub(crate) async fn est_le_sien(
    db: &sqlx::SqlitePool,
    user: i64,
    saisie: String,
) -> sqlx::Result<bool> {
    let stored = sqlx::query_scalar!("SELECT password_hash FROM users WHERE id = ?", user)
        .fetch_one(db)
        .await?;
    let juste = verify(saisie, stored).await;
    if !juste {
        tracing::warn!("mot de passe redemandé : refusé");
    }
    Ok(juste)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn hachage_et_verification() {
        let hashed = hash("correct horse battery".into()).await.unwrap();
        assert!(hashed.starts_with("$argon2id$"));
        assert!(verify("correct horse battery".into(), Some(hashed.clone())).await);
        assert!(!verify("mauvais mot de passe".into(), Some(hashed)).await);
    }

    #[tokio::test]
    async fn deux_hachages_du_meme_mot_de_passe_different() {
        // Sel aléatoire par hachage.
        let a = hash("correct horse battery".into()).await.unwrap();
        let b = hash("correct horse battery".into()).await.unwrap();
        assert_ne!(a, b);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn au_plus_deux_calculs_a_la_fois() {
        use std::sync::atomic::Ordering::SeqCst;
        // Des requêtes abandonnées en plein calcul gardent leur place.
        let abandons: Vec<_> = (0..8)
            .map(|_| tokio::spawn(verify("abandonné".into(), None)))
            .collect();
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        abandons.iter().for_each(|tache| tache.abort());

        let verifications: Vec<_> = (0..8)
            .map(|_| tokio::spawn(verify("mauvais mot de passe".into(), None)))
            .collect();
        let taches: Vec<_> = (0..8)
            .map(|i| tokio::spawn(hash(format!("mot de passe numéro {i}"))))
            .collect();
        for tache in taches {
            tache.await.unwrap().unwrap();
        }
        for tache in verifications {
            assert!(!tache.await.unwrap());
        }
        // Le compteur est partagé par tous les tests du binaire : seuls les
        // calculs de celui-ci le font monter, et jamais au-delà de la limite.
        let pic = PIC.load(SeqCst);
        assert!(pic <= 2, "{pic} calculs en même temps");
    }

    #[tokio::test]
    async fn compte_inconnu_toujours_refuse() {
        assert!(!verify("peu importe".into(), None).await);
    }
}
