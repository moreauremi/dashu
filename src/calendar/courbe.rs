//! La courbe de la semaine (Accueil ; Jour de l'Agenda sur téléphone, Semaine
//! sur ordinateur) : sept points du lundi au dimanche, dont la hauteur est la charge
//! du jour, en heures. Une heure à l'agenda compte pour une heure (deux
//! événements en même temps ne comptent qu'une fois), une tâche à rendre aussi.
//!
//! Elle ne ment pas : le tracé passe par les sept valeurs et reste, entre deux
//! jours, entre leurs deux valeurs (interpolation monotone) ; le haut du dessin
//! vaut au moins [`PLEIN`], une semaine légère reste basse. Les chiffres exacts
//! sont dans le libellé de chaque jour.

use chrono::{Datelike, Duration, NaiveDate};
use sqlx::SqlitePool;

use crate::auth::session::Ctx;
use crate::time;
use crate::web::AppResult;

/// Charge, en heures, qui touche le haut du dessin ; plus si un jour la dépasse.
const PLEIN: f64 = 8.0;
/// Le dessin : sept colonnes de 100, étirées à la largeur de l'écran.
const COLONNE: f64 = 100.0;
/// Hauteurs du sommet et du sol, en centièmes ; au-dessus, la place de l'aile.
const HAUT: f64 = 36.0;
const SOL: f64 = 97.0;
/// Haut du dessin rogné sur ordinateur, où l'aile peut dépasser : le tracé ne monte jamais plus haut que [`HAUT`].
const ROGNE: f64 = 25.0;

pub struct Jour {
    pub iso: String,
    pub lettre: &'static str,
    pub numero: u32,
    /// « Jeudi 4 février 2027 : 8 h de cours et 4 tâches à rendre »
    pub label: String,
    /// « 8 h 15 », puis « 1 tâche », ou « libre » : sous le jour, sur ordinateur.
    pub chiffres: Vec<String>,
    /// Le jour le plus chargé.
    pub plein: bool,
    pub today: bool,
    pub selected: bool,
}

pub struct Courbe {
    pub jours: Vec<Jour>,
    pub trace: String,
    /// Le passé : du bord gauche à maintenant, sur 700.
    pub passe: String,
    /// L'aile sur maintenant : (jours depuis lundi minuit, hauteur du tracé), cette semaine seulement.
    aile: Option<(f64, f64)>,
    /// Rien de prévu, aucun jour.
    pub vide: bool,
    /// « Ta semaine » ou, dans l'Agenda, le jour choisi et ses chiffres.
    pub titre: String,
    /// « Le plus chargé : jeudi, 8 h et 4 tâches », ou que rien n'est prévu.
    pub legende: String,
}

/// Le cadre du tracé, selon la place (`_courbe_dessin.html`).
pub struct Dessin {
    pub id: &'static str,
    pub vue: String,
    /// (gauche, haut) de l'aile, en pour cent du cadre.
    pub aile: Option<(String, String)>,
    pub taille: u32,
}

impl Courbe {
    /// Les `jours` premiers jours (5 ou 7), sans le haut vide sur ordinateur (`ordi`).
    pub fn dessin(&self, jours: usize, ordi: bool) -> Dessin {
        let (largeur, haut) = (jours as f64, if ordi { ROGNE } else { 0.0 });
        Dessin {
            // Le téléphone garde le sien : les deux peuvent être dans la même page.
            id: if ordi {
                "courbe-passe-ordi"
            } else {
                "courbe-passe"
            },
            vue: format!("0 {haut} {} {}", largeur * COLONNE, 100.0 - haut),
            aile: self.aile.filter(|a| a.0 < largeur).map(|(ici, y)| {
                (
                    // Entière à l'écran, même lundi à l'aube et dimanche soir.
                    format!("{:.2}%", ici.clamp(0.2, largeur - 0.2) / largeur * 100.0),
                    format!("{:.1}%", (y - haut) / (100.0 - haut) * 100.0),
                )
            }),
            taille: if ordi { 24 } else { 20 },
        }
    }

