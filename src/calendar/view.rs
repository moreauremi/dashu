//! Mise en page de l'emploi du temps : transforme une liste d'événements en
//! colonnes de jours prêtes à afficher.
//!
//! Une journée est une grille dont chaque rangée vaut 5 minutes. Chaque
//! événement reçoit une rangée de début et de fin (classes `gs…`/`ge…`, voir
//! build.rs) et, s'il en chevauche d'autres, une colonne parmi 2, 3 ou 4.

use chrono::{Datelike, Duration, NaiveDate, Timelike};

use super::ical;
use crate::time;

/// Minutes par rangée de la grille.
const SLOT_MINUTES: u32 = 5;
const SLOTS_PER_HOUR: u32 = 60 / SLOT_MINUTES;
/// Plage affichée par défaut ; elle s'étend si un événement en sort.
/// Heures de la grille quand le compte ne les a pas réglées (Réglages ›
/// Agenda et tâches) ; un événement en dehors l'élargit toujours.
pub const DEFAULT_FIRST_HOUR: u32 = 8;
pub const DEFAULT_LAST_HOUR: u32 = 18;
/// Hauteur minimale d'un événement : 3 rangées (15 minutes), pour rester lisible.
const MIN_SLOTS: u32 = 3;
/// Au-delà de 4 événements simultanés, les suivants partagent la dernière colonne.
const MAX_COLUMNS: u8 = 4;
/// Un événement horaire de 24 h ou plus (« Ecole » du lundi 9 h au vendredi
/// 17 h dans un planning d'entreprise) s'affiche dans le bandeau « journée
/// entière » de chaque jour qu'il couvre, comme le fait Google Agenda : dans
/// la grille, il remplirait des colonnes entières et la ferait commencer à 0 h.
const LONG_EVENT_SECONDS: i64 = 24 * 3600;
/// Dans la vue Jour, un événement de 7 h ou plus (une formation de 9 h à
/// 17 h 30) va déjà dans le bandeau : il remplirait la page.
const LONG_DAY_MINUTES: i64 = 7 * 60;
/// Heures montrées au moins par la vue Jour.
const MIN_DAY_HOURS: u32 = 6;

/// Événement tel que lu en base.
pub struct EventRow {
    pub title: String,
    pub location: String,
    pub starts_at: i64,
    pub ends_at: i64,
    pub all_day: bool,
    /// Dans la vue d'ensemble de Perso : nom de l'espace d'où vient
    /// l'événement (« École »). Vide pour un événement de l'espace affiché.
    pub tag: String,
    /// Couleur de cet espace (`blue`, `green`…), vide avec `tag`.
    pub tag_color: String,
    /// Événement créé dans dashu (modifiable), `None` pour un cours iCal.
    pub event_id: Option<i64>,
}

/// Élément du bandeau « journée entière ».
#[derive(Debug, PartialEq)]
pub struct AllDayItem {
    pub label: String,
    /// Couleurs, comme [`EventBox`] : la teinte du titre, et celle de l'espace d'origine (vide sans lui).
    pub color: u8,
    pub tag_color: String,
    /// Formulaire de l'événement s'il vient de dashu, vide sinon.
    pub href: String,
    /// Vue Jour : heures d'un événement long (voir [`long_hours`]), vide sinon.
    pub hours: String,
}

/// Adresse du formulaire d'un événement de dashu, vide pour un cours iCal.
fn href_of(row: &EventRow) -> String {
    row.event_id
        .map(|id| format!("/calendar/events/{id}"))
        .unwrap_or_default()
}

pub struct Grid {
    pub days: Vec<DayColumn>,
    pub hours: Vec<HourMark>,
    /// Nombre d'heures affichées (classe `tgh…`).
    pub hours_count: u32,
    pub first_hour: u32,
    pub is_empty: bool,
    /// Semaine de 5 jours réglée sur le compte : événements du week-end
    /// laissés hors de la grille, et la page du samedi pour les voir.
    pub weekend_hidden: usize,
    pub weekend_href: String,
}

