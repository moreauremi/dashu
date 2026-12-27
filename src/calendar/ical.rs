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
//! Un événement qui se répète (`RRULE`, voir `rrule.rs`) donne une ligne par
//! occurrence, avec les dates ajoutées par `RDATE`, sauf celles qu'écarte
//! `EXDATE` ou que remplace un événement à part (`RECURRENCE-ID` : cours
//! déplacé ou annulé). Pronote n'en produit pas, il exporte chaque cours comme
//! un événement distinct.

use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{DateTime, Duration, NaiveDateTime, NaiveTime};
use chrono_tz::Tz;
use icalendar::{
    Calendar, CalendarComponent, CalendarDateTime, Component, DatePerhapsTime, Event, EventLike,
    EventStatus, Property,
};

use super::rrule::{self, Regle};
use crate::time::{self, PARIS, local_to_ts};

/// Ce que les répétitions d'un flux peuvent coûter, au plus : périodes
/// parcourues (une règle peut commencer il y a des siècles), et octets de
/// texte ajoutés (environ 12 000 cours). Au-delà, les occurrences en trop
/// manquent. Un événement dont les dates exclues ne tiennent plus dans
/// `MAX_EXCLUSIONS` ne montre que sa première occurrence : mieux vaut cela
/// qu'un cours retiré qui réapparaît. Autant de dates ajoutées, au plus.
const MAX_PERIODES: usize = 200_000;
const MAX_OCTETS: usize = 2 * 1024 * 1024;
const MAX_EXCLUSIONS: usize = 20_000;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ParsedEvent {
    /// L'UID du flux ; suivi de `#` et de l'instant prévu à l'origine pour une
    /// occurrence après la première : le même à chaque synchro.
    pub uid: String,
    pub title: String,
    pub location: String,
    /// Instants Unix (secondes, UTC).
    pub starts_at: i64,
    pub ends_at: i64,
    pub all_day: bool,
}

/// Un flux lu, avec ce qui permet de le comparer à la lecture d'avant
/// ([`super::changements`]).
#[derive(Debug, Clone)]
pub struct Flux {
    pub events: Vec<ParsedEvent>,
    /// Les dates que le flux dit annulées (`STATUS:CANCELLED`) ; l'`uid` porte
    /// l'instant prévu quand une seule occurrence l'est (`RECURRENCE-ID`).
    pub annules: Vec<ParsedEvent>,
    /// Faux : des dates du flux n'ont pas pu être lues, ou des répétitions sont
    /// coupées. Une date qui manque peut alors y être encore.
    pub complet: bool,
}

/// Analyse le texte d'un fichier .ics.
pub fn parse(text: &str) -> Result<Vec<ParsedEvent>, String> {
    parse_at(text, time::now())
}

/// Comme [`parse`], les répétitions étant développées autour de `now`.
fn parse_at(text: &str, now: i64) -> Result<Vec<ParsedEvent>, String> {
    analyser(text, now).map(|flux| flux.events)
}

/// L'erreur d'un flux coupé en route.
pub const INCOMPLET: &str = "l'agenda reçu est incomplet";

/// Le flux, sa dernière ligne écrite comme la bibliothèque la lit : majuscules,
/// espaces et fins de ligne varient d'un site à l'autre, et un calendrier jamais
/// fermé se lirait comme un calendrier vide. `None` : il est coupé.
fn entier(text: &str) -> Option<String> {
    // Toutes finies par `\r\n` : la bibliothèque cherche d'abord ce signe, et un
    // seul, plus loin, lui ferait prendre toutes les lignes d'avant pour une.
    let lignes = if text.contains('\n') {
        text.replace("\r\n", "\n")
    } else {
        text.replace('\r', "\n")
    }
    .replace('\n', "\r\n");
    let mut bout = lignes.len();
    loop {
        let debut = lignes[..bout].rfind('\n').map_or(0, |n| n + 1);
        let ligne: String = lignes[debut..bout].split_whitespace().collect();
        if ligne.eq_ignore_ascii_case("END:VCALENDAR") {
            // Un second calendrier commencé après celui-ci, jamais fini.
            let coupe = lignes[bout..].contains("BEGIN:VCALENDAR");
            return (!coupe).then(|| format!("{}END:VCALENDAR\r\n", &lignes[..debut]));
        }
        bout = debut.checked_sub(1)?;
    }
}

