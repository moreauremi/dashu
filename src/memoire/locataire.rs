//! Le locataire d'un service mémoire multi-locataire (SPEC, étapes 4 à 7).
//!
//! Un `Locataire` ne se construit que par validation : `principal`, ou
//! exactement 16 chiffres hexadécimaux minuscules. Rien d'autre ne peut
//! entrer dans un chemin de fichier.

use std::path::{Path, PathBuf};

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