impl Grid {
    /// Réécrit l'adresse de chaque événement de dashu (`/calendar/events/{id}`)
    /// avec `to(id)` : la fiche d'un client de 1Life ouvre ainsi une journée
    /// dans le formulaire du module, et la même grille sert aux deux.
    pub fn relink(&mut self, to: impl Fn(i64) -> String) {
        let swap = |href: &mut String| {
            if let Some(id) = href
                .strip_prefix("/calendar/events/")
                .and_then(|n| n.parse::<i64>().ok())
            {
                *href = to(id);
            }
        };
        for day in &mut self.days {
            for item in &mut day.all_day {
                swap(&mut item.href);
            }
            for event in &mut day.events {
                swap(&mut event.href);
            }
        }
    }
}

pub struct HourMark {
    pub label: String,
    pub slot: u32,
}

pub struct DayColumn {
    pub iso: String,
    /// « lun. »
    pub weekday: &'static str,
    pub day: u32,
    /// « mardi 10 novembre », pour les lecteurs d'écran.
    pub label: String,
    pub is_today: bool,
    /// Événements sur la journée entière (vacances, férié…).
    pub all_day: Vec<AllDayItem>,
    pub events: Vec<EventBox>,
    /// Rangée de la ligne « maintenant », pour la colonne d'aujourd'hui.
    pub now_slot: Option<u32>,
}

pub struct EventBox {
    pub subject: String,
    pub details: String,
    pub location: String,
    /// « 08:00 – 09:55 »
    pub time: String,
    pub start_slot: u32,
    pub end_slot: u32,
    /// Indice dans la palette des matières (classe `ev-c…`).
    pub color: u8,
    /// Nombre de colonnes du groupe d'événements qui se chevauchent, et
    /// colonne occupée par celui-ci (classes `k…` et `p…`).
    pub columns: u8,
    pub column: u8,
    /// Classe de densité selon la hauteur disponible : `is-compact` (une
    /// ligne), `is-medium` (deux lignes) ou vide (tout est affiché).
    pub density: &'static str,
    pub past: bool,
    /// Espace d'origine dans la vue d'ensemble (voir [`EventRow::tag`]).
    pub tag: String,
    pub tag_color: String,
    /// Formulaire de l'événement s'il vient de dashu : la case est un lien.
    pub href: String,
}

/// Événement d'une journée, en minutes depuis minuit (heure de Paris).
struct Placed<'a> {
    row: &'a EventRow,
    start_min: u32,
    end_min: u32,
}

pub fn build(dates: &[NaiveDate], events: &[EventRow], now: i64) -> Grid {
    build_with(dates, events, now, (DEFAULT_FIRST_HOUR, DEFAULT_LAST_HOUR))
}

/// Comme [`build`], avec les heures de la grille réglées par le compte
/// (`(début, fin)`) : la grille les montre au moins, et s'élargit pour un
/// événement en dehors.
pub fn build_with(
    dates: &[NaiveDate],
    events: &[EventRow],
    now: i64,
    (min_first, min_last): (u32, u32),
) -> Grid {
    layout(dates, events, now, false, (Some(min_first), Some(min_last)))
}

/// La vue Jour, avec les règles de l'app iPhone (`Agenda.journee`) : les
/// événements longs dans le bandeau, et les heures du premier au dernier
/// événement. Une heure réglée par le compte passe avant celle calculée.
pub fn build_day(
    date: NaiveDate,
    events: &[EventRow],
    now: i64,
    hours: (Option<u32>, Option<u32>),
) -> Grid {
    layout(&[date], events, now, true, hours)
}

