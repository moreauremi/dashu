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

/// Deux hachages à la fois au plus : Argon2 prend de la mémoire, et une vague
/// d'inscriptions (le lien d'une école) ne doit pas en lancer des centaines
/// ensemble sous la limite de mémoire du service.
static HACHAGES: Semaphore = Semaphore::const_new(2);
/// Plus grand nombre de hachages vus en même temps (test).
#[cfg(test)]
static PIC: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(test)]
static EN_COURS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Hache un mot de passe. Le résultat (« $argon2id$v=19$… ») contient
/// l'algorithme, ses paramètres et un sel aléatoire propre à ce hachage.
pub async fn hash(password: String) -> anyhow::Result<String> {
    let _place = HACHAGES.acquire().await?;
    tokio::task::spawn_blocking(move || {
        #[cfg(test)]
        {
            use std::sync::atomic::Ordering::SeqCst;
            PIC.fetch_max(EN_COURS.fetch_add(1, SeqCst) + 1, SeqCst);
        }
        let hashed = hash_blocking(&password);
        #[cfg(test)]
        EN_COURS.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        hashed
    })
    .await?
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
    tokio::task::spawn_blocking(move || {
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
    async fn au_plus_deux_hachages_a_la_fois() {
        use std::sync::atomic::Ordering::SeqCst;
        let taches: Vec<_> = (0..8)
            .map(|i| tokio::spawn(hash(format!("mot de passe numéro {i}"))))
            .collect();
        for tache in taches {
            tache.await.unwrap().unwrap();
        }
        // Le compteur est partagé par tous les tests du binaire : seuls les
        // hachages de celui-ci le font monter, et jamais au-delà de la limite.
        let pic = PIC.load(SeqCst);
        assert!(pic <= 2, "{pic} hachages en même temps");
    }

    #[tokio::test]
    async fn compte_inconnu_toujours_refuse() {
        assert!(!verify("peu importe".into(), None).await);
    }
}