    /// « Ta semaine · le plus chargé : jeudi, 8 h et 4 tâches »
    pub fn phrase(&self) -> String {
        if self.vide {
            self.legende.clone()
        } else {
            format!(
                "Ta semaine · {}",
                self.legende.replacen("Le plus", "le plus", 1)
            )
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Charge {
    minutes: i64,
    /// Tout vient d'agendas iCal : on peut dire « de cours ».
    cours: bool,
    taches: i64,
}

impl Charge {
    fn heures(self) -> f64 {
        self.minutes as f64 / 60.0 + self.taches as f64
    }

    fn vide(self) -> bool {
        self.minutes == 0 && self.taches == 0
    }

    /// « 8 h », « 4 tâches » ; un jour vide : « libre ».
    fn chiffres(self) -> Vec<String> {
        if self.vide() {
            return vec!["libre".to_string()];
        }
        let seul = |minutes, taches| Self {
            minutes,
            taches,
            ..self
        };
        [seul(self.minutes, 0), seul(0, self.taches)]
            .into_iter()
            .filter(|c| !c.vide())
            .map(|c| c.texte(false))
            .collect()
    }

    /// « 8 h et 4 tâches » ; `long` : « 8 h de cours et 4 tâches à rendre ».
    fn texte(self, long: bool) -> String {
        let heures = (self.minutes > 0).then(|| {
            let suite = match (long, self.cours) {
                (false, _) => "",
                (true, true) => " de cours",
                (true, false) => " à l'agenda",
            };
            format!("{}{suite}", duree(self.minutes))
        });
        let taches = (self.taches > 0).then(|| {
            format!(
                "{}\u{a0}tâche{}{}",
                self.taches,
                if self.taches > 1 { "s" } else { "" },
                if long { " à rendre" } else { "" }
            )
        });
        match (heures, taches) {
            (Some(h), Some(t)) => format!("{h} et {t}"),
            (Some(seul), None) | (None, Some(seul)) => seul,
            (None, None) => "rien de prévu".to_string(),
        }
    }
}

/// « 45 min », « 8 h », « 1 h 30 »
fn duree(minutes: i64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m}\u{a0}min"),
        (h, 0) => format!("{h}\u{a0}h"),
        (h, m) => format!("{h}\u{a0}h\u{a0}{m:02}"),
    }
}

/// Un événement (début, fin, cours) ou une tâche à rendre (son jour, en dernier).
type Ligne = (i64, i64, bool, Option<String>);

/// La charge de chaque jour de la semaine de ce lundi.
fn charges(lundi: NaiveDate, lignes: &[Ligne]) -> [Charge; 7] {
    std::array::from_fn(|i| {
        let jour = lundi + Duration::days(i as i64);
        let iso = jour.format("%Y-%m-%d").to_string();
        let debut = time::day_start(jour);
        let fin = time::day_start(jour + Duration::days(1));
        // Bornés au jour et triés : un chevauchement ne compte qu'une fois.
        let mut heures: Vec<(i64, i64, bool)> = lignes
            .iter()
            .filter(|l| l.3.is_none() && l.1 > debut && l.0 < fin)
            .map(|l| (l.0.max(debut), l.1.min(fin), l.2))
            .collect();
        heures.sort_unstable();
        let (mut secondes, mut jusqu_a) = (0, debut);
        for &(de, a, _) in &heures {
            secondes += (a - de.max(jusqu_a)).max(0);
            jusqu_a = jusqu_a.max(a);
        }
        Charge {
            minutes: secondes / 60,
            cours: heures.iter().all(|h| h.2),
            taches: lignes
                .iter()
                .filter(|l| l.3.as_deref() == Some(iso.as_str()))
                .count() as i64,
        }
    })
}

/// Hauteur dans le dessin (0 en haut) de chaque charge.
fn hauteurs(charges: &[Charge; 7]) -> [f64; 7] {
    let plein = charges.iter().map(|c| c.heures()).fold(PLEIN, f64::max);
    charges.map(|c| SOL - c.heures() / plein * (SOL - HAUT))
}

/// Pentes (par jour) d'une interpolation cubique monotone (Fritsch et Butland) :
/// nulle aux bords et aux sommets, sinon la moyenne harmonique des deux écarts.
fn pentes(y: &[f64; 7]) -> [f64; 7] {
    std::array::from_fn(|i| {
        if i == 0 || i == 6 {
            return 0.0;
        }
        let (avant, apres) = (y[i] - y[i - 1], y[i + 1] - y[i]);
        if avant * apres <= 0.0 {
            0.0
        } else {
            2.0 * avant * apres / (avant + apres)
        }
    })
}

/// Les quatre hauteurs de Bézier entre le jour `i` et le suivant.
fn segment(y: &[f64; 7], pentes: &[f64; 7], i: usize) -> [f64; 4] {
    [
        y[i],
        y[i] + pentes[i] / 3.0,
        y[i + 1] - pentes[i + 1] / 3.0,
        y[i + 1],
    ]
}

/// Le tracé, d'un bord à l'autre : plat avant midi lundi et après midi dimanche.
fn trace(y: &[f64; 7]) -> String {
    let pentes = pentes(y);
    let centre = |i: usize| (i as f64 + 0.5) * COLONNE;
    let segments: String = (0..6)
        .map(|i| {
            let [_, b, c, fin] = segment(y, &pentes, i);
            format!(
                "C{:.1} {b:.1} {:.1} {c:.1} {:.1} {fin:.1}",
                centre(i) + COLONNE / 3.0,
                centre(i + 1) - COLONNE / 3.0,
                centre(i + 1)
            )
        })
        .collect();
    format!("M0 {:.1}H{:.1}{segments}H700", y[0], centre(0))
}

/// Hauteur du tracé à cet instant, en jours depuis lundi minuit.
fn hauteur_a(y: &[f64; 7], jours: f64) -> f64 {
    let x = (jours - 0.5).clamp(0.0, 6.0);
    let i = (x as usize).min(5);
    let t = x - i as f64;
    let [a, b, c, d] = segment(y, &pentes(y), i);
    let u = 1.0 - t;
    u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
}

/// Le premier des jours les plus chargés ; `None` si la semaine est vide.
fn sommet(charges: &[Charge; 7]) -> Option<usize> {
    let plus = (1..7).fold(0, |plus, i| {
        if charges[i].heures() > charges[plus].heures() {
            i
        } else {
            plus
        }
    });
    (!charges[plus].vide()).then_some(plus)
}

/// La courbe de la semaine de `date`, pour l'espace actif (tous depuis Perso).
/// `agenda` : dans l'Agenda, où `date` est le jour choisi. Une seule requête.
pub async fn semaine(
    db: &SqlitePool,
    ctx: &Ctx,
    date: NaiveDate,
    now: i64,
    agenda: bool,
) -> AppResult<Courbe> {
    let lundi = time::monday_of(date);
    let iso = |jour: NaiveDate| jour.format("%Y-%m-%d").to_string();
    let lignes: Vec<Ligne> = sqlx::query_as(
        r#"SELECT e.starts_at, e.ends_at, e.event_id IS NULL, NULL
           FROM agenda_items e
           WHERE e.user_id = ?1 AND e.all_day = 0 AND e.ends_at > ?3 AND e.starts_at < ?4
             AND (?2 IS NULL AND NOT e.doublon AND e.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR e.space_id = ?2)
           UNION ALL
           SELECT 0, 0, 0, due_date
           FROM tasks
           WHERE ?7 AND done = 0 AND due_date BETWEEN ?5 AND ?6
             AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
             AND (?2 IS NULL AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR space_id = ?2)"#,
    )
    .bind(ctx.user.id)
    .bind(ctx.scope(false))
    .bind(time::day_start(lundi))
    .bind(time::day_start(lundi + Duration::days(7)))
    .bind(iso(lundi))
    .bind(iso(lundi + Duration::days(6)))
    .bind(!ctx.tools.is_cut("tasks"))
    .fetch_all(db)
    .await?;
    let mut courbe = dessiner(lundi, date, now, &charges(lundi, &lignes), agenda);
    // Sans emploi du temps, « Semaine libre » laisserait croire qu'il n'y a pas cours.
    if courbe.vide && !crate::dashboard::jour::a_un_agenda(db, ctx).await? {
        courbe.legende = "Pas encore d'emploi du temps".to_string();
    }
    Ok(courbe)
}

fn dessiner(
    lundi: NaiveDate,
    date: NaiveDate,
    now: i64,
    charges: &[Charge; 7],
    agenda: bool,
) -> Courbe {
    let today = time::paris_date(now);
    let y = hauteurs(charges);
    // Maintenant, en jours depuis lundi minuit ; hors de la semaine, tout est passé ou à venir.
    let ici = (today - lundi).num_days() as f64 + (now - time::day_start(today)) as f64 / 86_400.0;
    let nom = |i: usize| time::weekday((lundi + Duration::days(i as i64)).weekday());
    let choisi = date.weekday().num_days_from_monday() as usize;
    let titre = if agenda {
        format!(
            "{}\u{a0}: {}",
            super::capitalize(nom(choisi)),
            charges[choisi].texte(false)
        )
    } else {
        "Ta semaine".to_string()
    };
    let plein = sommet(charges);
    let legende = match plein {
        None => "Semaine libre, rien de prévu".to_string(),
        Some(i) if agenda && i == choisi => "Le plus chargé".to_string(),
        // Le jour en premier : sur un petit écran, la fin est coupée.
        Some(i) if agenda => format!("{}, le plus chargé", super::capitalize(nom(i))),
        Some(i) => format!(
            "Le plus chargé\u{a0}: {}, {}",
            nom(i),
            charges[i].texte(false)
        ),
    };
    Courbe {
        jours: (0..7)
            .map(|i| {
                let jour = lundi + Duration::days(i as i64);
                Jour {
                    iso: jour.format("%Y-%m-%d").to_string(),
                    lettre: super::STRIP_LETTERS[i],
                    numero: jour.day(),
                    label: format!(
                        "{}{}\u{a0}: {}",
                        super::capitalize(&time::date_long(jour)),
                        if jour == today { ", aujourd'hui" } else { "" },
                        charges[i].texte(true)
                    ),
                    chiffres: charges[i].chiffres(),
                    plein: plein == Some(i),
                    today: jour == today,
                    selected: agenda && jour == date,
                }
            })
            .collect(),
        trace: trace(&y),
        passe: format!("{:.1}", ici.clamp(0.0, 7.0) * COLONNE),
        aile: (0.0..7.0).contains(&ici).then(|| (ici, hauteur_a(&y, ici))),
        vide: plein.is_none(),
        titre,
        legende,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lundi() -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 2, 1).unwrap()
    }

