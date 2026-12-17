//! L'onglet « Équipe » : le rangement des notes et des runs par agent.
//!
//! Fonctions pures, sans appel au service : la page (`pages.rs`) lit les
//! notes taguées `equipe` et les runs, ce module décide qui est un agent et
//! à qui va chaque run. Un nom lu dans un titre ne donne aucun droit : il
//! sert à ranger, rien d'autre.

use super::modele::{NoteResume, RunResume, slugify};
use crate::time;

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

impl Carnet<'_> {
    /// Sa note de travail la plus récemment modifiée : le meilleur indice
    /// lisible de ce qu'il fait (rien ne dit que c'est « en cours »).
    pub fn derniere_note(&self) -> Option<&NoteResume> {
        self.travail
            .iter()
            .copied()
            .max_by(|a, b| a.updated.cmp(&b.updated).then_with(|| b.slug.cmp(&a.slug)))
    }

    /// La date de sa dernière modification, carnet compris (ISO, comme le
    /// service la donne) ; `None` si aucune note ne porte de date.
    pub fn derniere_activite(&self) -> Option<&str> {
        std::iter::once(self.carnet)
            .chain(self.travail.iter().copied())
            .map(|n| n.updated.as_str())
            .filter(|u| !u.is_empty())
            .max()
    }
}

/// La dernière activité d'un agent : la clé qui sert au tri (date ISO, avec
/// l'heure de Paris quand elle vient d'un run) et, pour un run, son début.
#[derive(Debug, PartialEq)]
pub struct Activite {
    pub cle: String,
    pub run: Option<i64>,
}

/// Le plus récent entre la dernière note (date ISO) et le début du dernier
/// run (secondes Unix). À date égale, le run l'emporte : il porte l'heure.
pub fn plus_recente(note: Option<&str>, run: Option<i64>) -> Option<Activite> {
    let du_run = run.map(|ts| Activite {
        cle: format!("{}T{}", time::paris_date(ts), time::hm(ts)),
        run: Some(ts),
    });
    let de_la_note = note.map(|n| Activite {
        cle: n.to_string(),
        run: None,
    });
    match (du_run, de_la_note) {
        (Some(r), Some(n)) => Some(if r.cle >= n.cle { r } else { n }),
        (r, n) => r.or(n),
    }
}

/// Les runs de chaque agent (dans l'ordre reçu : du plus récent au plus
/// ancien), puis les autres : un nom lu qui ne mène à aucun carnet, ou pas de
/// nom du tout (l'orchestrateur, un agent sans carnet).
pub fn ranger_runs<'a>(
    agents: &[Carnet<'_>],
    runs: &'a [RunResume],
) -> (Vec<Vec<&'a RunResume>>, Vec<&'a RunResume>) {
    let mut par_agent = vec![Vec::new(); agents.len()];
    let mut autres = Vec::new();
    for run in runs {
        let rang = nom_d_agent(&run.titre).and_then(|nom| {
            let slug = slug_du_carnet(&nom);
            agents.iter().position(|a| a.carnet.slug == slug)
        });
        match rang {
            Some(i) => par_agent[i].push(run),
            None => autres.push(run),
        }
    }
    (par_agent, autres)
}

/// Début des slugs des bilans et réunions du manager.
const BILANS: [&str; 2] = ["agent-marc-dubois-bilan-", "agent-marc-dubois-reunion-"];
/// Bilans montrés.
const BILANS_MONTRES: usize = 3;

