//! Lecture d'un flux iCalendar (.ics), tel que l'exporte Pronote.
//!
//! On en tire une liste d'événements dont les horaires sont des instants UTC.
//! Quatre écritures de la date existent dans le format :
//!
//!   * `DTSTART:20261110T070000Z` : heure UTC (le cas de Pronote) ;
//!   * `DTSTART;TZID=Europe/Paris:20261110T080000` : heure locale d'un fuseau ;
//!   * `DTSTART:20261110T080000` : heure « flottante », prise comme heure de Paris ;
//!   * `DTSTART;VALUE=DATE:20261110` : événement sur la journée entière.
//!
//! Limite connue : les récurrences (`RRULE`) ne sont pas développées. Pronote
//! n'en produit pas, il exporte chaque cours comme un événement distinct.

use chrono::{Duration, NaiveTime};
use chrono_tz::Tz;
use icalendar::{
    Calendar, CalendarComponent, CalendarDateTime, Component, DatePerhapsTime, EventLike,
    EventStatus,
};

use crate::time::{self, PARIS, local_to_ts};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedEvent {
    pub uid: String,
    pub title: String,
    pub location: String,
    /// Instants Unix (secondes, UTC).
    pub starts_at: i64,
    pub ends_at: i64,
    pub all_day: bool,
}

/// Analyse le texte d'un fichier .ics.
pub fn parse(text: &str) -> Result<Vec<ParsedEvent>, String> {
    if !text.contains("BEGIN:VCALENDAR") {
        return Err("ce lien n'est pas un calendrier iCal (BEGIN:VCALENDAR absent)".into());
    }
    let calendar: Calendar = text
        .parse()
        .map_err(|e| format!("fichier iCal illisible : {e}"))?;

    let mut events = Vec::new();
    for component in &calendar.components {
        let CalendarComponent::Event(event) = component else {
            continue;
        };
        // Un cours annulé reste dans le flux avec le statut CANCELLED.
        if event.get_status() == Some(EventStatus::Cancelled) {
            continue;
        }
        let Some(start) = event.get_start() else {
            continue;
        };

        let (starts_at, all_day) = to_instant(&start);
        let ends_at = match event.get_end().map(|end| to_instant(&end).0) {
            // Sans fin, ou fini le jour même : ce jour-là, jusqu'à minuit.
            end if all_day && end.is_none_or(|end| end == starts_at) => {
                time::day_start(time::paris_date(starts_at) + Duration::days(1))
            }
            // Un devoir à rendre (Moodle) finit à l'instant où il commence ; à
            // 23:59:59, il ne déborde pas sur le lendemain.
            Some(end) if end == starts_at => (starts_at + time::INSTANT_SECONDS).min(
                time::day_start(time::paris_date(starts_at) + Duration::days(1)),
            ),
            Some(end) => end,
            None => starts_at + 3600,
        };
        if ends_at <= starts_at {
            continue;
        }

        let title = unescape(event.get_summary().unwrap_or(""))
            .trim()
            .to_string();
        events.push(ParsedEvent {
            uid: event.get_uid().unwrap_or("").to_string(),
            title: if title.is_empty() {
                "(sans titre)".into()
            } else {
                title
            },
            location: unescape(event.get_location().unwrap_or(""))
                .trim()
                .to_string(),
            starts_at,
            ends_at,
            all_day,
        });
    }
    events.sort_by_key(|e| (e.starts_at, e.ends_at));
    Ok(events)
}

/// Convertit une date iCal en instant Unix. Le booléen vaut vrai pour une
/// date sans heure (journée entière).
fn to_instant(value: &DatePerhapsTime) -> (i64, bool) {
    match value {
        DatePerhapsTime::DateTime(CalendarDateTime::Utc(dt)) => (dt.timestamp(), false),
        DatePerhapsTime::DateTime(CalendarDateTime::WithTimezone { date_time, tzid }) => {
            // Fuseau inconnu de la base IANA : on retombe sur Paris.
            let tz = tzid.parse::<Tz>().unwrap_or(PARIS);
            (local_to_ts(*date_time, tz), false)
        }
        DatePerhapsTime::DateTime(CalendarDateTime::Floating(date_time)) => {
            (local_to_ts(*date_time, PARIS), false)
        }
        DatePerhapsTime::Date(date) => (local_to_ts(date.and_time(NaiveTime::MIN), PARIS), true),
    }
}

/// Retire l'échappement du format iCal (`\,` `\;` `\n` `\\`).
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push(' '),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// Matière d'un cours : le début du titre, avant le premier « - ».
/// Pronote écrit « MATHS - DUPONT J. - Salle 12 ».
pub fn subject(title: &str) -> &str {
    title.split(" - ").next().unwrap_or(title).trim()
}

