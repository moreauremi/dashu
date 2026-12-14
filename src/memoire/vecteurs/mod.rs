//! Recherche vectorielle de la mémoire : chaque texte devient un vecteur
//! (« embedding ») dont la proximité avec celui d'une question dit la
//! ressemblance de sens, en plus de la recherche par mots (FTS5).
//!
//! `morceaux` coupe les textes, `stockage` range morceaux et vecteurs dans
//! l'index, `fond` calcule les vecteurs en tâche de fond, `recherche`
//! classe par le sens et fusionne avec la recherche par mots. `modele` porte le vrai encodeur (multilingual-e5-small, exécuté par
//! candle, poids lus dans un dossier et vérifiés par SHA-256) ; `Factice`
//! sert aux tests, sans modèle. `modele` n'existe qu'avec l'option
//! `vecteurs` (active par défaut, coupée dans l'image Docker).

pub mod fond;
#[cfg(feature = "vecteurs")]
pub mod modele;
pub mod morceaux;
pub mod recherche;
pub mod stockage;

use sha2::{Digest, Sha256};

#[cfg(feature = "vecteurs")]
pub use modele::E5;

/// Ce qui transforme des textes en vecteurs normalisés (norme 1), un par
/// texte, dans l'ordre.
pub trait Encodeur {
    fn encoder(&self, textes: &[&str]) -> anyhow::Result<Vec<Vec<f32>>>;
}

/// Encodeur des tests : un vecteur pseudo-aléatoire tiré du SHA-256 du
/// texte. Déterministe, sans aucun sens (deux textes voisins ne sont pas
/// proches).
pub struct Factice {
    pub dims: usize,
}

impl Encodeur for Factice {
    fn encoder(&self, textes: &[&str]) -> anyhow::Result<Vec<Vec<f32>>> {
        Ok(textes
            .iter()
            .map(|texte| {
                let graine = Sha256::digest(texte.as_bytes());
                let mut v: Vec<f32> = (0u32..)
                    .flat_map(|bloc| {
                        let octets = Sha256::new()
                            .chain_update(graine)
                            .chain_update(bloc.to_le_bytes())
                            .finalize();
                        octets
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|c| u32::from_le_bytes(*c) as f32 / u32::MAX as f32 - 0.5)
                            .collect::<Vec<_>>()
                    })
                    .take(self.dims)
                    .collect();
                normaliser(&mut v);
                v
            })
            .collect())
    }
}

/// Ramène `v` à la norme 1 (inchangé s'il est nul).
pub(crate) fn normaliser(v: &mut [f32]) {
    let norme = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norme > 0.0 {
        v.iter_mut().for_each(|x| *x /= norme);
    }
}

/// Similarité cosinus de deux vecteurs déjà normalisés : leur produit
/// scalaire (1 identiques, 0 sans rapport).
pub fn cosinus(a: &[f32], b: &[f32]) -> f32 {
    debug_assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factice_deterministe_et_norme() {
        let f = Factice { dims: 384 };
        let a = f.encoder(&["bonjour", "au revoir"]).unwrap();
        let b = f.encoder(&["bonjour"]).unwrap();
        assert_eq!(a[0], b[0]);
        assert_eq!(a[0].len(), 384);
        assert!((cosinus(&a[0], &a[0]) - 1.0).abs() < 1e-5);
        assert!(cosinus(&a[0], &a[1]).abs() < 0.5);
    }

    #[test]
    fn cosinus_simple() {
        assert_eq!(cosinus(&[1.0, 0.0], &[0.0, 1.0]), 0.0);
        let mut v = vec![3.0, 4.0];
        normaliser(&mut v);
        assert_eq!(v, vec![0.6, 0.8]);
        assert!((cosinus(&v, &v) - 1.0).abs() < 1e-6);
    }
}