/// Analyse un flux en entier : ses dates, et celles qu'il dit annulées.
pub fn analyser(text: &str, now: i64) -> Result<Flux, String> {
    if !text.contains("BEGIN:VCALENDAR") {
        return Err("ce lien n'est pas un calendrier iCal (BEGIN:VCALENDAR absent)".into());
    }
    // Un flux coupé en route : refusé, l'ancienne lecture reste.
    let calendar: Calendar = entier(text)
        .ok_or(INCOMPLET)?
        .parse()
        // Sans le détail : il recopie parfois une ligne de l'agenda.
        .map_err(|_| "fichier iCal illisible".to_string())?;

    // Occurrences décrites à part, déplacées ou annulées : par UID, l'instant
    // prévu à l'origine.
    let mut remplacees: HashMap<&str, HashSet<(i64, bool)>> = HashMap::new();
    for component in &calendar.components {
        if let CalendarComponent::Event(event) = component
            && let (Some(uid), Some(prevue)) = (event.get_uid(), event.get_recurrence_id())
        {
            remplacees
                .entry(uid)
                .or_default()
                .insert(to_instant(&prevue));
        }
    }

    let (mut events, mut annules) = (Vec::new(), Vec::new());
    let (mut periodes, mut octets) = (MAX_PERIODES, MAX_OCTETS);
    let (mut a_exclure, mut a_ajouter) = (MAX_EXCLUSIONS, MAX_EXCLUSIONS);
    // Règles et dates ajoutées qui ne sont pas comprises, et répétitions coupées
    // par `MAX_OCTETS`.
    let (mut incomprises, mut coupees) = (0_usize, 0_usize);
    // Événements sans début lisible, ou qui finissent avant de commencer.
    let mut illisibles = 0_usize;
    for component in &calendar.components {
        let CalendarComponent::Event(event) = component else {
            continue;
        };
        // Un cours annulé reste dans le flux avec le statut CANCELLED.
        let annule = event.get_status() == Some(EventStatus::Cancelled);
        let Some(start) = event.get_start() else {
            illisibles += usize::from(!annule);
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
            illisibles += usize::from(!annule);
            continue;
        }

        let title = unescape(event.get_summary().unwrap_or(""))
            .trim()
            .to_string();
        let uid = event.get_uid().unwrap_or("");
        let premiere = ParsedEvent {
            uid: uid.to_string(),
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
        };
        if let Some(prevue) = event.get_recurrence_id() {
            let occurrence = ParsedEvent {
                uid: format!("{uid}#{}", to_instant(&prevue).0),
                ..premiere
            };
            if annule {
                annules.push(occurrence);
            } else {
                events.push(occurrence);
            }
            continue;
        }
        if annule {
            annules.push(premiere);
            continue;
        }

        let (debut, tz, _) = local(&start);
        let exclues: Option<HashSet<(i64, bool)>> = dates(event, "EXDATE", &mut a_exclure)
            .map(|dates| dates.iter().flatten().map(to_instant).collect());
        let ecartee = |le: NaiveDateTime| {
            let instant = (local_to_ts(le, tz), false);
            let jour = (time::day_start(le.date()), true);
            [exclues.as_ref(), remplacees.get(uid)]
                .into_iter()
                .flatten()
                .any(|dates| dates.contains(&instant) || dates.contains(&jour))
        };

        let (de, a) = rrule::fenetre(now, tz);
        // Triées et sans doublon : une date ajoutée peut suivre aussi la règle.
        let mut suivantes = BTreeSet::new();
        if let Some(brut) = event.property_value("RRULE") {
            match Regle::lire(brut, debut, tz, all_day).filter(|_| exclues.is_some()) {
                Some(regle) => suivantes.extend(regle.suivantes(debut, de, a, &mut periodes)),
                None => incomprises += 1,
            }
        }
        let ajoutees = dates(event, "RDATE", &mut a_ajouter).filter(|_| exclues.is_some());
        if ajoutees.is_none() {
            incomprises += 1;
        }
        for date in ajoutees.into_iter().flatten() {
            // Une période (`PERIOD`), ou un jour sans heure pour un cours qui en
            // a une : pas compris.
            let Some(date) = date.filter(|date| local(date).2 == all_day) else {
                incomprises += 1;
                continue;
            };
            let le = DateTime::from_timestamp(to_instant(&date).0, 0)
                .unwrap_or_default()
                .with_timezone(&tz)
                .naive_local();
            if le != debut && (de..=a).contains(&le) {
                suivantes.insert(le);
            }
        }
        let duree = ends_at - starts_at;
        let jours =
            (time::paris_date(ends_at) - time::paris_date(starts_at)).max(Duration::days(1));
        let poids = 64 + uid.len() + premiere.title.len() + premiere.location.len();
        for le in suivantes {
            if octets < poids {
                coupees += 1;
                break;
            }
            if ecartee(le) {
                continue;
            }
            octets -= poids;
            let starts_at = local_to_ts(le, tz);
            events.push(ParsedEvent {
                uid: format!("{uid}#{starts_at}"),
                starts_at,
                // Une journée entière finit à minuit, même un jour de
                // 23 ou 25 heures.
                ends_at: if all_day {
                    time::day_start(le.date() + jours)
                } else {
                    starts_at + duree
                },
                ..premiere.clone()
            });
        }
        if !ecartee(debut) {
            events.push(premiere);
        }
    }
    let calcul_arrete = periodes == 0;
    if incomprises > 0 || coupees > 0 || calcul_arrete {
        tracing::warn!(
            incomprises,
            coupees,
            calcul_arrete,
            "agenda : des répétitions ne sont pas affichées"
        );
    }
    events.sort_by_key(|e| (e.starts_at, e.ends_at));
    Ok(Flux {
        events,
        annules,
        complet: incomprises + coupees + illisibles == 0 && !calcul_arrete,
    })
}