fn layout(
    dates: &[NaiveDate],
    events: &[EventRow],
    now: i64,
    day_view: bool,
    hours: (Option<u32>, Option<u32>),
) -> Grid {
    let today = time::paris_date(now);

    // 1. Répartition des événements par jour.
    let mut per_day: Vec<(NaiveDate, Vec<Placed>, Vec<AllDayItem>)> = Vec::new();
    for &date in dates {
        let day_start = time::day_start(date);
        let day_end = time::day_start(date + Duration::days(1));
        let mut timed = Vec::new();
        let mut all_day = Vec::new();

        for row in events
            .iter()
            .filter(|e| e.ends_at > day_start && e.starts_at < day_end)
        {
            let long = if day_view {
                clock_minutes(row) >= LONG_DAY_MINUTES
            } else {
                row.ends_at - row.starts_at >= LONG_EVENT_SECONDS
            };
            if row.all_day || long {
                // Dans la vue d'ensemble, on garde l'espace d'origine en tête.
                all_day.push(AllDayItem {
                    label: if row.tag.is_empty() {
                        row.title.clone()
                    } else {
                        format!("{} · {}", row.tag, row.title)
                    },
                    color: ical::subject_color(&row.title),
                    tag_color: row.tag_color.clone(),
                    href: href_of(row),
                    hours: if day_view && !row.all_day {
                        long_hours(row, day_start, day_end)
                    } else {
                        String::new()
                    },
                });
                continue;
            }
            // Un événement qui déborde sur la veille ou le lendemain est
            // coupé aux limites de la journée.
            let start_min = if row.starts_at <= day_start {
                0
            } else {
                minute_of_day(row.starts_at)
            };
            let end_min = if row.ends_at >= day_end {
                24 * 60
            } else {
                minute_of_day(row.ends_at)
            };
            if end_min > start_min {
                timed.push(Placed {
                    row,
                    start_min,
                    end_min,
                });
            }
        }
        timed.sort_by_key(|p| (p.start_min, std::cmp::Reverse(p.end_min)));
        // Ce qui prend toute la journée d'abord ; hors de la vue Jour, l'ordre ne change pas.
        all_day.sort_by_key(|item| !item.hours.is_empty());
        per_day.push((date, timed, all_day));
    }

    // 2. Plage horaire commune à tous les jours affichés.
    let all_timed = || per_day.iter().flat_map(|(_, timed, _)| timed.iter());
    let busy = all_timed()
        .map(|p| p.start_min / 60)
        .min()
        .zip(all_timed().map(|p| p.end_min.div_ceil(60)).max());
    let (first_hour, last_hour) = hours_shown(busy, hours);
    let hours_count = last_hour - first_hour;
    let total_slots = hours_count * SLOTS_PER_HOUR;
    let to_slot =
        |minute: u32| (minute.saturating_sub(first_hour * 60) + SLOT_MINUTES / 2) / SLOT_MINUTES;

    // 3. Colonnes de jours.
    let is_empty = per_day
        .iter()
        .all(|(_, timed, all_day)| timed.is_empty() && all_day.is_empty());
    let days = per_day
        .into_iter()
        .map(|(date, timed, all_day)| {
            let mut boxes: Vec<EventBox> = timed
                .iter()
                .map(|p| {
                    let start_slot = to_slot(p.start_min).min(total_slots - MIN_SLOTS);
                    let end_slot = to_slot(p.end_min).clamp(start_slot + MIN_SLOTS, total_slots);
                    // Un titre de Pronote se découpe (matière, puis détails) ;
                    // celui d'un événement de dashu s'affiche tel quel.
                    let own = p.row.event_id.is_some();
                    EventBox {
                        subject: if own {
                            p.row.title.clone()
                        } else {
                            ical::subject(&p.row.title).to_string()
                        },
                        details: if own {
                            String::new()
                        } else {
                            ical::details(&p.row.title)
                        },
                        location: p.row.location.clone(),
                        time: format!(
                            "{} – {}",
                            time::hm(p.row.starts_at),
                            time::hm(p.row.ends_at)
                        ),
                        start_slot,
                        end_slot,
                        color: ical::subject_color(&p.row.title),
                        columns: 1,
                        column: 0,
                        density: match end_slot - start_slot {
                            0..10 => "is-compact",
                            10..14 => "is-medium",
                            _ => "",
                        },
                        past: p.row.ends_at <= now,
                        tag: p.row.tag.clone(),
                        tag_color: p.row.tag_color.clone(),
                        href: href_of(p.row),
                    }
                })
                .collect();
            assign_columns(&mut boxes);

            let is_today = date == today;
            let now_minute = minute_of_day(now);
            let now_slot =
                (is_today && now_minute >= first_hour * 60 && now_minute < last_hour * 60)
                    .then(|| to_slot(now_minute).min(total_slots));

            DayColumn {
                iso: date.format("%Y-%m-%d").to_string(),
                weekday: time::weekday_short(date.weekday()),
                day: date.day(),
                label: format!(
                    "{} {}",
                    time::weekday(date.weekday()),
                    time::day_month(date)
                ),
                is_today,
                all_day,
                events: boxes,
                now_slot,
            }
        })
        .collect();

    let hours = (first_hour..last_hour)
        .map(|hour| HourMark {
            label: format!("{hour:02}:00"),
            slot: (hour - first_hour) * SLOTS_PER_HOUR,
        })
        .collect();

    Grid {
        days,
        hours,
        hours_count,
        first_hour,
        is_empty,
        weekend_hidden: 0,
        weekend_href: String::new(),
    }
}

