//! L'ordre de la liste d'un endroit de l'onglet Fichiers : notes et fichiers
//! mêlés, par date (avec leurs périodes) ou par nom, et la suite page par page.

use chrono::{Datelike, NaiveDate};

use crate::time;

/// Lignes de la première page, puis de chaque suite.
const PREMIERE: usize = 30;
const SUITE: usize = 50;
/// En dessous, ni filtres ni périodes : tout se voit d'un coup d'œil.
pub(super) const PEU: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tri {
    Recents,
    Nom,
}

impl Tri {
    pub(super) fn lire(texte: &str) -> Option<Self> {
        match texte {
            "date" => Some(Self::Recents),
            "nom" => Some(Self::Nom),
            _ => None,
        }
    }

    pub(super) fn cle(self) -> &'static str {
        match self {
            Self::Recents => "date",
            Self::Nom => "nom",
        }
    }
}

/// Une note ou un fichier de l'endroit, sans son texte.
#[derive(Debug, Clone)]
pub(super) struct Element {
    pub note: bool,
    pub id: i64,
    /// Note épinglée, montrée en tête (jamais pendant une recherche).
    pub epingle: bool,
    pub updated: i64,
    /// Nom replié (sans accents ni majuscules) ; vide si le tri est par date.
    pub nom: String,
    /// Sa place dans la liste d'où il vient (notes ou fichiers).
    pub source: usize,
}

impl Element {
    fn date(&self) -> [i64; 4] {
        [
            i64::from(!self.epingle),
            -self.updated,
            i64::from(!self.note),
            -self.id,
        ]
    }
}

pub(super) fn trier(elements: &mut [Element], tri: Tri) {
    match tri {
        Tri::Recents => elements.sort_by_key(Element::date),
        Tri::Nom => elements.sort_by(|a, b| (&a.nom, !a.note, a.id).cmp(&(&b.nom, !b.note, b.id))),
    }
}

/// Où reprendre la liste : juste après la dernière ligne vue. Par date, sa
/// place exacte : rien n'est montré deux fois, même si des éléments changent
/// entre deux pages. Par nom, son identifiant et son rang : une adresse ne
/// porte jamais le titre d'une note.
/// raccourci : par nom, si la dernière ligne vue est renommée entre deux
/// pages, la suite part de sa nouvelle place ; à revoir si quelqu'un le voit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Curseur {
    Date([i64; 4]),
    Nom { note: bool, id: i64, rang: usize },
}

impl Curseur {
    pub(super) fn lire(texte: &str) -> Option<Self> {
        if let Some(reste) = texte.strip_prefix("n.") {
            let mut parts = reste.split('.');
            let curseur = Self::Nom {
                note: parts.next()? == "1",
                id: parts.next()?.parse().ok()?,
                rang: parts.next()?.parse().ok()?,
            };
            return parts.next().is_none().then_some(curseur);
        }
        let parts: Vec<i64> = texte
            .split('.')
            .map(|p| p.parse().ok())
            .collect::<Option<_>>()?;
        Some(Self::Date(parts.try_into().ok()?))
    }

    pub(super) fn tri(self) -> Tri {
        match self {
            Self::Date(_) => Tri::Recents,
            Self::Nom { .. } => Tri::Nom,
        }
    }

    pub(super) fn debut(self, elements: &[Element]) -> usize {
        match self {
            Self::Date(vu) => elements.partition_point(|e| e.date() <= vu),
            Self::Nom { note, id, rang } => elements
                .iter()
                .position(|e| e.note == note && e.id == id)
                .map_or(rang.saturating_sub(1), |i| i + 1)
                .min(elements.len()),
        }
    }
}

/// Les éléments d'une page (déjà triés), et le curseur de la suite avec le
/// nombre d'éléments qu'il reste à montrer.
pub(super) fn page(
    elements: &[Element],
    tri: Tri,
    apres: Option<Curseur>,
) -> (&[Element], Option<(String, usize)>) {
    let debut = apres.map_or(0, |c| c.debut(elements));
    let taille = if apres.is_some() { SUITE } else { PREMIERE };
    let fin = (debut + taille).min(elements.len());
    let suite = (debut < fin && fin < elements.len()).then(|| {
        let vu = &elements[fin - 1];
        let curseur = match tri {
            Tri::Recents => vu.date().map(|n| n.to_string()).join("."),
            Tri::Nom => format!("n.{}.{}.{fin}", i64::from(vu.note), vu.id),
        };
        (curseur, elements.len() - fin)
    });
    (&elements[debut..fin], suite)
}