/// Une date iCal : son heure locale, son fuseau, et vrai pour une date sans
/// heure (journée entière, qui commence à minuit à Paris).
fn local(value: &DatePerhapsTime) -> (NaiveDateTime, Tz, bool) {
    match value {
        DatePerhapsTime::DateTime(CalendarDateTime::Utc(dt)) => (dt.naive_utc(), Tz::UTC, false),
        DatePerhapsTime::DateTime(CalendarDateTime::WithTimezone { date_time, tzid }) => {
            // Fuseau inconnu de la base IANA : on retombe sur Paris.
            (*date_time, tzid.parse::<Tz>().unwrap_or(PARIS), false)
        }
        DatePerhapsTime::DateTime(CalendarDateTime::Floating(date_time)) => {
            (*date_time, PARIS, false)
        }
        DatePerhapsTime::Date(date) => (date.and_time(NaiveTime::MIN), PARIS, true),
    }
}

/// Convertit une date iCal en instant Unix. Le booléen vaut vrai pour une
/// date sans heure (journée entière).
fn to_instant(value: &DatePerhapsTime) -> (i64, bool) {
    let (heure, tz, journee) = local(value);
    (local_to_ts(heure, tz), journee)
}

/// Les dates retirées d'une répétition (`EXDATE`) ou ajoutées (`RDATE`) :
/// plusieurs lignes, et plusieurs dates par ligne ; une date illisible vaut
/// `None`. Chacune diminue `restantes` ; rien s'il n'en reste plus assez pour
/// les lire toutes.
fn dates(event: &Event, cle: &str, restantes: &mut usize) -> Option<Vec<Option<DatePerhapsTime>>> {
    let mut dates = Vec::new();
    for ligne in event.multi_properties().get(cle).into_iter().flatten() {
        // Les seuls paramètres utiles à une date ; un fuseau au nom plus long
        // n'existe pas, il vaudrait Paris de toute façon.
        let parametres: Vec<_> = ligne
            .params()
            .values()
            .filter(|p| matches!(p.key(), "TZID" | "VALUE") && p.value().len() <= 64)
            .cloned()
            .collect();
        for valeur in ligne.value().split(',') {
            *restantes = restantes.checked_sub(1)?;
            let mut une = Property::new(ligne.key(), valeur.trim());
            for parametre in &parametres {
                une.append_parameter(parametre.clone());
            }
            dates.push(DatePerhapsTime::from_property(&une));
        }
    }
    Some(dates)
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

/// « Cours annulé : Maths » : Pronote et Hyperplanning laissent un cours annulé à
/// sa place, sans `STATUS`. Rend son titre d'avant, « Maths ».
pub fn sans_annulation(titre: &str) -> Option<&str> {
    const MARQUE: &str = "cours annulé";
    let (marque, reste) = titre.split_at_checked(MARQUE.len())?;
    // « Cours annulés jeudi » est un titre écrit à la main.
    (marque.to_lowercase() == MARQUE && !reste.starts_with(char::is_alphanumeric))
        .then(|| reste.trim_start_matches(|c: char| c == ':' || c.is_whitespace()))
}

/// Le titre d'un cours, annulé ou non : il garde sa matière et sa couleur.
pub fn titre_d_avant(titre: &str) -> &str {
    sans_annulation(titre)
        .filter(|t| !t.is_empty())
        .unwrap_or(titre)
}

/// Nombre de couleurs de la palette des matières (classes `.ev-c0` à `.ev-c11`).
pub const SUBJECT_COLORS: u64 = 12;

/// Couleur d'une matière, dérivée de son nom : le même cours a toujours la
/// même couleur, sans rien avoir à configurer.
pub fn subject_color(title: &str) -> u8 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in subject(titre_d_avant(title)).to_lowercase().bytes() {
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
        // Annulé, un cours garde sa couleur ; son titre affiché garde la marque.
        let annule = "Cours annulé\u{a0}: MATHS - DUPONT J.";
        assert_eq!(subject_color(annule), subject_color("MATHS - DUPONT J."));
        assert_eq!(subject(annule), "Cours annulé\u{a0}: MATHS");
        assert_eq!(titre_d_avant(annule), "MATHS - DUPONT J.");
        for tel_quel in ["Cours annulé", "Cours annulés jeudi", "MATHS", "Été"] {
            assert_eq!(titre_d_avant(tel_quel), tel_quel);
        }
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
    fn flux_coupe_refuse_et_dates_annulees_rendues() {
        let entier = cours(
            "20270104",
            "RRULE:FREQ=WEEKLY;COUNT=3",
            "BEGIN:VEVENT\nUID:c\nSUMMARY:Maths\nSTATUS:CANCELLED\n\
             RECURRENCE-ID;TZID=Europe/Paris:20270111T083000\n\
             DTSTART;TZID=Europe/Paris:20270111T083000\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:seul\nSUMMARY:Anglais\nSTATUS:CANCELLED\n\
             DTSTART:20270105T090000Z\nEND:VEVENT\n",
        );
        let now = utc(2027, 1, 1, 0, 0);
        let lu = analyser(&entier, now).unwrap();
        assert_eq!(lu.events.len(), 2);
        assert!(lu.complet);
        let annules: Vec<&str> = lu.annules.iter().map(|e| e.uid.as_str()).collect();
        let prevue = format!("c#{}", utc(2027, 1, 11, 7, 30));
        assert_eq!(annules, [prevue.as_str(), "seul"]);

        // Coupé n'importe où : refusé, jamais lu à moitié.
        for fin in (1..entier.len() - 2).filter(|&n| entier.is_char_boundary(n)) {
            assert!(analyser(&entier[..fin], now).is_err(), "coupé à {fin}");
        }

        // Fermé autrement : lu pareil, et surtout pas comme un calendrier vide.
        let corps = entier.strip_suffix("END:VCALENDAR\r\n").unwrap();
        for fin in [
            "end:vcalendar",
            "END:VCALENDAR  \r\n\r\n",
            " End : VCalendar\n",
            "END:VCALENDAR\r\n<!-- fin -->\r\n",
        ] {
            let lu = analyser(&format!("{corps}{fin}"), now).unwrap();
            assert_eq!(lu.events.len(), 2, "{fin:?}");
        }
        for autres_lignes in [
            entier.replace("\r\n", "\r"),
            entier.replace("\r\n", "\n"),
            entier.replacen("\r\n", "\n", 4),
        ] {
            assert_eq!(analyser(&autres_lignes, now).unwrap().events.len(), 2);
        }
        let second = format!("{entier}BEGIN:VCALENDAR\r\nVERSION:2.0\r\n");
        assert_eq!(analyser(&second, now).unwrap_err(), INCOMPLET);

        // Une règle non comprise, ou une date illisible : le flux n'est pas complet.
        for lignes in ["RRULE:FREQ=SECONDLY", "RRULE:FREQ=WEEKLY;BYHOUR=9"] {
            assert!(
                !analyser(&cours("20270104", lignes, ""), now)
                    .unwrap()
                    .complet
            );
        }
        let sans_debut = "BEGIN:VEVENT\nUID:x\nSUMMARY:?\nEND:VEVENT\n";
        assert!(
            !analyser(
                &cours("20270104", "RRULE:FREQ=DAILY;COUNT=2", sans_debut),
                now
            )
            .unwrap()
            .complet
        );
    }

    /// Un flux d'essai : l'événement « c » de 8 h 30 à 10 h, heure de Paris,
    /// puis `lignes` (sa règle, ses exclusions) et d'autres événements.
    fn cours(debut: &str, lignes: &str, autres: &str) -> String {
        flux(&format!(
            "BEGIN:VEVENT\nUID:c\nSUMMARY:Maths\n\
             DTSTART;TZID=Europe/Paris:{debut}T083000\n\
             DTEND;TZID=Europe/Paris:{debut}T100000\n{lignes}\nEND:VEVENT\n{autres}"
        ))
    }

    fn flux(evenements: &str) -> String {
        format!("BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//Essai//FR\n{evenements}END:VCALENDAR\n")
            .replace('\n', "\r\n")
    }

    fn utc(annee: i32, mois: u32, jour: u32, heure: u32, minute: u32) -> i64 {
        chrono::NaiveDate::from_ymd_opt(annee, mois, jour)
            .and_then(|d| d.and_hms_opt(heure, minute, 0))
            .unwrap()
            .and_utc()
            .timestamp()
    }

    /// Les débuts, à l'heure de Paris, vus le 1er juin 2027.
    fn debuts(texte: &str) -> Vec<String> {
        parse_at(texte, utc(2027, 6, 1, 0, 0))
            .unwrap()
            .iter()
            .map(|e| {
                time::paris(e.starts_at)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .collect()
    }

    fn jours(texte: &str) -> Vec<String> {
        debuts(texte)
            .iter()
            .map(|debut| debut[..10].to_string())
            .collect()
    }

    #[test]
    fn repetition_heure_gardee_aux_changements_d_heure() {
        // Paris passe à l'heure d'été le 28 mars 2027, à l'heure d'hiver le 31 octobre.
        let mars = cours("20270315", "RRULE:FREQ=WEEKLY;COUNT=3", "");
        let events = parse_at(&mars, utc(2027, 6, 1, 0, 0)).unwrap();
        let debuts: Vec<i64> = events.iter().map(|e| e.starts_at).collect();
        assert_eq!(
            debuts,
            [
                utc(2027, 3, 15, 7, 30),
                utc(2027, 3, 22, 7, 30),
                utc(2027, 3, 29, 6, 30)
            ]
        );
        assert!(events.iter().all(|e| e.ends_at - e.starts_at == 5400));

        // `UNTIL` en UTC, compris : le 1er novembre, 8 h 30 à Paris = 7 h 30 UTC.
        let octobre = |fin: &str| {
            let regle = format!("RRULE:FREQ=WEEKLY;UNTIL={fin}");
            parse_at(&cours("20271025", &regle, ""), utc(2027, 6, 1, 0, 0))
                .unwrap()
                .iter()
                .map(|e| e.starts_at)
                .collect::<Vec<i64>>()
        };
        let deux = [utc(2027, 10, 25, 6, 30), utc(2027, 11, 1, 7, 30)];
        assert_eq!(octobre("20271101T073000Z"), deux);
        assert_eq!(octobre("20271101"), deux);
        assert_eq!(octobre("20271101T072959Z"), deux[..1]);
    }

    #[test]
    fn repetition_dans_un_autre_fuseau() {
        // New York change d'heure deux semaines avant Paris, le 14 mars 2027.
        let events = parse_at(
            &flux(
                "BEGIN:VEVENT\nUID:ny\nSUMMARY:Visio\n\
                 DTSTART;TZID=America/New_York:20270310T090000\n\
                 DTEND;TZID=America/New_York:20270310T100000\n\
                 RRULE:FREQ=WEEKLY;COUNT=2\nEND:VEVENT\n",
            ),
            utc(2027, 6, 1, 0, 0),
        )
        .unwrap();
        let debuts: Vec<i64> = events.iter().map(|e| e.starts_at).collect();
        assert_eq!(debuts, [utc(2027, 3, 10, 14, 0), utc(2027, 3, 17, 13, 0)]);
    }

    #[test]
    fn repetition_de_journees_entieres() {
        let events = parse_at(
            &flux(
                "BEGIN:VEVENT\nUID:stage\nSUMMARY:Stage\nDTSTART;VALUE=DATE:20270327\n\
                 DTEND;VALUE=DATE:20270328\nRRULE:FREQ=DAILY;UNTIL=20270329\n\
                 EXDATE;VALUE=DATE:20270329\nEND:VEVENT\n",
            ),
            utc(2027, 6, 1, 0, 0),
        )
        .unwrap();
        let minuit = |d| time::day_start(chrono::NaiveDate::from_ymd_opt(2027, 3, d).unwrap());
        assert_eq!(events.len(), 2);
        assert!(events[1].all_day);
        // Le 28 mars dure 23 heures : la journée finit bien à minuit.
        assert_eq!(events[1].starts_at, minuit(28));
        assert_eq!(events[1].ends_at, minuit(29));
    }

    #[test]
    fn repetition_exemples_de_la_rfc() {
        // RFC 5545, 3.8.5.3 : `WKST` change les semaines retenues.
        let dates = |semaine: &str| {
            let regle = format!("RRULE:FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST={semaine}");
            parse_at(&cours("19970805", &regle, ""), utc(1997, 8, 1, 0, 0))
                .unwrap()
                .iter()
                .map(|e| time::paris(e.starts_at).format("%d").to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(dates("MO"), ["05", "10", "19", "24"]);
        assert_eq!(dates("SU"), ["05", "17", "19", "31"]);
    }

    #[test]
    fn repetition_exclusions_et_occurrences_a_part() {
        // Les lundis 4, 11, 18, 25 janvier et 1er février 2027 : une date
        // exclue compte quand même dans `COUNT`.
        let regle = "RRULE:FREQ=WEEKLY;BYDAY=MO;COUNT=5";
        assert_eq!(
            jours(&cours(
                "20270104",
                &format!(
                    "{regle}\nEXDATE;TZID=Europe/Paris:20270111T083000,20270201T083000\n\
                     EXDATE:20270118T073000Z"
                ),
                ""
            )),
            ["2027-01-04", "2027-01-25"]
        );

        // Le 11 est déplacé au mardi 12 à 14 h, le 18 est annulé.
        let texte = cours(
            "20270104",
            regle,
            "BEGIN:VEVENT\nUID:c\nSUMMARY:Maths (salle 3)\n\
             RECURRENCE-ID;TZID=Europe/Paris:20270111T083000\n\
             DTSTART;TZID=Europe/Paris:20270112T140000\n\
             DTEND;TZID=Europe/Paris:20270112T153000\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:c\nSUMMARY:Maths\nSTATUS:CANCELLED\n\
             RECURRENCE-ID:20270118T073000Z\n\
             DTSTART;TZID=Europe/Paris:20270118T083000\n\
             DTEND;TZID=Europe/Paris:20270118T100000\nEND:VEVENT\n",
        );
        assert_eq!(
            debuts(&texte),
            [
                "2027-01-04 08:30",
                "2027-01-12 14:00",
                "2027-01-25 08:30",
                "2027-02-01 08:30"
            ]
        );

        // Les identifiants : tous différents, et les mêmes à la synchro suivante.
        let events = parse_at(&texte, utc(2027, 6, 1, 0, 0)).unwrap();
        assert_eq!(events, parse_at(&texte, utc(2027, 6, 8, 0, 0)).unwrap());
        assert_eq!(events[0].uid, "c");
        assert_eq!(events[1].uid, format!("c#{}", utc(2027, 1, 11, 7, 30)));
        assert_eq!(events[1].title, "Maths (salle 3)");
        assert_eq!(events[2].uid, format!("c#{}", utc(2027, 1, 25, 7, 30)));
    }

    #[test]
    fn repetition_par_mois_et_par_an() {
        let mois = |debut: &str, regle: &str| jours(&cours(debut, &format!("RRULE:{regle}"), ""));
        // Le 31 : les mois courts sont sautés.
        assert_eq!(
            mois("20270131", "FREQ=MONTHLY;COUNT=4"),
            ["2027-01-31", "2027-03-31", "2027-05-31", "2027-07-31"]
        );
        assert_eq!(
            mois("20270131", "FREQ=MONTHLY;BYMONTHDAY=-1;COUNT=3"),
            ["2027-01-31", "2027-02-28", "2027-03-31"]
        );
        // Le 2e mardi, puis le dernier vendredi.
        assert_eq!(
            mois("20270112", "FREQ=MONTHLY;BYDAY=2TU;COUNT=3"),
            ["2027-01-12", "2027-02-09", "2027-03-09"]
        );
        assert_eq!(
            mois("20270129", "FREQ=MONTHLY;BYDAY=-1FR;COUNT=3"),
            ["2027-01-29", "2027-02-26", "2027-03-26"]
        );
        // Le 29 février ne revient qu'aux années bissextiles ; la première
        // occurrence reste, même hors de la période développée.
        assert_eq!(
            mois("20240229", "FREQ=YEARLY"),
            ["2024-02-29", "2028-02-29"]
        );
        assert_eq!(
            mois("20270514", "FREQ=YEARLY;BYMONTH=5;BYMONTHDAY=14"),
            ["2027-05-14", "2028-05-14"]
        );
    }

    #[test]
    fn repetition_par_rang_dans_la_periode() {
        // Dates attendues calculées avec python-dateutil (`rrulestr`).
        for (debut, regle, attendu) in [
            (
                "20270201",
                "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=1;COUNT=5",
                "2027-02-01 2027-03-01 2027-04-01 2027-05-03 2027-06-01",
            ),
            (
                "20270129",
                "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1;COUNT=5",
                "2027-01-29 2027-02-26 2027-03-31 2027-04-30 2027-05-31",
            ),
            (
                "20270129",
                "FREQ=MONTHLY;BYDAY=FR;BYSETPOS=-1;COUNT=4",
                "2027-01-29 2027-02-26 2027-03-26 2027-04-30",
            ),
            (
                "20270112",
                "FREQ=MONTHLY;INTERVAL=2;BYDAY=TU;BYSETPOS=2;COUNT=4",
                "2027-01-12 2027-03-09 2027-05-11 2027-07-13",
            ),
            (
                "20270104",
                "FREQ=MONTHLY;BYDAY=SU,MO;BYSETPOS=2,-1;COUNT=5",
                "2027-01-04 2027-01-31 2027-02-07 2027-02-28 2027-03-07",
            ),
            (
                "20270329",
                "FREQ=MONTHLY;BYDAY=MO;BYSETPOS=5;COUNT=4",
                "2027-03-29 2027-05-31 2027-08-30 2027-11-29",
            ),
            (
                "20270130",
                "FREQ=MONTHLY;BYMONTHDAY=28,29,30;BYSETPOS=-1;COUNT=3",
                "2027-01-30 2027-02-28 2027-03-30",
            ),
            (
                "20261126",
                "FREQ=YEARLY;BYMONTH=11;BYDAY=TH;BYSETPOS=4;UNTIL=20280601",
                "2026-11-26 2027-11-25",
            ),
            (
                "20270104",
                "FREQ=WEEKLY;BYDAY=MO,WE,FR;BYSETPOS=1,-1;COUNT=4",
                "2027-01-04 2027-01-08 2027-01-11 2027-01-15",
            ),
        ] {
            let texte = cours(debut, &format!("RRULE:{regle}"), "");
            assert_eq!(jours(&texte).join(" "), attendu, "{regle}");
        }
        // Un rang qui n'existe jamais, sans fin : la première date seule.
        let jamais = cours("20270104", "RRULE:FREQ=MONTHLY;BYDAY=MO;BYSETPOS=6", "");
        assert_eq!(jours(&jamais), ["2027-01-04"]);
    }

    #[test]
    fn dates_ajoutees() {
        // Sans règle : dans un autre fuseau, en double, ou hors de la période
        // développée. Une période et un jour sans heure ne sont pas compris.
        let texte = cours(
            "20270104",
            "RDATE;TZID=Europe/Paris:20270120T140000,20270104T083000,20270120T140000\n\
             RDATE:20270701T063000Z,20350101T080000Z\n\
             RDATE;VALUE=DATE:20270202\n\
             RDATE;VALUE=PERIOD:20270203T080000Z/PT1H",
            "",
        );
        assert_eq!(
            debuts(&texte),
            ["2027-01-04 08:30", "2027-01-20 14:00", "2027-07-01 08:30"]
        );
        let events = parse_at(&texte, utc(2027, 6, 1, 0, 0)).unwrap();
        assert!(events.iter().all(|e| e.ends_at - e.starts_at == 5400));
        assert_eq!(events[1].uid, format!("c#{}", utc(2027, 1, 20, 13, 0)));

        // Avec une règle : les lundis 4, 11 et 18, le 11 en double, le 13
        // ajouté puis retiré, le 14 ajouté puis déplacé au 15.
        let texte = cours(
            "20270104",
            "RRULE:FREQ=WEEKLY;COUNT=3\n\
             RDATE;TZID=Europe/Paris:20270111T083000,20270113T083000,20270114T083000\n\
             EXDATE;TZID=Europe/Paris:20270113T083000",
            "BEGIN:VEVENT\nUID:c\nSUMMARY:Maths\n\
             RECURRENCE-ID;TZID=Europe/Paris:20270114T083000\n\
             DTSTART;TZID=Europe/Paris:20270115T083000\n\
             DTEND;TZID=Europe/Paris:20270115T100000\nEND:VEVENT\n",
        );
        assert_eq!(
            jours(&texte),
            ["2027-01-04", "2027-01-11", "2027-01-15", "2027-01-18"]
        );

        // Journées entières : chacune finit à minuit.
        let events = parse_at(
            &flux(
                "BEGIN:VEVENT\nUID:stage\nSUMMARY:Stage\nDTSTART;VALUE=DATE:20270301\n\
                 RDATE;VALUE=DATE:20270328\nEND:VEVENT\n",
            ),
            utc(2027, 6, 1, 0, 0),
        )
        .unwrap();
        let minuit = |d| time::day_start(chrono::NaiveDate::from_ymd_opt(2027, 3, d).unwrap());
        assert_eq!(events.len(), 2);
        assert!(events[1].all_day);
        assert_eq!(
            (events[1].starts_at, events[1].ends_at),
            (minuit(28), minuit(29))
        );
    }

    #[test]
    fn dates_ajoutees_bornees() {
        let texte = |dates: usize, suite: &str| {
            let dates = "20270105T083000,".repeat(dates);
            let ligne = format!("RDATE;TZID=Europe/Paris:{dates}20270106T083000{suite}");
            cours("20270104", &ligne, "")
        };
        assert_eq!(
            jours(&texte(MAX_EXCLUSIONS - 1, "")),
            ["2027-01-04", "2027-01-05", "2027-01-06"]
        );
        // Une date de trop : la première seule.
        assert_eq!(jours(&texte(MAX_EXCLUSIONS, "")), ["2027-01-04"]);
        // Un titre énorme n'est pas recopié à chaque date.
        let titre = format!("\nLOCATION:{}", "x".repeat(MAX_OCTETS * 2 / 3));
        assert_eq!(jours(&texte(1, &titre)), ["2027-01-04", "2027-01-05"]);
    }

    #[test]
    fn repetition_non_comprise_premiere_occurrence_seule() {
        for regle in [
            "FREQ=HOURLY",
            "FREQ=MONTHLY;BYDAY=TU;BYSETPOS=0",
            "FREQ=MONTHLY;BYDAY=TU;BYSETPOS=367",
            "FREQ=MONTHLY;BYDAY=TU;BYSETPOS=",
            "FREQ=MONTHLY;BYDAY=FR;BYMONTHDAY=13",
            "FREQ=YEARLY;BYDAY=20MO",
            "FREQ=YEARLY;BYMONTH=9",
            "FREQ=WEEKLY;BYDAY=2MO",
            "FREQ=WEEKLY;BYDAY=é",
            "FREQ=WEEKLY;INTERVAL=0",
            "FREQ=WEEKLY;COUNT=0",
            "FREQ=WEEKLY;UNTIL=bientôt",
            "INTERVAL=2",
            "chaque lundi",
        ] {
            let texte = cours("20270104", &format!("RRULE:{regle}"), "");
            assert_eq!(jours(&texte), ["2027-01-04"], "{regle}");
        }
    }

    #[test]
    fn repetition_sans_fin_bornee() {
        // Un an avant, un an après : du 1er juin 2026 au 31 mai 2028, soit
        // 365 + 366 jours, et la première.
        let sans_fin = cours("20000103", "RRULE:FREQ=DAILY", "");
        let dates = jours(&sans_fin);
        assert_eq!(dates.len(), 732);
        assert_eq!(dates[1], "2026-06-01");
        assert_eq!(dates[731], "2028-05-31");

        // Beaucoup de règles sans fin : le calcul s'arrête, chaque événement
        // garde au moins sa première occurrence.
        let une = "BEGIN:VEVENT\nUID:x\nSUMMARY:X\nDTSTART:20000103T080000Z\n\
                   RRULE:FREQ=DAILY\nEND:VEVENT\n";
        let nombre = jours(&flux(&une.repeat(60))).len();
        assert!((60..60 * 732).contains(&nombre), "{nombre}");
        // Un titre énorme n'est pas recopié des centaines de fois.
        let titre = format!("RRULE:FREQ=DAILY\nLOCATION:{}", "x".repeat(MAX_OCTETS / 10));
        assert_eq!(jours(&cours("20270601", &titre, "")).len(), 10);
    }

    #[test]
    fn repetition_avec_beaucoup_de_dates_exclues() {
        // Les lundis 4, 11 et 18 janvier 2027 ; le 11 est retiré, au bout
        // d'une ligne très longue.
        let texte = |dates: usize| {
            cours(
                "20270104",
                &format!(
                    "RRULE:FREQ=WEEKLY;COUNT=3\n\
                     EXDATE;X-NOTE={};TZID=Europe/Paris:{}20270111T083000",
                    "x".repeat(1_000_000),
                    "20250101T083000,".repeat(dates)
                ),
                "",
            )
        };
        let depart = std::time::Instant::now();
        assert_eq!(
            jours(&texte(MAX_EXCLUSIONS - 1)),
            ["2027-01-04", "2027-01-18"]
        );
        assert!(depart.elapsed() < std::time::Duration::from_secs(5));
        // Une date de trop : la première occurrence seule, sans le cours retiré.
        assert_eq!(jours(&texte(MAX_EXCLUSIONS)), ["2027-01-04"]);
    }

    #[test]
    fn refuse_ce_qui_n_est_pas_un_calendrier() {
        assert!(parse("<html>Erreur 404</html>").is_err());
    }

    #[test]
    fn l_erreur_ne_recopie_pas_l_agenda() {
        let flux = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//essai//FR\r\nBEGIN:VEVENT\r\nEND:MOTPRIVE\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        assert_eq!(parse(flux).unwrap_err(), "fichier iCal illisible");
    }
}
