//! La vue Mois de l'ordinateur : une case par jour, du lundi au dimanche, avec
//! ce qui s'y passe. Le téléphone a la sienne ([`super::month_blocks`]), lue
//! dans les mêmes événements et les mêmes tâches.

use chrono::{Datelike, Duration, NaiveDate};

use super::view::{EventRow, LONG_EVENT_SECONDS};
use super::{a_rendre, ical, month_start};
use crate::time;

/// Lignes d'une case, « + N autres » comprise : d'office, puis quand la case est
/// haute (`.mj-haut`, dans `_mois.html` et app.css, qui choisit selon la hauteur de l'écran).
const COURT: usize = 3;
const HAUT: usize = 5;

/// Un événement, ou une tâche à faire, dans une case.
pub struct Ligne {
    /// « 08:30 », « fin 17:00 » le dernier jour ; vide s'il prend toute la journée.
    pub heure: String,
    pub nom: String,
    /// L'infobulle, comme dans la Semaine : espace, nom, heures, lieu.
    pub detail: String,
    pub href: String,
    /// La teinte du cours ; pour une tâche, la couleur de son espace.
    pub color: u8,
    pub espace: Option<String>,
    /// Journée entière ou plusieurs jours : une ligne pleine.
    pub entiere: bool,
}

pub struct Case {
    pub iso: String,
    pub jour: u32,
    /// « lundi 21 décembre », pour les lecteurs d'écran.
    pub label: String,
    /// « lun. »
    pub nom_jour: &'static str,
    pub is_today: bool,
    /// Un jour du mois d'avant ou d'après, qui complète la semaine.
    pub hors_mois: bool,
    /// Au plus [`HAUT`].
    pub lignes: Vec<Ligne>,
    /// Combien d'autres, montrés par le Jour : case courte, case haute.
    pub reste: usize,
    pub reste_haut: usize,
}

/// Les semaines entières du mois de `around`. Dans un jour, l'ordre de la Semaine : ce qui
/// prend la journée, les tâches à faire, puis les heures. `events` est trié par début.
pub fn cases(
    events: &[EventRow],
    taches: &[a_rendre::Tache],
    around: NaiveDate,
    today: NaiveDate,
) -> Vec<Case> {
    let premier = month_start(around, 0);
    let suivant = month_start(around, 1);
    let lundi = time::monday_of(premier);
    let semaines = ((suivant - lundi).num_days() + 6) / 7;
    (0..semaines * 7)
        .map(|n| {
            let jour = lundi + Duration::days(n);
            let (from, to) = (
                time::day_start(jour),
                time::day_start(jour + Duration::days(1)),
            );
            let (entieres, heures): (Vec<_>, Vec<_>) = events
                .iter()
                .filter(|e| e.ends_at > from && e.starts_at < to)
                .map(|e| evenement(e, from, to))
                .partition(|l| l.entiere);
            let mut lignes: Vec<Ligne> = entieres
                .into_iter()
                .chain(
                    taches
                        .iter()
                        .filter(|t| t.jour == jour && !t.faite)
                        .map(tache),
                )
                .chain(heures)
                .collect();
            let total = lignes.len();
            // La dernière ligne d'une case pleine dit « + N autres ».
            let reste = |places: usize| {
                if total > places {
                    total - places + 1
                } else {
                    0
                }
            };
            let (reste, reste_haut) = (reste(COURT), reste(HAUT));
            lignes.truncate(total - reste_haut);
            Case {
                iso: jour.format("%Y-%m-%d").to_string(),
                jour: jour.day(),
                label: time::weekday_day_month(jour),
                nom_jour: time::weekday_short(jour.weekday()),
                is_today: jour == today,
                hors_mois: jour < premier || jour >= suivant,
                lignes,
                reste,
                reste_haut,
            }
        })
        .collect()
}

fn evenement(e: &EventRow, from: i64, to: i64) -> Ligne {
    let entiere = e.all_day || e.ends_at - e.starts_at >= LONG_EVENT_SECONDS;
    let heure = match (e.starts_at < from, e.ends_at > to) {
        _ if e.all_day => String::new(),
        (true, true) => String::new(),
        (true, false) => format!("fin {}", time::hm(e.ends_at)),
        (false, _) => time::hm(e.starts_at),
    };
    // Comme dans la Semaine : la matière d'un cours importé, le titre entier du reste.
    let nom = if entiere || e.event_id.is_some() {
        e.title.as_str()
    } else {
        ical::subject(&e.title)
    };
    let heures = if entiere {
        heure.clone()
    } else {
        time::span(e.starts_at, e.ends_at)
    };
    let detail: Vec<&str> = [e.tag.as_str(), nom, &heures, &e.location]
        .into_iter()
        .filter(|t| !t.is_empty())
        .collect();
    Ligne {
        detail: detail.join(" · "),
        nom: nom.to_string(),
        heure,
        href: e.href.clone(),
        color: ical::subject_color(&e.title),
        espace: None,
        entiere,
    }
}