/// La période d'une date : sa clé (identifiant de section, le même d'une page
/// à l'autre) et son titre.
pub(super) fn periode(updated: i64, today: NaiveDate) -> (String, String) {
    let jour = time::paris_date(updated);
    let mois = time::month_name(jour.month0());
    if jour >= today {
        ("jour".into(), "Aujourd'hui".into())
    } else if (today - jour).num_days() < 7 {
        ("semaine".into(), "Ces 7 derniers jours".into())
    } else if (jour.year(), jour.month()) == (today.year(), today.month()) {
        ("mois".into(), format!("Plus tôt en {mois}"))
    } else {
        let mut titre: String = mois
            .chars()
            .enumerate()
            .map(|(i, c)| if i == 0 { c.to_ascii_uppercase() } else { c })
            .collect();
        if jour.year() != today.year() {
            titre = format!("{titre} {}", jour.year());
        }
        (format!("{}-{}", jour.year(), jour.month()), titre)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(note: bool, id: i64, updated: i64, nom: &str) -> Element {
        Element {
            note,
            id,
            epingle: false,
            updated,
            nom: nom.into(),
            source: 0,
        }
    }

    fn tout_lire(elements: &[Element], tri: Tri) -> Vec<(bool, i64)> {
        let (mut vus, mut apres) = (Vec::new(), None);
        loop {
            let (lignes, suite) = page(elements, tri, apres);
            vus.extend(lignes.iter().map(|e| (e.note, e.id)));
            let Some((curseur, reste)) = suite else {
                return vus;
            };
            assert_eq!(reste, elements.len() - vus.len());
            apres = Some(Curseur::lire(&curseur).expect("curseur relu"));
        }
    }

    #[test]
    fn chaque_element_une_fois_dans_les_deux_tris() {
        // Même seconde pour tous : l'ordre ne tient qu'à l'identifiant.
        let mut elements: Vec<Element> = (1..=90)
            .flat_map(|i| [element(true, i, 5, "b"), element(false, i, 5, "a")])
            .collect();
        elements[7].epingle = true;
        for tri in [Tri::Recents, Tri::Nom] {
            trier(&mut elements, tri);
            let vus = tout_lire(&elements, tri);
            let attendu: Vec<_> = elements.iter().map(|e| (e.note, e.id)).collect();
            assert_eq!(vus, attendu, "{tri:?}");
        }
    }

    #[test]
    fn un_changement_entre_deux_pages_ne_repete_rien() {
        let mut elements: Vec<Element> = (1..=100).map(|i| element(true, i, i, "")).collect();
        trier(&mut elements, Tri::Recents);
        let (vus, suite) = page(&elements, Tri::Recents, None);
        let vus: Vec<i64> = vus.iter().map(|e| e.id).collect();
        let curseur = Curseur::lire(&suite.unwrap().0);
        // La dernière ligne vue remonte en tête, une autre arrive.
        elements.iter_mut().find(|e| e.id == 71).unwrap().updated = 500;
        elements.push(element(false, 7, 600, ""));
        trier(&mut elements, Tri::Recents);
        let (suite, _) = page(&elements, Tri::Recents, curseur);
        assert_eq!(suite[0].id, 70);
        assert!(suite.iter().all(|e| !vus.contains(&e.id)));

        // Par nom : la dernière ligne vue a disparu, la suite reprend à son rang.
        let mut elements: Vec<Element> = (1..=60)
            .map(|i| element(true, i, 0, &format!("{i:03}")))
            .collect();
        let curseur = Curseur::lire(&page(&elements, Tri::Nom, None).1.unwrap().0).unwrap();
        elements.remove(29);
        assert_eq!(page(&elements, Tri::Nom, Some(curseur)).0[0].id, 31);
    }

    #[test]
    fn un_curseur_invalide_est_refuse() {
        for faux in [
            "",
            "abc",
            "1.2.3",
            "1.2.3.4.5",
            "n.1",
            "n.1.x.3",
            "n.1.2.3.4",
        ] {
            assert_eq!(Curseur::lire(faux), None, "{faux}");
        }
    }

    #[test]
    fn les_periodes() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 25).unwrap();
        let titre = |y, m, d| {
            let jour = NaiveDate::from_ymd_opt(y, m, d).unwrap();
            periode(time::day_start(jour), today).1
        };
        assert_eq!(titre(2026, 12, 25), "Aujourd'hui");
        assert_eq!(titre(2026, 12, 26), "Aujourd'hui");
        assert_eq!(titre(2026, 12, 24), "Ces 7 derniers jours");
        assert_eq!(titre(2026, 12, 19), "Ces 7 derniers jours");
        assert_eq!(titre(2026, 12, 18), "Plus tôt en décembre");
        assert_eq!(titre(2026, 11, 30), "Novembre");
        assert_eq!(titre(2025, 12, 31), "Décembre 2025");
    }
}
