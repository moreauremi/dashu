//! Le locataire d'un service mémoire multi-locataire (SPEC, étapes 4 à 7).
//!
//! Un `Locataire` ne se construit que par validation : `principal`, ou
//! exactement 16 chiffres hexadécimaux minuscules. Rien d'autre ne peut
//! entrer dans un chemin de fichier.

use super::client::Memoire;
use crate::AppState;
use crate::time;
use crate::web::{AppError, AppResult};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locataire(String);

impl Locataire {
    pub const PRINCIPAL: &'static str = "principal";

    pub fn valider(s: &str) -> Result<Self, String> {
        let hex16 = s.len() == 16 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if s == Self::PRINCIPAL || hex16 {
            Ok(Self(s.to_owned()))
        } else {
            Err("identifiant de locataire invalide".into())
        }
    }

    /// Tire un nouvel identifiant (16 hex), jamais `principal`.
    pub fn nouveau() -> Self {
        let octets: [u8; 8] = rand::random();
        Self(octets.iter().map(|b| format!("{b:02x}")).collect())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `<racine>/comptes/<id>` ; `None` pour `principal` (son emplacement est
    /// celui de la configuration actuelle : `MEMOIRE_VAULT`, `MEMOIRE_RUNS`,
    /// `DATABASE_URL`).
    pub fn base(&self, racine: &Path) -> Option<PathBuf> {
        (self.0 != Self::PRINCIPAL).then(|| racine.join("comptes").join(&self.0))
    }

    /// `(comptes/<id>/vault, comptes/<id>/runs)` sous `racine`.
    pub fn chemins(&self, racine: &Path) -> Option<(PathBuf, PathBuf)> {
        let base = self.base(racine)?;
        Some((base.join("vault"), base.join("runs")))
    }

    /// L'index SQLite du locataire : `comptes/<id>/index.db`.
    pub fn index(&self, racine: &Path) -> Option<PathBuf> {
        Some(self.base(racine)?.join("index.db"))
    }
}

/// Le locataire de ce compte, créé au premier besoin : tiré par dashu,
/// enregistré, puis créé dans le service (idempotent). Il ne vient que de la
/// table `memoire_locataires`, jamais d'une requête.
pub async fn locataire_du_compte(
    state: &AppState,
    memoire: &Memoire,
    user_id: i64,
) -> AppResult<Arc<Memoire>> {
    let tire = Locataire::nouveau();
    let tire = tire.as_str();
    let now = time::now();
    let neuf = sqlx::query!(
        "INSERT INTO memoire_locataires (user_id, locataire, cree_le) VALUES (?, ?, ?)
         ON CONFLICT (user_id) DO NOTHING",
        user_id,
        tire,
        now
    )
    .execute(&state.db)
    .await?
    .rows_affected()
        > 0;
    if neuf && let Err(error) = memoire.creer_locataire(tire).await {
        // Pas de ligne sans espace : la prochaine ouverture recommence.
        sqlx::query!("DELETE FROM memoire_locataires WHERE user_id = ?", user_id)
            .execute(&state.db)
            .await?;
        return Err(AppError::Unavailable(error.message()));
    }
    let id = sqlx::query_scalar!(
        "SELECT locataire FROM memoire_locataires WHERE user_id = ?",
        user_id
    )
    .fetch_one(&state.db)
    .await?;
    let vue = memoire.chez(&id).ok_or(AppError::NotFound)?;
    Ok(Arc::new(vue))
}

/// Supprime la mémoire d'un compte : son locataire dans le service, puis sa
/// ligne `memoire_locataires` (la prochaine ouverture en tire un neuf, vide).
/// Service injoignable ou refus : rien n'est retiré, la ligne reste et l'appel
/// peut recommencer. Un compte sans locataire : rien à faire. À appeler aussi
/// quand dashu saura supprimer un compte.
pub async fn supprimer_du_compte(
    state: &AppState,
    memoire: &Memoire,
    user_id: i64,
) -> AppResult<()> {
    let Some(id) = sqlx::query_scalar!(
        "SELECT locataire FROM memoire_locataires WHERE user_id = ?",
        user_id
    )
    .fetch_optional(&state.db)
    .await?
    else {
        return Ok(());
    };
    memoire
        .supprimer_locataire(&id)
        .await
        .map_err(|error| AppError::Unavailable(error.message()))?;
    sqlx::query!("DELETE FROM memoire_locataires WHERE user_id = ?", user_id)
        .execute(&state.db)
        .await?;
    tracing::info!(locataire = id, "mémoire du compte supprimée");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refus() {
        for s in [
            "",
            "Principal",
            "PRINCIPAL",
            "..",
            "a/b",
            "a\\b",
            "0123456789abcde\0",
            "0123456789abcde",
            "0123456789abcdef0",
            "0123456789ABCDEF",
            "0123456789abcdeg",
            " 0123456789abcde",
            "principal ",
            "../../etc/passwd",
        ] {
            assert!(Locataire::valider(s).is_err(), "{s:?}");
        }
    }

    #[test]
    fn acceptes_et_tirage() {
        assert!(Locataire::valider("principal").is_ok());
        assert!(Locataire::valider("0123456789abcdef").is_ok());
        let (a, b) = (Locataire::nouveau(), Locataire::nouveau());
        assert_eq!(Locataire::valider(a.as_str()), Ok(a.clone()));
        assert_ne!(a, b);
        assert_ne!(a.as_str(), "principal");
    }

    #[test]
    fn chemins_sous_la_racine() {
        let racine = Path::new("/srv/x");
        let l = Locataire::valider("0123456789abcdef").unwrap();
        let (v, r) = l.chemins(racine).unwrap();
        assert_eq!(v, racine.join("comptes/0123456789abcdef/vault"));
        assert_eq!(r, racine.join("comptes/0123456789abcdef/runs"));
        assert_eq!(
            l.index(racine).unwrap(),
            racine.join("comptes/0123456789abcdef/index.db")
        );
        assert!(
            Locataire::valider("principal")
                .unwrap()
                .chemins(racine)
                .is_none()
        );
    }
}
