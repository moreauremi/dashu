//! Répétitions d'un flux iCalendar (`RRULE`, RFC 5545) : ce que Google Agenda,
//! Outlook et Apple écrivent pour un cours qui revient.
//!
//! Compris : chaque jour, chaque semaine (jours choisis), chaque mois (jour du
//! mois, ou « le 2e mardi »), chaque année à la même date, avec `INTERVAL`,
//! `COUNT`, `UNTIL`, `WKST` et `BYSETPOS` (« le premier jour ouvré du mois »).
//! Toute autre règle est refusée en entier : mieux vaut un cours affiché une
//! fois qu'une date inventée.
//!
//! Tout se calcule en heure locale du fuseau de l'événement : un cours de 8 h
//! reste à 8 h après un changement d'heure.

use chrono::{DateTime, Datelike, Days, Months, NaiveDate, NaiveDateTime, Weekday};
use chrono_tz::Tz;

/// Ce qui sépare deux périodes de la règle (`FREQ` et `INTERVAL`).
#[derive(Debug, Clone, Copy)]
enum Pas {
    Jours(u64),
    Semaines(u64),
    Mois(u32),
}

#[derive(Debug)]
pub struct Regle {
    pas: Pas,
    /// `BYDAY` : rang dans le mois (0 : tous, -1 : le dernier) et jour.
    jours: Vec<(i32, Weekday)>,
    /// `BYMONTHDAY` : 1 à 31, ou -1 pour le dernier jour du mois.
    quantiemes: Vec<i32>,
    /// `BYSETPOS`, triées : les rangs gardés parmi les jours d'une période, -1
    /// pour le dernier. Vide : tous.
    positions: Vec<i32>,
    /// `WKST` : premier jour de la semaine, qui compte une semaine sur deux.
    semaine: Weekday,
    /// `COUNT`, première occurrence comprise.
    nombre: Option<usize>,
    /// `UNTIL` compris, en heure locale.
    fin: Option<NaiveDateTime>,
}

impl Regle {
    /// Lit une règle ; `None` si une partie n'est pas comprise. `debut` est le
    /// `DTSTART` en heure locale de `tz`, `journee` dit s'il est sans heure.
    pub fn lire(brut: &str, debut: NaiveDateTime, tz: Tz, journee: bool) -> Option<Regle> {
        let brut = brut.trim().to_ascii_uppercase();
        let mut frequence = "";
        let mut intervalle: u32 = 1;
        let mut jours: Vec<(i32, Weekday)> = Vec::new();
        let mut quantiemes: Vec<i32> = Vec::new();
        let mut positions: Vec<i32> = Vec::new();
        let mut mois: Option<u32> = None;
        let mut semaine = Weekday::Mon;
        let mut nombre: Option<usize> = None;
        let mut fin: Option<NaiveDateTime> = None;
        for partie in brut.trim_end_matches(';').split(';') {
            let (cle, valeur) = partie.split_once('=')?;
            match cle {
                "FREQ" => frequence = valeur,
                "INTERVAL" => intervalle = valeur.parse::<u32>().ok().filter(|n| *n > 0)?,
                "COUNT" => nombre = Some(valeur.parse::<usize>().ok().filter(|n| *n > 0)?),
                "UNTIL" => fin = Some(lire_fin(valeur, tz, journee)?),
                "WKST" => semaine = lire_jour(valeur)?,
                "BYDAY" => {
                    jours = valeur
                        .split(',')
                        .map(lire_rang)
                        .collect::<Option<Vec<_>>>()?;
                }
                "BYMONTHDAY" => {
                    quantiemes = valeur
                        .split(',')
                        .map(|n| lire_borne(n, 31))
                        .collect::<Option<Vec<_>>>()?;
                }
                "BYSETPOS" => {
                    positions = valeur
                        .split(',')
                        .map(|n| lire_borne(n, 366))
                        .collect::<Option<Vec<_>>>()?;
                }
                "BYMONTH" => mois = Some(valeur.parse::<u32>().ok()?),
                _ => return None,
            }
        }
        // Une liste répétée des milliers de fois ne coûte rien de plus.
        jours.sort_unstable_by_key(|(rang, jour)| (*rang, jour.num_days_from_monday()));
        jours.dedup();
        quantiemes.sort_unstable();
        quantiemes.dedup();
        positions.sort_unstable();
        positions.dedup();

        let sans_rang = jours.iter().all(|(rang, _)| *rang == 0);
        let sans_choix = jours.is_empty() && quantiemes.is_empty();
        let pas = match frequence {
            "DAILY" if sans_rang && quantiemes.is_empty() && mois.is_none() => {
                Pas::Jours(u64::from(intervalle))
            }
            "WEEKLY" if sans_rang && quantiemes.is_empty() && mois.is_none() => {
                if jours.is_empty() {
                    jours.push((0, debut.weekday()));
                }
                Pas::Semaines(u64::from(intervalle))
            }
            "MONTHLY" if mois.is_none() => Pas::Mois(intervalle),
            // Chaque année dans le mois de départ : tous les douze mois.
            "YEARLY" if mois == Some(debut.month()) || (mois.is_none() && sans_choix) => {
                Pas::Mois(intervalle.checked_mul(12)?)
            }
            _ => return None,
        };
        if matches!(pas, Pas::Mois(_)) {
            // « Le vendredi 13 » croise les deux : pas compris.
            if !jours.is_empty() && !quantiemes.is_empty() {
                return None;
            }
            if sans_choix {
                quantiemes.push(debut.day() as i32);
            }
        }
        Some(Regle {
            pas,
            jours,
            quantiemes,
            positions,
            semaine,
            nombre,
            fin,
        })
    }