    fn semaine_de(heures: [i64; 7]) -> [Charge; 7] {
        heures.map(|h| Charge {
            minutes: h * 60,
            cours: true,
            taches: 0,
        })
    }

    #[test]
    fn la_charge_compte_les_heures_une_fois_et_les_taches() {
        let h = |jour, heure: i64| time::day_start(lundi() + Duration::days(jour)) + heure * 3600;
        let lignes = [
            (h(0, 8), h(0, 10), true, None),
            (h(0, 9), h(0, 11), true, None), // chevauche : 3 h en tout
            (h(0, 9), h(0, 10), true, None), // dedans
            (h(1, 22), h(2, 2), false, None), // sur deux jours
            (0, 0, false, Some("2027-02-01".to_string())),
            (0, 0, false, Some("2027-02-07".to_string())),
        ];
        let c = charges(lundi(), &lignes);
        assert_eq!((c[0].minutes, c[0].taches, c[0].cours), (180, 1, true));
        assert_eq!((c[1].minutes, c[2].minutes, c[1].cours), (120, 120, false));
        assert!(c[3].vide());
        assert_eq!(c[6].taches, 1);
        assert_eq!(sommet(&c), Some(0));
        assert_eq!(
            c[0].texte(true),
            "3\u{a0}h de cours et 1\u{a0}tâche à rendre"
        );
        assert_eq!(c[3].texte(false), "rien de prévu");
        assert_eq!(duree(90), "1\u{a0}h\u{a0}30");
    }

