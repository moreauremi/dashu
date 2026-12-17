//! L'onglet « Équipe » : le rangement des notes et des runs par agent.
//!
//! Fonctions pures, sans appel au service : la page (`pages.rs`) lit les
//! notes taguées `equipe` et les runs, ce module décide qui est un agent et
//! à qui va chaque run. Un nom lu dans un titre ne donne aucun droit : il
//! sert à ranger, rien d'autre.

use super::modele::{NoteResume, slugify};

/// Le tag des carnets et des notes de travail des agents.
pub const TAG: &str = "equipe";
/// Début du slug d'un carnet d'agent.
const PREFIXE: &str = "agent-";
/// Longueur maximale d'un nom d'agent lu dans un titre de run.
const NOM_MAX: usize = 60;

/// Un agent : son carnet (la note qui porte son nom) et ses notes de travail.
pub struct Carnet<'a> {
    pub carnet: &'a NoteResume,
    pub travail: Vec<&'a NoteResume>,
}

/// Range les notes `equipe` par agent. Un carnet est une note taguée
/// `equipe`, au slug `agent-…`, qu'aucune autre note du groupe ne précède
/// (`slug + "-"` en préfixe) ; les autres sont des notes de travail, rangées
/// chez le carnet qui les précède. C'est le préfixe qui décide, pas le nom
/// cité dedans : `agent-a-b-recrutement-c-d` est une note de A B.
pub fn carnets(notes: &[NoteResume]) -> Vec<Carnet<'_>> {
    let groupe: Vec<&NoteResume> = notes
        .iter()
        .filter(|n| n.slug.starts_with(PREFIXE) && n.tags.iter().any(|t| t == TAG))
        .collect();
    let precede = |autre: &NoteResume, n: &NoteResume| {
        n.slug.len() > autre.slug.len()
            && n.slug.starts_with(&autre.slug)
            && n.slug.as_bytes()[autre.slug.len()] == b'-'
    };
    let mut agents: Vec<Carnet> = groupe
        .iter()
        .filter(|n| !groupe.iter().any(|autre| precede(autre, n)))
        .map(|&carnet| Carnet {
            carnet,
            travail: Vec::new(),
        })
        .collect();
    for note in &groupe {
        if let Some(agent) = agents.iter_mut().find(|a| precede(a.carnet, note)) {
            agent.travail.push(note);
        }
    }
    agents
}

/// Le nom d'un agent lu dans le titre d'un run : « Tu es Élodie Perrin,
/// testeuse… » donne « Élodie Perrin ». Deux à quatre mots à majuscule
/// initiale, jusqu'à la première virgule, 60 caractères au plus ; sinon rien.
pub fn nom_d_agent(titre: &str) -> Option<String> {
    let reste = titre.trim_start().strip_prefix("Tu es ")?;
    let nom = reste.split(',').next()?.trim();
    let mots = nom.split_whitespace().count();
    let majuscules = nom
        .split_whitespace()
        .all(|m| m.chars().next().is_some_and(char::is_uppercase));
    ((2..=4).contains(&mots) && majuscules && nom.chars().count() <= NOM_MAX)
        .then(|| nom.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Le slug du carnet d'un agent nommé : `agent-` et le nom sans accents.
pub fn slug_du_carnet(nom: &str) -> String {
    format!("{PREFIXE}{}", slugify(nom))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memoire::modele::NoteType;

    fn note(slug: &str, tags: &[&str]) -> NoteResume {
        NoteResume {
            slug: slug.to_string(),
            title: slug.to_string(),
            note_type: NoteType::Project,
            description: String::new(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            pinned: false,
            updated: String::new(),
            snippet: None,
        }
    }

    #[test]
    fn nom_d_agent_lu_dans_le_titre() {
        let nom = nom_d_agent;
        assert_eq!(
            nom("Tu es Élodie Perrin, testeuse (grade junior)").as_deref(),
            Some("Élodie Perrin")
        );
        assert_eq!(nom("Tu reprends l'étape 1, puis la 2"), None);
        assert_eq!(nom("Tu es en retard"), None);
        assert_eq!(nom("Tu es Anne, dev"), None); // un seul mot
        assert_eq!(nom("Tu es Un Deux Trois Quatre Cinq, x"), None); // cinq mots
        assert_eq!(nom(""), None);
        let long = format!("Tu es {} Perrin, x", "A".repeat(60));
        assert_eq!(nom(&long), None);
    }

    #[test]
    fn le_nom_du_run_va_au_bon_carnet() {
        let nom = nom_d_agent("Tu es Élodie Perrin, specs").unwrap();
        assert_eq!(slug_du_carnet(&nom), "agent-elodie-perrin");
    }

    #[test]
    fn carnets_et_notes_de_travail() {
        let notes = [
            note("agent-a-b", &["equipe"]),
            note("agent-a-b-sujet", &["equipe"]),
            note("agent-c-d", &["equipe"]),
            note("agent-c-d-carnet-x", &["equipe"]),
            note("agents-econes", &["equipe"]),
            note("agent-a-b-recrutement-c-d", &["equipe"]),
            note("agent-e-f", &[]), // sans tag : ignorée
        ];
        let agents = carnets(&notes);
        let slugs: Vec<&str> = agents.iter().map(|a| a.carnet.slug.as_str()).collect();
        assert_eq!(slugs, ["agent-a-b", "agent-c-d"]);
        let travail =
            |i: usize| -> Vec<&str> { agents[i].travail.iter().map(|n| n.slug.as_str()).collect() };
        assert_eq!(travail(0), ["agent-a-b-sujet", "agent-a-b-recrutement-c-d"]);
        assert_eq!(travail(1), ["agent-c-d-carnet-x"]);
    }
}