    /// Les occurrences après `debut` (qui est toujours la première) comprises
    /// entre `de` et `a`, en heure locale. `budget` borne le calcul : chaque
    /// période parcourue le diminue, à zéro on s'arrête là.
    pub fn suivantes(
        &self,
        debut: NaiveDateTime,
        de: NaiveDateTime,
        a: NaiveDateTime,
        budget: &mut usize,
    ) -> Vec<NaiveDateTime> {
        let premier = debut.date();
        let mut trouvees = Vec::new();
        let mut vues: usize = 1;
        let mut suivante = match self.pas {
            Pas::Jours(_) => Some(premier),
            Pas::Semaines(_) => {
                let ecoules = premier.weekday().days_since(self.semaine);
                premier.checked_sub_days(Days::new(u64::from(ecoules)))
            }
            Pas::Mois(_) => premier.with_day(1),
        };
        while let Some(periode) = suivante {
            if periode > a.date() || *budget == 0 {
                break;
            }
            *budget -= 1;
            for jour in self.dates(periode) {
                if jour <= premier {
                    continue;
                }
                let le = jour.and_time(debut.time());
                if le > a
                    || self.fin.is_some_and(|fin| le > fin)
                    || self.nombre.is_some_and(|nombre| vues >= nombre)
                {
                    return trouvees;
                }
                vues += 1;
                if le >= de {
                    trouvees.push(le);
                }
            }
            suivante = match self.pas {
                Pas::Jours(n) => periode.checked_add_days(Days::new(n)),
                Pas::Semaines(n) => periode.checked_add_days(Days::new(7 * n)),
                Pas::Mois(n) => periode.checked_add_months(Months::new(n)),
            };
        }
        trouvees
    }

    /// Les jours retenus dans une période, dans l'ordre.
    fn dates(&self, periode: NaiveDate) -> Vec<NaiveDate> {
        let mut jours = self.candidats(periode);
        if !self.positions.is_empty() {
            let total = jours.len() as i32;
            let mut rang = 0;
            jours.retain(|_| {
                rang += 1;
                [rang, rang - total - 1]
                    .iter()
                    .any(|p| self.positions.binary_search(p).is_ok())
            });
        }
        jours
    }