    /// Le tracé passe par les sept valeurs, et rien ne dépasse entre deux jours :
    /// une courbe de Bézier reste entre ses quatre points de contrôle.
    #[test]
    fn la_courbe_passe_par_les_valeurs_et_ne_deborde_jamais() {
        for heures in [
            [6, 7, 4, 9, 3, 1, 0],
            [0, 12, 0, 12, 0, 0, 5],
            [8, 8, 8, 0, 0, 1, 24],
            [1, 2, 9, 10, 0, 0, 0],
        ] {
            let y = hauteurs(&semaine_de(heures));
            let p = pentes(&y);
            for (i, &valeur) in y.iter().enumerate() {
                assert!((hauteur_a(&y, i as f64 + 0.5) - valeur).abs() < 1e-9);
                assert!((HAUT..=SOL).contains(&valeur));
            }
            for i in 0..6 {
                let (bas, haut) = (y[i].min(y[i + 1]) - 1e-9, y[i].max(y[i + 1]) + 1e-9);
                for controle in segment(&y, &p, i) {
                    assert!((bas..=haut).contains(&controle), "{heures:?}, jour {i}");
                }
            }
        }
    }

    #[test]
    fn une_semaine_legere_reste_basse_et_une_vide_est_plate() {
        let legere = hauteurs(&semaine_de([0, 2, 0, 1, 0, 0, 0]));
        assert!(SOL - legere[1] <= (SOL - HAUT) / 4.0 + 1e-9);
        // Mardi midi : un jour et demi depuis lundi minuit.
        let now = time::day_start(lundi()) + 36 * 3600;
        let vide = dessiner(lundi(), lundi(), now, &Default::default(), false);
        assert_eq!(vide.legende, "Semaine libre, rien de prévu");
        assert_eq!(vide.trace.matches(" 97.0").count(), 19);
        assert_eq!(vide.phrase(), "Semaine libre, rien de prévu");
        let telephone = vide.dessin(7, false);
        assert_eq!(telephone.vue, "0 0 700 100");
        assert_eq!(telephone.aile, Some(("21.43%".into(), "97.0%".into())));
        assert_eq!(vide.passe, "150.0");
    }