/// Première et dernière heure de la grille. `busy` : l'heure où commence le
/// premier événement et celle où finit le dernier. Une heure réglée tient,
/// sauf pour un événement en dehors, qui élargit la grille. Sinon : une heure
/// de marge, et six heures au moins.
fn hours_shown(busy: Option<(u32, u32)>, set: (Option<u32>, Option<u32>)) -> (u32, u32) {
    let (auto_first, auto_last) = match busy {
        None => (DEFAULT_FIRST_HOUR, DEFAULT_LAST_HOUR),
        Some((start, end)) => {
            let (first, last) = (start.saturating_sub(1), (end + 1).min(24));
            let missing = MIN_DAY_HOURS.saturating_sub(last - first);
            let first = first.saturating_sub(missing / 2).min(24 - MIN_DAY_HOURS);
            (first, last.max(first + MIN_DAY_HOURS))
        }
    };
    let (start, end) = busy.unwrap_or((24, 0));
    match set {
        (Some(first), Some(last)) => (first.min(start), last.max(end)),
        (Some(first), None) => {
            let first = first.min(start);
            (first, auto_last.max(first + MIN_DAY_HOURS).min(24))
        }
        (None, Some(last)) => {
            let last = last.max(end);
            (auto_first.min(last.saturating_sub(MIN_DAY_HOURS)), last)
        }
        (None, None) => (auto_first, auto_last),
    }
}

/// Durée d'un événement lue sur l'horloge : un changement d'heure ne compte
/// pas, comme dans la grille.
fn clock_minutes(row: &EventRow) -> i64 {
    (time::paris(row.ends_at).naive_local() - time::paris(row.starts_at).naive_local())
        .num_minutes()
}

/// Heures d'un événement long, vues d'un jour : « 09:00 – 17:30 », « dès
/// 09:00 » s'il continue le lendemain, « jusqu'à 17:00 » le dernier jour,
/// rien s'il prend toute la journée.
fn long_hours(row: &EventRow, day_start: i64, day_end: i64) -> String {
    match (row.starts_at < day_start, row.ends_at > day_end) {
        (false, false) => format!("{} – {}", time::hm(row.starts_at), time::hm(row.ends_at)),
        (false, true) => format!("dès {}", time::hm(row.starts_at)),
        (true, false) => format!("jusqu'à {}", time::hm(row.ends_at)),
        (true, true) => String::new(),
    }
}

fn minute_of_day(ts: i64) -> u32 {
    let local = time::paris(ts);
    local.hour() * 60 + local.minute()
}

