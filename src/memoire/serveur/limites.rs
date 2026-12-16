//! Quotas de stockage et limites d'appels des locataires autres que
//! `principal` (SPEC, « Quotas » et « Outils MCP de dashu » ; chiffres de
//! Rémi, 16 déc. 2026). `principal` n'a ni quota ni limite.

use std::collections::HashMap;
use std::sync::Mutex;

/// Quotas de stockage d'un locataire. Réglables seulement par les tests.
#[derive(Clone, Copy, Debug)]
pub struct Quotas {
    /// Nombre de notes (archives comprises).
    pub notes: i64,
    /// Octets des fichiers de notes.
    pub vault_octets: i64,
    /// Octets d'une note.
    pub note_octets: usize,
}

impl Default for Quotas {
    fn default() -> Self {
        Quotas {
            notes: 2_000,
            vault_octets: 50 * 1024 * 1024,
            note_octets: 256 * 1024,
        }
    }
}

/// Les deux familles d'appels limitées.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Classe {
    /// `lire`, `chercher`, routes REST de lecture.
    Lecture,
    /// `ecrire`, `modifier`, `archiver`.
    Ecriture,
}

impl Classe {
    /// (par minute, par jour).
    fn plafonds(self) -> (u32, u32) {
        match self {
            Classe::Lecture => (60, 2_000),
            Classe::Ecriture => (10, 200),
        }
    }
}

const MINUTE: i64 = 60;
const JOUR: i64 = 86_400;

/// (minute, appels dans la minute, jour, appels dans le jour).
type Compteurs = (i64, u32, i64, u32);

/// Compteurs en mémoire par locataire et par classe, en fenêtres fixes (une
/// minute, un jour UTC) : le plus simple qui borne juste. Raccourci : en
/// bordure de fenêtre, une rafale peut atteindre le double du plafond.
#[derive(Default)]
pub struct Limiteur {
    table: Mutex<HashMap<(String, Classe), Compteurs>>,
}

impl Limiteur {
    /// Compte un appel à l'instant `now` (secondes Unix). Au-delà d'un
    /// plafond : `Err(secondes à attendre)`, et l'appel n'est pas compté.
    pub fn verifier(&self, locataire: &str, classe: Classe, now: i64) -> Result<(), i64> {
        let (max_min, max_jour) = classe.plafonds();
        let mut table = self.table.lock().unwrap_or_else(|e| e.into_inner());
        let e = table
            .entry((locataire.to_string(), classe))
            .or_insert((0, 0, 0, 0));
        if e.0 != now.div_euclid(MINUTE) {
            (e.0, e.1) = (now.div_euclid(MINUTE), 0);
        }
        if e.2 != now.div_euclid(JOUR) {
            (e.2, e.3) = (now.div_euclid(JOUR), 0);
        }
        if e.3 >= max_jour {
            return Err(JOUR - now.rem_euclid(JOUR));
        }
        if e.1 >= max_min {
            return Err(MINUTE - now.rem_euclid(MINUTE));
        }
        e.1 += 1;
        e.3 += 1;
        Ok(())
    }
}

/// Le message de refus, pour REST comme pour MCP.
pub fn message_trop_d_appels(secondes: i64) -> String {
    format!("trop d'appels, réessaie dans {secondes} s")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minute_puis_jour_et_locataires_separes() {
        let l = Limiteur::default();
        let t0 = 10 * JOUR + 5;
        for _ in 0..10 {
            assert!(l.verifier("a", Classe::Ecriture, t0).is_ok());
        }
        assert_eq!(l.verifier("a", Classe::Ecriture, t0), Err(55));
        // Autre locataire, autre classe : non gênés.
        assert!(l.verifier("b", Classe::Ecriture, t0).is_ok());
        assert!(l.verifier("a", Classe::Lecture, t0).is_ok());
        // La minute suivante, le compteur repart.
        assert!(l.verifier("a", Classe::Ecriture, t0 + 55).is_ok());
        // Plafond du jour : 200 écritures, puis refus jusqu'à minuit.
        let l = Limiteur::default();
        for i in 0..200 {
            assert!(
                l.verifier("a", Classe::Ecriture, 10 * JOUR + i * 61)
                    .is_ok()
            );
        }
        assert_eq!(
            l.verifier("a", Classe::Ecriture, 10 * JOUR + 200 * 61),
            Err(JOUR - 200 * 61)
        );
        assert!(l.verifier("a", Classe::Ecriture, 11 * JOUR).is_ok());
    }
}