fn tache(t: &a_rendre::Tache) -> Ligne {
    let detail: Vec<&str> = [&t.tag, &t.title, &t.heure]
        .into_iter()
        .map(String::as_str)
        .filter(|t| !t.is_empty())
        .collect();
    Ligne {
        detail: format!("À faire\u{a0}: {}", detail.join(" · ")),
        nom: t.title.clone(),
        heure: t.heure.clone(),
        href: format!("/tasks/{}", t.id),
        color: 0,
        espace: Some(t.couleur.clone()),
        entiere: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    /// Un événement de `(jour, heure)` à `(jour, heure)`, heure de Paris.
    fn event(title: &str, de: (NaiveDate, u32), a: (NaiveDate, u32)) -> EventRow {
        let ts = |(jour, heure): (NaiveDate, u32)| {
            time::local_to_ts(jour.and_hms_opt(heure, 0, 0).unwrap(), time::PARIS)
        };
        EventRow {
            title: title.into(),
            location: String::new(),
            starts_at: ts(de),
            ends_at: ts(a),
            all_day: false,
            tag: String::new(),
            tag_color: String::new(),
            event_id: None,
            auteur: String::new(),
            href: String::new(),
        }
    }

    fn du<'a>(cases: &'a [Case], iso: &str) -> &'a Case {
        cases.iter().find(|c| c.iso == iso).unwrap()
    }

    fn lignes(case: &Case) -> Vec<(&str, &str)> {
        case.lignes
            .iter()
            .map(|l| (l.heure.as_str(), l.nom.as_str()))
            .collect()
    }

    #[test]
    fn des_semaines_entieres_quatre_cinq_ou_six() {
        // Février 2027 commence un lundi ; août 2026, un samedi.
        for (mois, semaines, debut, fin) in [
            (day(2027, 2, 14), 4, "2027-02-01", "2027-02-28"),
            (day(2026, 12, 27), 5, "2026-11-30", "2027-01-03"),
            (day(2026, 8, 31), 6, "2026-07-27", "2026-09-06"),
        ] {
            let c = cases(&[], &[], mois, day(2026, 12, 27));
            assert_eq!(c.len(), semaines * 7);
            assert_eq!((c[0].iso.as_str(), c[0].nom_jour), (debut, "lun."));
            assert_eq!(c.last().unwrap().iso, fin);
            let du_mois = c.iter().filter(|c| !c.hors_mois).count() as u32;
            assert_eq!(du_mois, (month_start(mois, 1).pred_opt().unwrap()).day());
            assert_eq!(c.iter().any(|c| c.is_today), semaines == 5);
        }
    }

    #[test]
    fn la_journee_puis_les_taches_puis_les_heures() {
        let (lundi, mardi, jeudi) = (day(2026, 12, 7), day(2026, 12, 8), day(2026, 12, 10));
        let mut ferie = event("Férié - fermé", (mardi, 0), (day(2026, 12, 9), 0));
        ferie.all_day = true;
        let events = [
            event("Séminaire", (lundi, 9), (jeudi, 17)),
            event("Garde", (lundi, 22), (mardi, 2)),
            ferie,
            event("MATHS - DUPONT", (mardi, 8), (mardi, 10)),
        ];
        let mut rendre = a_rendre::tests::tache(1, mardi);
        rendre.heure = "14:00".into();
        let faite = a_rendre::Tache {
            faite: true,
            ..a_rendre::tests::tache(2, mardi)
        };
        let c = cases(&events, &[rendre, faite], lundi, lundi);
        assert_eq!(
            lignes(du(&c, "2026-12-07")),
            [("09:00", "Séminaire"), ("22:00", "Garde")]
        );
        let m = du(&c, "2026-12-08");
        assert_eq!(
            lignes(m)[..],
            [
                ("", "Séminaire"),
                ("", "Férié - fermé"),
                ("14:00", "Tâche 1"),
                ("fin 02:00", "Garde"),
                ("08:00", "MATHS"),
            ]
        );
        assert_eq!(m.lignes[2].detail, "À faire\u{a0}: Tâche 1 · 14:00");
        assert_eq!(m.lignes[4].detail, "MATHS · 08:00 – 10:00");
        assert_eq!(lignes(du(&c, "2026-12-09")), [("", "Séminaire")]);
        assert_eq!(lignes(du(&c, "2026-12-10")), [("fin 17:00", "Séminaire")]);
        assert!(du(&c, "2026-12-11").lignes.is_empty());
    }

    #[test]
    fn un_jour_charge_compte_ce_qu_il_ne_montre_pas() {
        let jour = day(2026, 12, 7);
        for (n, reste, haut, montrees) in [(3, 0, 0, 3), (4, 2, 0, 4), (5, 3, 0, 5), (12, 10, 8, 4)]
        {
            let events: Vec<_> = (0..n)
                .map(|h| event("Cours", (jour, h), (jour, h + 1)))
                .collect();
            let c = cases(&events, &[], jour, jour);
            let c = du(&c, "2026-12-07");
            assert_eq!(
                (c.reste, c.reste_haut, c.lignes.len()),
                (reste, haut, montrees)
            );
        }
    }

    #[test]
    fn le_changement_d_heure_garde_chaque_chose_a_son_jour() {
        // Dimanche 29 mars 2026 : 23 heures ; dimanche 25 octobre : 25 heures.
        for (mois, veille, dim, lendemain) in [(3, 28, 29, 30), (10, 24, 25, 26)] {
            let j = |d| day(2026, mois, d);
            let mut entier = event("Portes ouvertes", (j(dim), 0), (j(lendemain), 0));
            entier.all_day = true;
            let events = [entier, event("Match", (j(dim), 22), (j(dim), 23))];
            let c = cases(&events, &[], j(1), j(1));
            let iso = |d| format!("2026-{mois:02}-{d}");
            assert_eq!(
                lignes(du(&c, &iso(dim))),
                [("", "Portes ouvertes"), ("22:00", "Match")]
            );
            assert!(du(&c, &iso(veille)).lignes.is_empty());
            assert!(du(&c, &iso(lendemain)).lignes.is_empty());
        }
    }
}