/// Place côte à côte les événements qui se chevauchent.
///
/// Les événements (déjà triés par heure de début) sont regroupés en paquets
/// qui se chevauchent de proche en proche. Dans un paquet, chacun prend la
/// première colonne libre ; le paquet entier est ensuite divisé en autant de
/// colonnes qu'il en a fallu.
fn assign_columns(boxes: &mut [EventBox]) {
    let mut group_start = 0;
    let mut group_end_slot = 0;
    // Rangée de fin du dernier événement placé dans chaque colonne du paquet.
    let mut column_ends: Vec<u32> = Vec::new();

    for index in 0..boxes.len() {
        if index > group_start && boxes[index].start_slot >= group_end_slot {
            close_group(&mut boxes[group_start..index], column_ends.len());
            group_start = index;
            column_ends.clear();
        }
        let start = boxes[index].start_slot;
        let column = match column_ends.iter().position(|&end| end <= start) {
            Some(free) => free,
            None => {
                column_ends.push(0);
                column_ends.len() - 1
            }
        };
        column_ends[column] = boxes[index].end_slot;
        boxes[index].column = column as u8;
        group_end_slot = if index == group_start {
            boxes[index].end_slot
        } else {
            group_end_slot.max(boxes[index].end_slot)
        };
    }
    close_group(&mut boxes[group_start..], column_ends.len());
}

