//! Mots interdits dans ce que les autres voient d'un compte (règle 1.2 de
//! l'App Store ; SPEC, « Signaler et bloquer ») : prénom et nom, `@nom`, nom
//! d'un espace partagé. Jamais le contenu des notes. Un refus à la saisie,
//! rien de plus : ni score, ni signalement, ni IA.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::commands::fold;

/// Le filtre est-il en service (`SIGNALEMENT_ACTIF=1`) ? Global plutôt que
/// passé à chaque fonction qui range un nom : un serveur n'a qu'un réglage.
static ACTIF: AtomicBool = AtomicBool::new(false);

/// Met le filtre en service (`AppState::new`), jusqu'à l'arrêt du processus.
pub fn activer() {
    ACTIF.store(true, Ordering::Relaxed);
}

/// Ce que lit la personne refusée.
pub const REFUS: &str = "Ce nom contient un mot interdit : choisis-en un autre.";

/// Insultes, en minuscules sans accents, pluriels compris.
/// raccourci : liste courte de mots sans autre sens. Un nom de famille, un
/// prénom ou un mot de cours n'y entre pas (Nègre, Batard, Viol, Pede, Nazi) :
/// le signalement traite le reste.
const INTERDITS: &[&str] = &[
    "connard",
    "connards",
    "connasse",
    "connasses",
    "salope",
    "salopes",
    "salopard",
    "salopards",
    "pute",
    "putes",
    "putain",
    "putains",
    "petasse",
    "petasses",
    "pouffiasse",
    "pouffiasses",
    "encule",
    "encules",
    "enculee",
    "enculees",
    "enculer",
    "enfoire",
    "enfoires",
    "niquer",
    "bougnoule",
    "bougnoules",
    "youpin",
    "youpins",
    "youpine",
    "youpines",
    "youtre",
    "youtres",
    "tarlouze",
    "tarlouzes",
    "tafiole",
    "tafioles",
    "tantouze",
    "tantouzes",
    "fuck",
    "fucker",
    "fuckers",
    "fucking",
    "motherfucker",
    "bitch",
    "bitches",
    "nigger",
    "niggers",
    "nigga",
    "niggas",
    "faggot",
    "faggots",
];

/// Le texte contient-il un mot interdit ? Mots entiers seulement (tout signe
/// qui n'est pas une lettre sépare : `jean.connard42`), sans accents ni casse.
/// Toujours faux tant que le filtre n'est pas en service.
pub fn interdit(texte: &str) -> bool {
    ACTIF.load(Ordering::Relaxed) && contient(texte)
}

fn contient(texte: &str) -> bool {
    fold(texte)
        .split(|c: char| !c.is_alphabetic())
        .any(|mot| INTERDITS.contains(&mot))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_mots_entiers_sont_refuses() {
        for texte in [
            "connard",
            "CONNARD",
            "Sale Enculé",
            "jean.connard",
            "connard42",
            "les-salopes",
            "Pétasse !",
        ] {
            assert!(contient(texte), "{texte}");
        }
    }

    #[test]
    fn les_vrais_noms_passent() {
        for texte in [
            "",
            "Connart",
            "Connardeau",
            "Puteaux",
            "Mairie de Puteaux",
            "Nègre",
            "Batard",
            "Viol",
            "Pede",
            "Nazi Karimi",
            "Dick Rivers",
            "Scunthorpe",
            "Fuchs",
            "Enculturation",
            "Dupont-Salopette",
            "L'Allemagne nazie, révisions",
            "Concours",
        ] {
            assert!(!contient(texte), "{texte}");
        }
    }
}