    /// Ordinateur : le haut vide est rogné, et la semaine de 5 jours garde ses colonnes.
    #[test]
    fn le_dessin_de_l_ordinateur_est_rogne_et_se_cale_sur_les_colonnes() {
        let mut charges = semaine_de([2, 8, 0, 0, 0, 3, 0]);
        charges[1].taches = 1;
        // Mardi midi : sur le sommet du jour le plus chargé, tout en haut.
        let mardi = time::day_start(lundi()) + 36 * 3600;
        let c = dessiner(lundi(), lundi(), mardi, &charges, false);
        let cinq = c.dessin(5, true);
        assert_eq!(cinq.vue, "0 25 500 75");
        assert_eq!(cinq.aile, Some(("30.00%".into(), "14.7%".into())));
        assert_eq!(c.dessin(7, true).aile.unwrap().0, "21.43%");
        assert_eq!(c.jours[1].chiffres, ["8\u{a0}h", "1\u{a0}tâche"]);
        assert_eq!(c.jours[2].chiffres, ["libre"]);
        assert_eq!(c.jours.iter().filter(|j| j.plein).count(), 1);
        assert!(c.jours[1].plein);
        assert_eq!(
            c.phrase(),
            "Ta semaine · le plus chargé\u{a0}: mardi, 8\u{a0}h et 1\u{a0}tâche"
        );
        // Samedi : hors des cinq colonnes, l'aile disparaît.
        let samedi = time::day_start(lundi()) + 132 * 3600;
        let c = dessiner(lundi(), lundi(), samedi, &charges, false);
        assert!(c.dessin(5, true).aile.is_none() && c.dessin(7, true).aile.is_some());
    }

    #[test]
    fn une_autre_semaine_n_a_pas_d_aile() {
        let charges = semaine_de([1, 2, 3, 4, 0, 0, 0]);
        let apres = time::day_start(lundi() + Duration::days(9));
        let avant = time::day_start(lundi() - Duration::days(1));
        let passee = dessiner(lundi(), lundi(), apres, &charges, true);
        assert!(passee.dessin(7, false).aile.is_none());
        assert_eq!(passee.passe, "700.0");
        assert_eq!(passee.titre, "Lundi\u{a0}: 1\u{a0}h");
        assert_eq!(passee.legende, "Jeudi, le plus chargé");
        assert_eq!(
            dessiner(lundi(), lundi(), avant, &charges, true).passe,
            "0.0"
        );
    }
}