    /// Les jours d'une période, avant `BYSETPOS`. Un jour qui n'existe pas (le
    /// 31 avril, le 29 février) est sauté, comme le veut la RFC.
    fn candidats(&self, periode: NaiveDate) -> Vec<NaiveDate> {
        let choisi = |jour: &NaiveDate| self.jours.iter().any(|(_, j)| *j == jour.weekday());
        match self.pas {
            Pas::Jours(_) if self.jours.is_empty() || choisi(&periode) => vec![periode],
            Pas::Jours(_) => Vec::new(),
            Pas::Semaines(_) => periode.iter_days().take(7).filter(choisi).collect(),
            Pas::Mois(_) => {
                let mois: Vec<NaiveDate> = periode
                    .iter_days()
                    .take_while(|jour| jour.month() == periode.month())
                    .collect();
                let total = mois.len() as i32;
                mois.into_iter()
                    .filter(|jour| {
                        let n = jour.day() as i32;
                        // Rang de ce jour de semaine, depuis le début et la fin.
                        let (rang, rang_fin) = ((n - 1) / 7 + 1, -((total - n) / 7 + 1));
                        self.quantiemes
                            .iter()
                            .any(|q| *q == n || *q == n - total - 1)
                            || self.jours.iter().any(|(r, j)| {
                                *j == jour.weekday() && (*r == 0 || *r == rang || *r == rang_fin)
                            })
                    })
                    .collect()
            }
        }
    }
}

fn lire_jour(code: &str) -> Option<Weekday> {
    Some(match code {
        "MO" => Weekday::Mon,
        "TU" => Weekday::Tue,
        "WE" => Weekday::Wed,
        "TH" => Weekday::Thu,
        "FR" => Weekday::Fri,
        "SA" => Weekday::Sat,
        "SU" => Weekday::Sun,
        _ => return None,
    })
}

/// Un entier entre 1 et `max`, ou compté depuis la fin (-1 à -`max`).
fn lire_borne(valeur: &str, max: i32) -> Option<i32> {
    let n: i32 = valeur.parse().ok()?;
    (n != 0 && (-max..=max).contains(&n)).then_some(n)
}

/// `TU`, `2TU` (le 2e mardi), `-1FR` (le dernier vendredi).
fn lire_rang(valeur: &str) -> Option<(i32, Weekday)> {
    let coupe = valeur.len().checked_sub(2)?;
    let jour = lire_jour(valeur.get(coupe..)?)?;
    let rang = match valeur.get(..coupe)? {
        "" => 0,
        rang => lire_borne(rang, 5)?,
    };
    Some((rang, jour))
}

/// `UNTIL` en heure locale de `tz`. Une date sans heure vaut pour toute la
/// journée ; un événement sans heure ne regarde que la date.
fn lire_fin(valeur: &str, tz: Tz, journee: bool) -> Option<NaiveDateTime> {
    let soir = |jour: NaiveDate| jour.and_hms_opt(23, 59, 59);
    if let Ok(jour) = NaiveDate::parse_from_str(valeur, "%Y%m%d") {
        return soir(jour);
    }
    let (heure, utc) = match valeur.strip_suffix('Z') {
        Some(heure) => (heure, true),
        None => (valeur, false),
    };
    let heure = NaiveDateTime::parse_from_str(heure, "%Y%m%dT%H%M%S").ok()?;
    if journee {
        soir(heure.date())
    } else if utc {
        Some(heure.and_utc().with_timezone(&tz).naive_local())
    } else {
        Some(heure)
    }
}

/// La période développée autour de `now`, en heure locale de `tz` : un an
/// avant (l'année scolaire en cours reste entière) et un an après.
pub fn fenetre(now: i64, tz: Tz) -> (NaiveDateTime, NaiveDateTime) {
    let ici = DateTime::from_timestamp(now, 0)
        .unwrap_or_default()
        .with_timezone(&tz)
        .naive_local();
    (ici - Months::new(12), ici + Months::new(12))
}