fn close_group(group: &mut [EventBox], columns: usize) {
    let columns = (columns.max(1) as u8).min(MAX_COLUMNS);
    for event in group {
        event.columns = columns;
        event.column = event.column.min(columns - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn utc(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
        Utc.with_ymd_and_hms(y, m, d, h, min, 0)
            .unwrap()
            .timestamp()
    }

    fn event(title: &str, starts_at: i64, ends_at: i64) -> EventRow {
        EventRow {
            title: title.into(),
            location: String::new(),
            starts_at,
            ends_at,
            all_day: false,
            tag: String::new(),
            tag_color: String::new(),
            event_id: None,
        }
    }

    #[test]
    fn un_cours_de_8h_a_10h_en_hiver() {
        // 10 novembre 2026 : Paris est en UTC+1, 08:00 locale = 07:00 UTC.
        let date = NaiveDate::from_ymd_opt(2026, 11, 10).unwrap();
        let events = [event(
            "MATHS - DUPONT",
            utc(2026, 11, 10, 7, 0),
            utc(2026, 11, 10, 9, 0),
        )];
        let grid = build(&[date], &events, utc(2026, 11, 10, 11, 0));

        assert_eq!((grid.first_hour, grid.hours_count), (8, 10));
        let ev = &grid.days[0].events[0];
        assert_eq!(ev.time, "08:00 – 10:00");
        assert_eq!((ev.start_slot, ev.end_slot), (0, 24));
        assert_eq!(ev.subject, "MATHS");
        assert!(ev.past);
        // 11:00 UTC = midi à Paris = 4 heures après 8h = rangée 48.
        assert_eq!(grid.days[0].now_slot, Some(48));
    }

    #[test]
    fn meme_heure_locale_ete_comme_hiver() {
        // 08:00 à Paris : 06:00 UTC en été, 07:00 UTC en hiver.
        let summer = NaiveDate::from_ymd_opt(2026, 6, 15).unwrap();
        let winter = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        let events = [
            event("SI", utc(2026, 6, 15, 6, 0), utc(2026, 6, 15, 8, 0)),
            event("SI", utc(2026, 12, 15, 7, 0), utc(2026, 12, 15, 9, 0)),
        ];
        let grid = build(&[summer, winter], &events, 0);
        for day in &grid.days {
            assert_eq!(day.events[0].time, "08:00 – 10:00");
            assert_eq!(day.events[0].start_slot, 0);
        }
    }

    #[test]
    fn la_plage_s_etend_pour_un_cours_matinal_ou_tardif() {
        let date = NaiveDate::from_ymd_opt(2026, 11, 10).unwrap();
        let events = [
            event("SPORT", utc(2026, 11, 10, 6, 30), utc(2026, 11, 10, 7, 0)), // 07:30 locale
            event("SOIR", utc(2026, 11, 10, 18, 0), utc(2026, 11, 10, 19, 30)), // 19:00 – 20:30
        ];
        let grid = build(&[date], &events, 0);
        assert_eq!(grid.first_hour, 7);
        assert_eq!(grid.hours_count, 14); // 7h -> 21h
    }

    #[test]
    fn evenements_simultanes_cote_a_cote() {
        let date = NaiveDate::from_ymd_opt(2026, 11, 10).unwrap();
        let events = [
            event("A", utc(2026, 11, 10, 8, 0), utc(2026, 11, 10, 10, 0)),
            event("B", utc(2026, 11, 10, 9, 0), utc(2026, 11, 10, 11, 0)),
            event("C", utc(2026, 11, 10, 13, 0), utc(2026, 11, 10, 14, 0)),
        ];
        let grid = build(&[date], &events, 0);
        let evs = &grid.days[0].events;
        assert_eq!((evs[0].columns, evs[0].column), (2, 0));
        assert_eq!((evs[1].columns, evs[1].column), (2, 1));
        // C ne chevauche personne : pleine largeur.
        assert_eq!((evs[2].columns, evs[2].column), (1, 0));
    }

    #[test]
    fn journee_entiere_a_part() {
        let date = NaiveDate::from_ymd_opt(2026, 11, 11).unwrap();
        let start = time::day_start(date);
        let events = [EventRow {
            title: "Férié".into(),
            location: String::new(),
            starts_at: start,
            ends_at: start + 86_400,
            all_day: true,
            tag: String::new(),
            tag_color: String::new(),
            event_id: None,
        }];
        let grid = build(&[date], &events, 0);
        assert_eq!(
            grid.days[0].all_day,
            vec![AllDayItem {
                label: "Férié".into(),
                color: ical::subject_color("Férié"),
                tag_color: String::new(),
                href: String::new(),
                hours: String::new(),
            }]
        );
        assert!(grid.days[0].events.is_empty());
        assert!(!grid.is_empty);
    }

    #[test]
    fn evenement_de_plusieurs_jours_dans_le_bandeau() {
        // « Ecole » du lundi 16 novembre 9 h au vendredi 20 novembre 17 h 30
        // (heure de Paris), venu du planning d'Entreprise, plus un vrai cours.
        let days: Vec<NaiveDate> = (16..=20)
            .map(|d| NaiveDate::from_ymd_opt(2026, 11, d).unwrap())
            .collect();
        let mut period = event("Ecole", utc(2026, 11, 16, 8, 0), utc(2026, 11, 20, 16, 30));
        period.tag = "Entreprise".into();
        period.tag_color = "green".into();
        let course = event(
            "ANGLAIS - HERMELIN",
            utc(2026, 11, 17, 7, 30),
            utc(2026, 11, 17, 11, 0),
        );
        let grid = build(&days, &[period, course], 0);

        // Le bandeau de chaque jour, étiqueté avec l'espace d'origine.
        for day in &grid.days {
            assert_eq!(day.all_day[0].label, "Entreprise · Ecole");
        }
        // Dans la grille, seul le cours reste, en pleine largeur.
        assert!(grid.days[0].events.is_empty());
        assert_eq!(grid.days[1].events.len(), 1);
        assert_eq!(grid.days[1].events[0].columns, 1);
        // La grille commence toujours à 8 h, pas à minuit.
        assert_eq!(grid.first_hour, 8);
    }

    #[test]
    fn les_adresses_des_evenements_se_reecrivent() {
        let date = NaiveDate::from_ymd_opt(2026, 11, 18).unwrap();
        let start = time::day_start(date);
        let mut own = event(
            "Paramétrage",
            utc(2026, 11, 18, 8, 0),
            utc(2026, 11, 18, 16, 0),
        );
        own.event_id = Some(7);
        let mut long = event("Formation", start, start + 86_400);
        long.all_day = true;
        long.event_id = Some(8);
        let course = event("MATHS", utc(2026, 11, 18, 7, 0), utc(2026, 11, 18, 8, 0));
        let mut grid = build(&[date], &[own, long, course], 0);
        grid.relink(|id| format!("/1life/clients/3/journees/{id}"));
        let day = &grid.days[0];
        assert_eq!(day.all_day[0].href, "/1life/clients/3/journees/8");
        let hrefs: Vec<&str> = day.events.iter().map(|e| e.href.as_str()).collect();
        assert!(hrefs.contains(&"/1life/clients/3/journees/7"));
        // Un cours iCal n'a toujours pas de lien.
        assert!(hrefs.contains(&""));
    }

    #[test]
    fn une_journee_de_travail_reste_dans_la_grille() {
        let date = NaiveDate::from_ymd_opt(2026, 11, 18).unwrap();
        let events = [event(
            "Paramétrage client",
            utc(2026, 11, 18, 8, 0),
            utc(2026, 11, 18, 16, 0),
        )];
        let grid = build(&[date], &events, 0);
        assert!(grid.days[0].all_day.is_empty());
        assert_eq!(grid.days[0].events.len(), 1);
    }

    // --- Vue Jour : mêmes cas que LogiqueTests.swift de l'app iPhone. ---

    type Hours = (Option<u32>, Option<u32>);
    const AUTO: Hours = (None, None);

    /// Un événement à l'heure de Paris, `(mois, jour, heure, minute)` de 2026.
    fn local(title: &str, from: (u32, u32, u32, u32), to: (u32, u32, u32, u32)) -> EventRow {
        let ts = |(month, day, hour, minute): (u32, u32, u32, u32)| {
            chrono_tz::Europe::Paris
                .with_ymd_and_hms(2026, month, day, hour, minute, 0)
                .unwrap()
                .timestamp()
        };
        event(title, ts(from), ts(to))
    }

    fn day_grid(month: u32, day: u32, events: &[EventRow], hours: Hours) -> Grid {
        let date = NaiveDate::from_ymd_opt(2026, month, day).unwrap();
        build_day(date, events, 0, hours)
    }

    /// Première et dernière heure de la grille.
    fn shown(grid: &Grid) -> (u32, u32) {
        (grid.first_hour, grid.first_hour + grid.hours_count)
    }

    #[test]
    fn jour_du_premier_au_dernier_evenement_avec_une_heure_de_marge() {
        assert_eq!(shown(&day_grid(11, 10, &[], AUTO)), (8, 18));
        let two = [
            local("a", (11, 10, 10, 15), (11, 10, 11, 0)),
            local("b", (11, 10, 14, 0), (11, 10, 16, 0)),
        ];
        assert_eq!(shown(&day_grid(11, 10, &two, AUTO)), (9, 17));
        let rounded = [local("a", (11, 10, 9, 0), (11, 10, 15, 1))];
        assert_eq!(shown(&day_grid(11, 10, &rounded, AUTO)), (8, 17));
    }

    #[test]
    fn jour_six_heures_au_moins() {
        let short = [local("court", (11, 10, 12, 0), (11, 10, 12, 30))];
        assert_eq!(shown(&day_grid(11, 10, &short, AUTO)), (10, 16));
        let early = [local("tôt", (11, 10, 0, 10), (11, 10, 1, 0))];
        assert_eq!(shown(&day_grid(11, 10, &early, AUTO)), (0, 6));
        let late = [local("tard", (11, 10, 23, 55), (11, 10, 23, 59))];
        assert_eq!(shown(&day_grid(11, 10, &late, AUTO)), (18, 24));
        // À cheval sur minuit : coupé aux bornes de chaque jour.
        let night = [local("nuit", (11, 10, 22, 0), (11, 11, 2, 0))];
        assert_eq!(shown(&day_grid(11, 10, &night, AUTO)), (18, 24));
        assert_eq!(shown(&day_grid(11, 11, &night, AUTO)), (0, 6));
    }

    #[test]
    fn jour_sept_heures_vont_dans_le_bandeau() {
        let mut holiday = local("férié", (11, 10, 0, 0), (11, 11, 0, 0));
        holiday.all_day = true;
        let events = [
            local("sept", (11, 10, 9, 0), (11, 10, 16, 0)),
            local("presque", (11, 10, 9, 0), (11, 10, 15, 59)),
            holiday,
        ];
        let grid = day_grid(11, 10, &events, AUTO);
        let banner: Vec<_> = grid.days[0]
            .all_day
            .iter()
            .map(|i| (i.label.as_str(), i.hours.as_str()))
            .collect();
        assert_eq!(banner, [("férié", ""), ("sept", "09:00 – 16:00")]);
        assert_eq!(grid.days[0].events.len(), 1);
        assert_eq!(grid.days[0].events[0].time, "09:00 – 15:59");

        // La formation ne compte pas dans la plage.
        let events = [
            local("formation", (11, 10, 9, 0), (11, 10, 17, 30)),
            local("rdv", (11, 10, 14, 0), (11, 10, 15, 0)),
        ];
        assert_eq!(shown(&day_grid(11, 10, &events[..1], AUTO)), (8, 18));
        assert_eq!(shown(&day_grid(11, 10, &events, AUTO)), (12, 18));
        // La semaine la garde dans sa grille.
        let date = NaiveDate::from_ymd_opt(2026, 11, 10).unwrap();
        let week = build(&[date], &events, 0);
        assert_eq!(week.days[0].events.len(), 2);
        assert_eq!(shown(&week), (8, 18));
    }

    #[test]
    fn jour_evenement_de_plusieurs_jours_avec_ses_heures() {
        let school = [local("école", (11, 9, 9, 0), (11, 11, 17, 0))];
        for (day, hours) in [(9, "dès 09:00"), (10, ""), (11, "jusqu'à 17:00")] {
            let grid = day_grid(11, day, &school, AUTO);
            assert!(grid.days[0].events.is_empty());
            assert_eq!(grid.days[0].all_day[0].hours, hours);
        }
        let evening = [local("soir", (11, 10, 14, 0), (11, 11, 0, 0))];
        let grid = day_grid(11, 10, &evening, AUTO);
        assert_eq!(grid.days[0].all_day[0].hours, "14:00 – 00:00");
    }

    #[test]
    fn jour_du_changement_d_heure() {
        // Mars : 1 h à 8 h dure 6 heures, mais en occupe 7 sur l'horloge.
        let march = [local("mars", (3, 29, 1, 0), (3, 29, 8, 0))];
        assert_eq!(day_grid(3, 29, &march, AUTO).days[0].all_day.len(), 1);
        // Octobre : 1 h 30 à 7 h 30 dure 7 heures, mais en occupe 6.
        let october = [local("octobre", (10, 25, 1, 30), (10, 25, 7, 30))];
        let grid = day_grid(10, 25, &october, AUTO);
        assert!(grid.days[0].all_day.is_empty());
        assert_eq!(shown(&grid), (0, 9));
        // Toute la journée du 29 mars : 23 heures.
        let stage = [local("stage", (3, 28, 10, 0), (3, 30, 10, 0))];
        assert_eq!(day_grid(3, 29, &stage, AUTO).days[0].all_day.len(), 1);
    }

    #[test]
    fn jour_les_heures_reglees_gagnent() {
        let course = [local("cours", (11, 10, 10, 0), (11, 10, 11, 0))];
        let hours = |start, end| shown(&day_grid(11, 10, &course, (start, end)));
        assert_eq!(hours(None, None), (8, 14));
        assert_eq!(hours(Some(7), Some(20)), (7, 20));
        // Une seule heure réglée : l'autre reste calculée.
        assert_eq!(hours(Some(9), None), (9, 15));
        assert_eq!(hours(None, Some(20)), (8, 20));
        // Réglée après le cours : il élargit la grille.
        assert_eq!(hours(Some(22), None), (10, 16));
        // Sans événement non plus, jamais de grille vide.
        assert_eq!(shown(&day_grid(11, 10, &[], (Some(22), None))), (22, 24));
        assert_eq!(shown(&day_grid(11, 10, &[], (None, Some(3)))), (0, 3));
    }
}