/// Reste du titre après la matière, s'il y en a un.
pub fn details(title: &str) -> String {
    title
        .split(" - ")
        .skip(1)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Nombre de couleurs de la palette des matières (classes `.ev-c0` à `.ev-c11`).
pub const SUBJECT_COLORS: u64 = 12;

/// Couleur d'une matière, dérivée de son nom : le même cours a toujours la
/// même couleur, sans rien avoir à configurer.
pub fn subject_color(title: &str) -> u8 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in subject(title).to_lowercase().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    // Les bits de poids faible de FNV sont peu mélangés : sans ce repli des
    // bits hauts, beaucoup de matières tombaient sur la même couleur.
    ((hash ^ (hash >> 32)) % SUBJECT_COLORS) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matiere_et_couleur_stables() {
        assert_eq!(subject("MATHS - DUPONT J. - Salle 12"), "MATHS");
        assert_eq!(
            details("MATHS - DUPONT J. - Salle 12"),
            "DUPONT J. · Salle 12"
        );
        assert_eq!(subject("Réunion"), "Réunion");
        assert_eq!(details("Réunion"), "");
        // Même matière, autre prof, autre casse : même couleur.
        assert_eq!(
            subject_color("MATHS - DUPONT J."),
            subject_color("Maths - MARTIN A.")
        );
        assert!(u64::from(subject_color("ANGLAIS")) < SUBJECT_COLORS);
    }

    #[test]
    fn echappement_ical() {
        assert_eq!(
            unescape(r"Salle 12\, bât. B\; étage 2\nNote"),
            "Salle 12, bât. B; étage 2 Note"
        );
    }

    /// Export Hyperplanning écrit à la main (aucun vrai lien n'a servi) :
    /// `X-WR-CALNAME`, fuseau `Europe/Paris`, salles dans `LOCATION`,
    /// accents, lignes repliées (CRLF + espace).
    const HYPERPLANNING: &str = "BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Hyperplanning//FR\r\n\
CALSCALE:GREGORIAN\r\n\
METHOD:PUBLISH\r\n\
X-WR-CALNAME:Planning de Léa Martin - Licence 3\r\n\
X-WR-TIMEZONE:Europe/Paris\r\n\
BEGIN:VEVENT\r\n\
UID:cours-1@hyperplanning.example\r\n\
DTSTAMP:20261201T080000Z\r\n\
DTSTART;TZID=Europe/Paris:20261207T083000\r\n\
DTEND;TZID=Europe/Paris:20261207T120000\r\n\
SUMMARY:Développement web - TD groupe 2 - Mme Dupré\r\n\
LOCATION:Salle B204\\, Bâtiment Éclair\r\n\
DESCRIPTION:Cours très long dont la description est repliée sur plusieurs \r\n\
\x20lignes, avec des accents : été, garçon, œuvre.\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:cours-2@hyperplanning.example\r\n\
DTSTAMP:20261201T080000Z\r\n\
DTSTART;TZID=Europe/Paris:20261207T133000\r\n\
DTEND;TZID=Europe/Paris:20261207T170000\r\n\
SUMMARY:Anglais professionnel - Séminaire avec un intitulé assez long pour \r\n\
\x20être replié par l'export\r\n\
LOCATION:Amphi Évry\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

    #[test]
    fn export_hyperplanning_fabrique_a_la_main() {
        use chrono::{TimeZone, Utc};
        let events = parse(HYPERPLANNING).unwrap();
        assert_eq!(events.len(), 2);
        // Décembre : Paris est à UTC+1.
        assert_eq!(
            events[0].starts_at,
            Utc.with_ymd_and_hms(2026, 12, 7, 7, 30, 0)
                .unwrap()
                .timestamp()
        );
        assert_eq!(
            events[0].ends_at,
            Utc.with_ymd_and_hms(2026, 12, 7, 11, 0, 0)
                .unwrap()
                .timestamp()
        );
        assert_eq!(
            events[0].title,
            "Développement web - TD groupe 2 - Mme Dupré"
        );
        assert_eq!(events[0].location, "Salle B204, Bâtiment Éclair");
        assert_eq!(subject(&events[0].title), "Développement web");
        assert!(!events[0].all_day);
        // Le titre replié est recollé sans espace en trop ni perte d'accent.
        assert_eq!(
            events[1].title,
            "Anglais professionnel - Séminaire avec un intitulé assez long pour être replié par l'export"
        );
        assert_eq!(events[1].location, "Amphi Évry");
    }

    #[test]
    fn echeances_et_journees_sans_duree() {
        let events = parse(
            "BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Moodle//FR\r\n\
BEGIN:VEVENT\r\n\
UID:devoir@moodle.example\r\n\
SUMMARY:Rapport de TP à rendre\r\n\
DTSTART:20270115T225900Z\r\n\
DTEND:20270115T225900Z\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:ferie@example\r\n\
SUMMARY:Lundi de Pâques\r\n\
DTSTART;VALUE=DATE:20270329\r\n\
DTEND;VALUE=DATE:20270329\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:heure-d-ete@example\r\n\
SUMMARY:Pâques\r\n\
DTSTART;VALUE=DATE:20270328\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:minuit@moodle.example\r\n\
SUMMARY:Dossier à rendre\r\n\
DTSTART:20270115T225959Z\r\n\
DTEND:20270115T225959Z\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n",
        )
        .unwrap();
        let day = |d| chrono::NaiveDate::from_ymd_opt(2027, 3, d).unwrap();
        assert_eq!(events.len(), 4);
        assert_eq!(events[0].title, "Rapport de TP à rendre");
        assert_eq!(time::span(events[0].starts_at, events[0].ends_at), "23:59");
        // À 23:59:59, l'échéance s'arrête à minuit.
        let janvier_16 = chrono::NaiveDate::from_ymd_opt(2027, 1, 16).unwrap();
        assert_eq!(events[1].ends_at, time::day_start(janvier_16));
        assert_eq!(events[1].ends_at - events[1].starts_at, 1);
        // Le jour du passage à l'heure d'été dure 23 heures.
        assert!(events[2].all_day && events[3].all_day);
        assert_eq!(events[2].ends_at, time::day_start(day(29)));
        assert_eq!(events[3].starts_at, time::day_start(day(29)));
        assert_eq!(events[3].ends_at, time::day_start(day(30)));
    }

    #[test]
    fn refuse_ce_qui_n_est_pas_un_calendrier() {
        assert!(parse("<html>Erreur 404</html>").is_err());
    }
}