/// Les bilans du manager les plus récents (date ISO décroissante ; à date
/// égale, slug décroissant : le service ne date qu'au jour).
pub fn bilans(notes: &[NoteResume]) -> Vec<&NoteResume> {
    let mut bilans: Vec<&NoteResume> = notes
        .iter()
        .filter(|n| BILANS.iter().any(|p| n.slug.starts_with(p)))
        .collect();
    bilans.sort_by(|a, b| (&b.updated, &b.slug).cmp(&(&a.updated, &a.slug)));
    bilans.truncate(BILANS_MONTRES);
    bilans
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
    for &note in &groupe {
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

    fn datee(slug: &str, updated: &str) -> NoteResume {
        NoteResume {
            updated: updated.to_string(),
            ..note(slug, &["equipe"])
        }
    }

    #[test]
    fn les_trois_bilans_les_plus_recents() {
        let notes = [
            datee("agent-marc-dubois-bilan-1", "2026-12-10"),
            datee("agent-marc-dubois-bilan-matin", "2026-12-17"),
            datee("agent-marc-dubois-reunion-lundi", "2026-12-14"),
            datee("agent-marc-dubois-bilan-nuit", "2026-12-16"),
            datee("agent-marc-dubois-carnet-dashu", "2026-12-18"), // pas un bilan
            datee("agent-elodie-perrin-bilan-x", "2026-12-18"),    // pas le manager
        ];
        let slugs: Vec<&str> = bilans(&notes).iter().map(|n| n.slug.as_str()).collect();
        assert_eq!(
            slugs,
            [
                "agent-marc-dubois-bilan-matin",
                "agent-marc-dubois-bilan-nuit",
                "agent-marc-dubois-reunion-lundi"
            ]
        );
    }

    #[test]
    fn derniere_note_et_activite() {
        let notes = [
            datee("agent-a-b", "2026-12-10"),
            datee("agent-a-b-vieille", "2026-12-11"),
            datee("agent-a-b-recente", "2026-12-15"),
            datee("agent-c-d", "2026-12-17"), // carnet seul
            datee("agent-e-f", ""),           // aucune date
        ];
        let agents = carnets(&notes);
        assert_eq!(agents.len(), 3);
        let (ab, cd, ef) = (&agents[0], &agents[1], &agents[2]);
        assert_eq!(ab.derniere_activite(), Some("2026-12-15"));
        assert_eq!(
            ab.derniere_note().map(|n| n.slug.as_str()),
            Some("agent-a-b-recente")
        );
        assert!(cd.derniere_note().is_none());
        assert_eq!(cd.derniere_activite(), Some("2026-12-17"));
        assert_eq!(ef.derniere_activite(), None);
    }

    #[test]
    fn le_run_l_emporte_a_date_egale_et_seulement_alors() {
        // 2026-12-17 09:40 à Paris (UTC+1) = 08:40 UTC.
        let ts = chrono::NaiveDate::from_ymd_opt(2026, 12, 17)
            .unwrap()
            .and_hms_opt(8, 40, 0)
            .unwrap()
            .and_utc()
            .timestamp();
        let run = plus_recente(Some("2026-12-17"), Some(ts)).unwrap();
        assert_eq!((run.cle.as_str(), run.run), ("2026-12-17T09:40", Some(ts)));
        let note = plus_recente(Some("2026-12-18"), Some(ts)).unwrap();
        assert_eq!((note.cle.as_str(), note.run), ("2026-12-18", None));
        assert_eq!(plus_recente(None, None), None);
        assert_eq!(plus_recente(Some("2026-12-01"), None).unwrap().run, None);
    }

    fn run(id: &str, titre: &str) -> RunResume {
        serde_json::from_value(serde_json::json!({ "id": id, "titre": titre })).unwrap()
    }

    #[test]
    fn les_runs_vont_au_bon_carnet_sinon_aux_autres() {
        let notes = [
            datee("agent-elodie-perrin", "2026-12-17"),
            datee("agent-marc-dubois", "2026-12-17"),
        ];
        let agents = carnets(&notes);
        let runs = [
            run("1", "Tu es Marc Dubois, manager"),
            run("2", "Tu es Élodie Perrin, développeuse"),
            run("3", "Tu es Inconnu Sansfiche, x"), // pas de carnet
            run("4", "Explore le dépôt"),           // pas de nom
            run("5", "Tu es Élodie Perrin, encore"),
        ];
        let (par_agent, autres) = ranger_runs(&agents, &runs);
        let ids = |v: &[&RunResume]| v.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&par_agent[0]), ["2", "5"]);
        assert_eq!(ids(&par_agent[1]), ["1"]);
        assert_eq!(ids(&autres), ["3", "4"]);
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
