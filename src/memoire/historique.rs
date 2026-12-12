//! La vue d'ensemble de l'historique (SPEC, « Historique : usage de Claude,
//! tokens et prix estimés », étape 3) : des regroupements purs, puis la
//! géométrie des graphiques en SVG, rendus par le serveur sans JavaScript
//! (modèle : `onelife::clients::gantt`).
//!
//! Tout est calculé ici, en nombres entiers : le gabarit
//! (`memoire/historique.html`) ne fait que les poser dans les attributs `x`,
//! `y`, `width` et `height`. Ni `style=` ni script (CSP) ; les couleurs
//! viennent de classes (`.hist-entree`…) dans `app.css`.
//!
//! Les jours viennent du service en UTC (début de journée UTC, voir
//! `HistoriqueLigne::jour`) : l'API ne donne aucun découpage horaire, on ne
//! peut donc pas refaire des jours de Paris.
//! raccourci : jours UTC (minuit UTC tombe à 1 h ou 2 h à Paris), à refaire
//! en jours de Paris quand le service groupera par jour de Paris (la page le
//! dit en clair).

use std::collections::BTreeMap;

use super::modele::{Historique, HistoriqueLigne, UsageTotaux};
use super::pages::thousands;
use crate::time;

/// Secondes dans un jour.
pub const JOUR: i64 = 86_400;
/// Lignes de groupe montrées au plus ; le reste est regroupé en « Autres ».
const GROUPES_MAX: usize = 8;
/// Étiquette d'un groupe sans nom (hook qui n'a rien donné).
const NON_PRECISE: &str = "(non précisé)";

// ---------------------------------------------------------------------
// Période
// ---------------------------------------------------------------------

/// La période de la page : 7, 30 (par défaut) ou 90 jours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Periode {
    Sept,
    #[default]
    Trente,
    QuatreVingtDix,
}

impl Periode {
    pub const TOUTES: [Periode; 3] = [Self::Sept, Self::Trente, Self::QuatreVingtDix];

    /// `periode=` de l'adresse : `7`, `30` ou `90`, rien d'autre.
    pub fn parse(brut: &str) -> Option<Self> {
        Self::TOUTES.into_iter().find(|p| p.cle() == brut)
    }

    pub fn cle(self) -> &'static str {
        match self {
            Self::Sept => "7",
            Self::Trente => "30",
            Self::QuatreVingtDix => "90",
        }
    }

    pub fn jours(self) -> i64 {
        match self {
            Self::Sept => 7,
            Self::Trente => 30,
            Self::QuatreVingtDix => 90,
        }
    }
}

/// `[depuis, jusqua[` : les `jours` derniers jours UTC, aujourd'hui compris.
/// Les deux bornes tombent sur un minuit UTC, donc chaque colonne du
/// graphique est un jour entier ; `jusqua` ne change qu'une fois par jour
/// (le cache de `Memoire::statistiques` s'en sert).
pub fn fenetre(periode: Periode, now: i64) -> (i64, i64) {
    let jusqua = now.div_euclid(JOUR) * JOUR + JOUR;
    (jusqua - periode.jours() * JOUR, jusqua)
}

// ---------------------------------------------------------------------
// Chiffres
// ---------------------------------------------------------------------

/// Un run, réduit à ce que la vue d'ensemble compte. La liste des runs
/// (`/api/runs`) sert au nombre de runs, à la part d'échecs et à la durée
/// médiane : une ligne de `/api/historique` compte un run une fois par
/// (modèle, palier), donc deux fois s'il en a changé.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunLeger {
    pub debut: i64,
    /// Secondes ; absente tant que le run n'est pas fini.
    pub duree: Option<i64>,
    pub echec: bool,
    pub compte: String,
}

impl From<&super::modele::RunResume> for RunLeger {
    fn from(r: &super::modele::RunResume) -> Self {
        Self {
            debut: r.debut,
            duree: r.fin.map(|fin| (fin - r.debut).max(0)),
            echec: r.statut == "echec",
            compte: r.compte.clone(),
        }
    }
}

/// Ce que le service a rendu pour une période : les lignes d'usage et les
/// runs. Gardé en cache par le client.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Statistiques {
    pub historique: Historique,
    pub runs: Vec<RunLeger>,
    /// La liste des runs a été coupée (trop longue) : les plus anciens
    /// manquent.
    pub runs_tronque: bool,
}

/// Des tokens par catégorie.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tokens {
    pub messages: i64,
    pub entree: i64,
    pub sortie: i64,
    /// Dont réflexion (déjà comptée dans la sortie).
    pub reflexion: i64,
    /// Cache écrit pour 5 minutes et pour 1 heure.
    pub cache_ecrit: i64,
    pub cache_lu: i64,
}

impl Tokens {
    /// Ajoute un usage ; un nombre négatif venu du service compte zéro.
    fn ajouter(&mut self, u: &UsageTotaux) {
        let pos = |n: i64| n.max(0);
        self.messages += pos(u.messages);
        self.entree += pos(u.entree);
        self.sortie += pos(u.sortie);
        self.reflexion += pos(u.reflexion);
        self.cache_ecrit += pos(u.cache_5m) + pos(u.cache_1h);
        self.cache_lu += pos(u.cache_lu);
    }

    fn somme(&mut self, autre: &Tokens) {
        self.messages += autre.messages;
        self.entree += autre.entree;
        self.sortie += autre.sortie;
        self.reflexion += autre.reflexion;
        self.cache_ecrit += autre.cache_ecrit;
        self.cache_lu += autre.cache_lu;
    }

    /// Ce que les graphiques dessinent : le cache lu écraserait tout le
    /// reste, il va seulement dans les tableaux.
    pub fn dessine(&self) -> i64 {
        self.entree + self.sortie + self.cache_ecrit
    }

    /// Cache lu sur toute l'entrée (entrée, cache écrit et cache lu) ; rien
    /// quand il n'y a pas d'entrée du tout.
    pub fn taux_cache(&self) -> Option<f64> {
        let entree_totale = self.entree + self.cache_ecrit + self.cache_lu;
        (entree_totale > 0).then(|| self.cache_lu as f64 / entree_totale as f64)
    }

    /// Le taux de cache en « 87,3 % », « – » sans entrée.
    pub fn taux_texte(&self) -> String {
        self.taux_cache().map_or("–".into(), pourcent)
    }

    fn vide(&self) -> bool {
        self.dessine() + self.cache_lu == 0
    }
}

/// Les cartes de chiffres du haut de la page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cartes {
    pub runs: i64,
    pub echecs: i64,
    pub duree_mediane: Option<i64>,
    pub tokens: Tokens,
}

impl Cartes {
    /// Part des runs en échec, de 0 à 1 ; rien sans run.
    pub fn part_echecs(&self) -> Option<f64> {
        (self.runs > 0).then(|| self.echecs as f64 / self.runs as f64)
    }

    pub fn echecs_texte(&self) -> String {
        self.part_echecs().map_or("–".into(), pourcent)
    }

    pub fn mediane_texte(&self) -> String {
        self.duree_mediane
            .map_or("–".into(), super::pages::duration_label)
    }
}

/// Un jour de la période.
#[derive(Clone, Debug, PartialEq)]
pub struct Jour {
    /// Début du jour UTC, en secondes Unix.
    pub jour: i64,
    /// « 12 déc. »
    pub libelle: String,
    pub tokens: Tokens,
    pub runs: i64,
}

/// Une ligne d'un regroupement (un modèle, un compte…).
#[derive(Clone, Debug, PartialEq)]
pub struct Groupe {
    pub nom: String,
    pub tokens: Tokens,
}

/// Un regroupement : ses lignes, son graphique.
#[derive(Clone, Debug)]
pub struct Groupes {
    /// « modèle », « compte »… (« Par modèle »).
    pub titre: &'static str,
    /// En-tête de la première colonne du tableau.
    pub colonne: &'static str,
    pub lignes: Vec<Groupe>,
    pub barres: Barres,
}

/// La vue d'ensemble, prête à afficher.
#[derive(Clone, Debug)]
pub struct Vue {
    pub periode: Periode,
    pub compte: Option<String>,
    pub cartes: Cartes,
    pub jours: Vec<Jour>,
    pub histo_tokens: Histo,
    pub histo_runs: Histo,
    pub groupes: Vec<Groupes>,
    /// Rien à montrer sur la période.
    pub vide: bool,
    /// Un avertissement quand les chiffres sont incomplets.
    pub avertissement: Option<String>,
}

/// Construit la vue d'une période, pour un compte ou pour tous.
pub fn construire(stats: &Statistiques, periode: Periode, compte: Option<&str>, now: i64) -> Vue {
    let (depuis, jusqua) = fenetre(periode, now);
    let dans = |t: i64| (depuis..jusqua).contains(&t);
    let lignes: Vec<&HistoriqueLigne> = stats
        .historique
        .lignes
        .iter()
        .filter(|l| dans(l.jour) && compte.is_none_or(|c| l.compte == c))
        .collect();
    let runs: Vec<&RunLeger> = stats
        .runs
        .iter()
        .filter(|r| dans(r.debut) && compte.is_none_or(|c| r.compte == c))
        .collect();

    let mut cartes = Cartes {
        runs: runs.len() as i64,
        echecs: runs.iter().filter(|r| r.echec).count() as i64,
        duree_mediane: mediane(runs.iter().filter_map(|r| r.duree).collect()),
        tokens: Tokens::default(),
    };
    let mut jours: Vec<Jour> = (0..periode.jours())
        .map(|i| {
            let jour = depuis + i * JOUR;
            Jour {
                jour,
                libelle: time::day_month_short(time::paris_date(jour)),
                tokens: Tokens::default(),
                runs: 0,
            }
        })
        .collect();
    for l in &lignes {
        cartes.tokens.ajouter(&l.usage);
        jours[((l.jour - depuis) / JOUR) as usize]
            .tokens
            .ajouter(&l.usage);
    }
    // Les runs du jour viennent de la liste des runs, rangée dans le même
    // jour UTC que les tokens du jour.
    for r in &runs {
        jours[((r.debut - depuis) / JOUR) as usize].runs += 1;
    }

    let groupes = vec![
        grouper("modèle", "Modèle", &lignes, |l| &l.modele),
        grouper("compte", "Compte", &lignes, |l| &l.compte),
        grouper("type d'agent", "Agent", &lignes, |l| &l.agent),
        grouper("effort", "Effort", &lignes, |l| &l.effort),
    ];

    let mut avertissement = Vec::new();
    if stats.historique.tronque {
        avertissement
            .push("Le service a coupé sa réponse (trop de lignes) : les derniers jours manquent.");
    }
    if stats.runs_tronque {
        avertissement.push(
            "La liste des runs est trop longue pour être lue en entier : nombre de runs, échecs et durée médiane ne couvrent que les plus récents.",
        );
    }
    Vue {
        periode,
        compte: compte.map(str::to_string),
        histo_tokens: histo_tokens(&jours),
        histo_runs: histo_runs(&jours),
        vide: cartes.runs == 0 && cartes.tokens.vide(),
        cartes,
        jours,
        groupes,
        avertissement: (!avertissement.is_empty()).then(|| avertissement.join(" ")),
    }
}

/// La médiane (la moyenne des deux du milieu quand le nombre est pair).
fn mediane(mut valeurs: Vec<i64>) -> Option<i64> {
    valeurs.sort_unstable();
    let n = valeurs.len();
    match n {
        0 => None,
        _ if n % 2 == 1 => Some(valeurs[n / 2]),
        _ => Some((valeurs[n / 2 - 1] + valeurs[n / 2]) / 2),
    }
}

/// Regroupe les lignes par une étiquette, du plus gros au plus petit ; au-delà
/// de `GROUPES_MAX`, le reste devient « Autres ».
fn grouper(
    titre: &'static str,
    colonne: &'static str,
    lignes: &[&HistoriqueLigne],
    cle: impl Fn(&HistoriqueLigne) -> &str,
) -> Groupes {
    let mut par_nom: BTreeMap<&str, Tokens> = BTreeMap::new();
    for &l in lignes {
        let nom = Some(cle(l))
            .filter(|n| !n.is_empty())
            .unwrap_or(NON_PRECISE);
        par_nom.entry(nom).or_default().ajouter(&l.usage);
    }
    let mut groupes: Vec<Groupe> = par_nom
        .into_iter()
        .map(|(nom, tokens)| Groupe {
            nom: nom.to_string(),
            tokens,
        })
        .collect();
    groupes.sort_by(|a, b| {
        b.tokens
            .dessine()
            .cmp(&a.tokens.dessine())
            .then_with(|| a.nom.cmp(&b.nom))
    });
    if groupes.len() > GROUPES_MAX {
        let mut autres = Tokens::default();
        for g in groupes.split_off(GROUPES_MAX) {
            autres.somme(&g.tokens);
        }
        groupes.push(Groupe {
            nom: "Autres".into(),
            tokens: autres,
        });
    }
    let barres = barres(titre, &groupes);
    Groupes {
        titre,
        colonne,
        lignes: groupes,
        barres,
    }
}

// ---------------------------------------------------------------------
// Mise en forme
// ---------------------------------------------------------------------

/// Un nombre lisible : « 842 », « 1,2 k », « 12 k », « 1,2 M », « 3,1 Md ».
pub fn compact(n: i64) -> String {
    let n = n.max(0);
    if n < 1_000 {
        return n.to_string();
    }
    let (valeur, unite) = if n < 999_500 {
        (n as f64 / 1e3, "k")
    } else if n < 999_500_000 {
        (n as f64 / 1e6, "M")
    } else {
        (n as f64 / 1e9, "Md")
    };
    // Une décimale sous 10, aucune au-delà : jamais « 1000 k » ni « 10,0 k ».
    let decimales = usize::from(valeur < 9.95);
    let mut texte = format!("{valeur:.decimales$}").replace('.', ",");
    if texte.contains(',') {
        texte = texte
            .trim_end_matches('0')
            .trim_end_matches(',')
            .to_string();
    }
    format!("{texte}\u{a0}{unite}")
}

/// Un nombre exact, avec une espace entre les milliers.
pub fn exact(n: i64) -> String {
    thousands(n)
}

/// Une part de 0 à 1 en pourcentage : « 87,3 % ».
pub fn pourcent(part: f64) -> String {
    format!("{:.1}\u{a0}%", part * 100.0).replace('.', ",")
}

/// Un nom coupé à `max` caractères, avec « … ».
fn court(nom: &str, max: usize) -> String {
    if nom.chars().count() <= max {
        nom.to_string()
    } else {
        let coupe: String = nom.chars().take(max - 1).collect();
        format!("{}…", coupe.trim_end())
    }
}

// ---------------------------------------------------------------------
// Géométrie : colonnes par jour
// ---------------------------------------------------------------------

/// Largeur du `viewBox` de tous les graphiques : le SVG s'adapte à sa carte,
/// les textes restent lisibles de 360 à 520 px de large.
pub const LARGEUR: i64 = 420;
const MARGE_G: i64 = 44;
const MARGE_D: i64 = 8;
const MARGE_HAUT: i64 = 10;
const TRACE: i64 = 150;
const MARGE_BAS: i64 = 26;
/// Largeur d'une barre au plus (sur 7 jours, elle ne devient pas un mur).
const BARRE_MAX: i64 = 28;
/// Étiquettes de l'axe des jours au plus.
const ETIQUETTES_MAX: i64 = 6;

#[derive(Clone, Debug)]
pub struct Graduation {
    pub y: i64,
    pub texte: String,
}

#[derive(Clone, Debug)]
pub struct Segment {
    pub classe: &'static str,
    pub y: i64,
    pub hauteur: i64,
}

#[derive(Clone, Debug)]
pub struct Colonne {
    /// La case entière du jour (zone de survol).
    pub x: i64,
    pub largeur: i64,
    /// La barre, centrée dans sa case.
    pub barre_x: i64,
    pub barre_largeur: i64,
    /// Info-bulle.
    pub titre: String,
    pub segments: Vec<Segment>,
}

#[derive(Clone, Debug)]
pub struct Etiquette {
    pub x: i64,
    pub texte: String,
}

/// Un histogramme empilé : une colonne par jour.
#[derive(Clone, Debug)]
pub struct Histo {
    pub largeur: i64,
    pub hauteur: i64,
    /// Ordonnée de la ligne de base (zéro).
    pub base: i64,
    pub gauche: i64,
    pub droite: i64,
    pub graduations: Vec<Graduation>,
    pub colonnes: Vec<Colonne>,
    pub etiquettes: Vec<Etiquette>,
    /// Résumé pour les lecteurs d'écran.
    pub label: String,
}

/// Un jour à dessiner : son étiquette, son info-bulle, une valeur par classe.
struct Point {
    libelle: String,
    titre: String,
    valeurs: Vec<i64>,
}

/// Le pas de la graduation : trois repères (0, pas, 2 × pas) qui couvrent
/// `max` avec le moins de vide, parmi 1 à 8 × 10^k.
fn pas_graduation(max: i64) -> i64 {
    let mut echelle: i64 = 1;
    while echelle < i64::MAX / 20 {
        for m in [1, 2, 3, 4, 5, 6, 7, 8] {
            if m * echelle * 2 >= max {
                return m * echelle;
            }
        }
        echelle *= 10;
    }
    max
}

/// Les colonnes empilées de `points` (une classe CSS par valeur, de bas en
/// haut). Une valeur négative compte zéro ; une barre ne dépasse jamais la
/// zone de tracé.
fn histogramme(points: &[Point], classes: &[&'static str], label: String) -> Histo {
    let n = points.len().max(1) as i64;
    let largeur_trace = LARGEUR - MARGE_G - MARGE_D;
    let base = MARGE_HAUT + TRACE;
    let total = |p: &Point| p.valeurs.iter().map(|v| (*v).max(0)).sum::<i64>();
    let max = points.iter().map(total).max().unwrap_or(0);
    let pas = pas_graduation(max.max(1));
    let plafond = 2 * pas;
    // Hauteur en pixels d'une valeur cumulée, arrondie (une règle de trois en
    // entiers : `v` ne dépasse pas `plafond`).
    let echelle = |v: i64| {
        ((i128::from(v) * i128::from(TRACE) + i128::from(plafond / 2)) / i128::from(plafond)) as i64
    };

    let case = (largeur_trace / n).max(1);
    let barre_largeur = (case - if case >= 6 { 2 } else { 1 }).clamp(1, BARRE_MAX);
    let mut colonnes = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate() {
        let x = MARGE_G + i as i64 * case;
        let mut segments = Vec::new();
        let (mut cumul, mut bas) = (0, base);
        for (classe, v) in classes.iter().zip(&p.valeurs) {
            cumul += (*v).max(0);
            let haut = base - echelle(cumul.min(plafond));
            if bas > haut {
                segments.push(Segment {
                    classe,
                    y: haut,
                    hauteur: bas - haut,
                });
            }
            bas = bas.min(haut);
        }
        colonnes.push(Colonne {
            x,
            largeur: case,
            barre_x: x + (case - barre_largeur) / 2,
            barre_largeur,
            titre: p.titre.clone(),
            segments,
        });
    }

    let intervalle = (n + ETIQUETTES_MAX - 1) / ETIQUETTES_MAX;
    let etiquettes = points
        .iter()
        .enumerate()
        .filter(|(i, _)| *i as i64 % intervalle == 0)
        .map(|(i, p)| Etiquette {
            x: MARGE_G + i as i64 * case + case / 2,
            texte: p.libelle.clone(),
        })
        .collect();
    let graduations = [0, pas, plafond]
        .into_iter()
        .map(|v| Graduation {
            y: base - echelle(v),
            texte: compact(v),
        })
        .collect();
    Histo {
        largeur: LARGEUR,
        hauteur: base + MARGE_BAS,
        base,
        gauche: MARGE_G,
        droite: LARGEUR - MARGE_D,
        graduations,
        colonnes,
        etiquettes,
        label,
    }
}

/// Les trois catégories dessinées, du bas vers le haut.
pub const CLASSES_TOKENS: [&str; 3] = ["hist-entree", "hist-sortie", "hist-cache-ecrit"];

fn histo_tokens(jours: &[Jour]) -> Histo {
    let points: Vec<Point> = jours
        .iter()
        .map(|j| Point {
            libelle: j.libelle.clone(),
            titre: format!(
                "{} : entrée {}, sortie {}, cache écrit {}, runs {}",
                j.libelle,
                compact(j.tokens.entree),
                compact(j.tokens.sortie),
                compact(j.tokens.cache_ecrit),
                j.runs
            ),
            valeurs: vec![j.tokens.entree, j.tokens.sortie, j.tokens.cache_ecrit],
        })
        .collect();
    let total: i64 = jours.iter().map(|j| j.tokens.dessine()).sum();
    let label = match jours.iter().max_by_key(|j| j.tokens.dessine()) {
        Some(pic) if total > 0 => format!(
            "Tokens par jour, du {} au {} : {} au total hors cache lu, pic le {} ({}).",
            jours[0].libelle,
            jours[jours.len() - 1].libelle,
            compact(total),
            pic.libelle,
            compact(pic.tokens.dessine())
        ),
        _ => "Tokens par jour : aucun token sur la période.".into(),
    };
    histogramme(&points, &CLASSES_TOKENS, label)
}

fn histo_runs(jours: &[Jour]) -> Histo {
    let points: Vec<Point> = jours
        .iter()
        .map(|j| Point {
            libelle: j.libelle.clone(),
            titre: format!("{} : runs {}", j.libelle, j.runs),
            valeurs: vec![j.runs],
        })
        .collect();
    let total: i64 = jours.iter().map(|j| j.runs).sum();
    let label = match jours.iter().max_by_key(|j| j.runs) {
        Some(pic) if total > 0 => format!(
            "Runs par jour, du {} au {} : {} au total, pic le {} ({}).",
            jours[0].libelle,
            jours[jours.len() - 1].libelle,
            total,
            pic.libelle,
            pic.runs
        ),
        _ => "Runs par jour : aucun run sur la période.".into(),
    };
    histogramme(&points, &["hist-runs"], label)
}

// ---------------------------------------------------------------------
// Géométrie : barres horizontales
// ---------------------------------------------------------------------

/// Hauteur d'une ligne : le nom et le total au-dessus, la barre dessous.
const LIGNE: i64 = 40;
pub const BARRE: i64 = 14;
pub const MARGE_H: i64 = 8;
const NOM_CARACTERES: usize = 30;

#[derive(Clone, Debug)]
pub struct SegmentH {
    pub classe: &'static str,
    pub x: i64,
    pub largeur: i64,
}

#[derive(Clone, Debug)]
pub struct LigneBarre {
    pub y_texte: i64,
    pub y_barre: i64,
    /// Le nom, coupé s'il est long (entier dans l'info-bulle).
    pub nom: String,
    pub titre: String,
    /// Le total dessiné, en « 1,2 M ».
    pub valeur: String,
    pub segments: Vec<SegmentH>,
}

/// Des barres horizontales empilées, une par groupe.
#[derive(Clone, Debug)]
pub struct Barres {
    pub largeur: i64,
    pub hauteur: i64,
    /// Fin de la barre pleine, où s'aligne le total.
    pub droite: i64,
    pub lignes: Vec<LigneBarre>,
    pub label: String,
}

fn barres(titre: &str, groupes: &[Groupe]) -> Barres {
    let plein = LARGEUR - 2 * MARGE_H;
    let max = groupes
        .iter()
        .map(|g| g.tokens.dessine())
        .max()
        .unwrap_or(0);
    // Largeur en pixels d'une valeur cumulée, arrondie.
    let echelle = |v: i64| {
        if max > 0 {
            ((i128::from(v) * i128::from(plein) + i128::from(max / 2)) / i128::from(max)) as i64
        } else {
            0
        }
    };
    let lignes = groupes
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let y = MARGE_H / 2 + i as i64 * LIGNE;
            let t = &g.tokens;
            let (mut cumul, mut x) = (0, MARGE_H);
            let mut segments = Vec::new();
            for (classe, v) in CLASSES_TOKENS
                .iter()
                .zip([t.entree, t.sortie, t.cache_ecrit])
            {
                cumul += v;
                let fin = MARGE_H + echelle(cumul);
                if fin > x {
                    segments.push(SegmentH {
                        classe,
                        x,
                        largeur: fin - x,
                    });
                }
                x = x.max(fin);
            }
            LigneBarre {
                y_texte: y + 12,
                y_barre: y + 18,
                nom: court(&g.nom, NOM_CARACTERES),
                titre: format!(
                    "{} : entrée {}, sortie {}, cache écrit {}, messages {}",
                    g.nom,
                    compact(t.entree),
                    compact(t.sortie),
                    compact(t.cache_ecrit),
                    t.messages
                ),
                valeur: compact(t.dessine()),
                segments,
            }
        })
        .collect();
    let label = if max == 0 {
        format!("Tokens par {titre} : aucun token sur la période.")
    } else {
        let tete: Vec<String> = groupes
            .iter()
            .take(3)
            .map(|g| format!("{} {}", g.nom, compact(g.tokens.dessine())))
            .collect();
        format!("Tokens par {titre} : {}.", tete.join(", "))
    };
    Barres {
        largeur: LARGEUR,
        hauteur: groupes.len() as i64 * LIGNE + MARGE_H,
        droite: LARGEUR - MARGE_H,
        lignes,
        label,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le 12 décembre 2026 à midi UTC.
    const NOW: i64 = 1_797_076_800;

    fn minuit(now: i64) -> i64 {
        now.div_euclid(JOUR) * JOUR
    }

    #[allow(clippy::too_many_arguments)]
    fn ligne(
        jour: i64,
        modele: &str,
        compte: &str,
        agent: &str,
        entree: i64,
        sortie: i64,
        cache_5m: i64,
        cache_lu: i64,
    ) -> HistoriqueLigne {
        HistoriqueLigne {
            jour,
            modele: modele.into(),
            compte: compte.into(),
            agent: agent.into(),
            effort: "medium".into(),
            statut: "ok".into(),
            runs: 1,
            usage: UsageTotaux {
                messages: 2,
                entree,
                sortie,
                reflexion: sortie / 10,
                cache_5m,
                cache_1h: 0,
                cache_lu,
                recherches_web: 0,
            },
            ..Default::default()
        }
    }

    fn run(debut: i64, duree: Option<i64>, echec: bool, compte: &str) -> RunLeger {
        RunLeger {
            debut,
            duree,
            echec,
            compte: compte.into(),
        }
    }

    #[test]
    fn la_periode_est_validee() {
        assert_eq!(Periode::parse("7"), Some(Periode::Sept));
        assert_eq!(Periode::parse("30"), Some(Periode::Trente));
        assert_eq!(Periode::parse("90"), Some(Periode::QuatreVingtDix));
        for mauvaise in [
            "", "0", "1", "14", "30 ", " 30", "-7", "abc", "3650", "007", "90j",
        ] {
            assert_eq!(Periode::parse(mauvaise), None, "{mauvaise:?}");
        }
        assert_eq!(Periode::default(), Periode::Trente);
        assert_eq!(Periode::Trente.jours(), 30);
    }

    #[test]
    fn la_fenetre_est_faite_de_jours_utc_entiers() {
        for periode in Periode::TOUTES {
            let (depuis, jusqua) = fenetre(periode, NOW);
            assert_eq!(depuis % JOUR, 0);
            assert_eq!(jusqua % JOUR, 0);
            assert_eq!(jusqua - depuis, periode.jours() * JOUR);
            // Aujourd'hui est le dernier jour.
            assert_eq!(jusqua, minuit(NOW) + JOUR);
        }
        // Une seconde avant minuit : encore le même jour.
        let soir = minuit(NOW) + JOUR - 1;
        assert_eq!(fenetre(Periode::Sept, soir).1, minuit(NOW) + JOUR);
        assert_eq!(fenetre(Periode::Sept, soir + 1).1, minuit(NOW) + 2 * JOUR);
    }

    #[test]
    fn le_taux_de_cache_ne_divise_jamais_par_zero() {
        assert_eq!(Tokens::default().taux_cache(), None);
        let seulement_sortie = Tokens {
            sortie: 500,
            ..Default::default()
        };
        assert_eq!(seulement_sortie.taux_cache(), None);
        let t = Tokens {
            entree: 50,
            cache_ecrit: 50,
            cache_lu: 900,
            ..Default::default()
        };
        assert_eq!(t.taux_cache(), Some(0.9));
        let sans_cache = Tokens {
            entree: 10,
            ..Default::default()
        };
        assert_eq!(sans_cache.taux_cache(), Some(0.0));
        assert_eq!(Cartes::default().part_echecs(), None);
    }

    #[test]
    fn les_nombres_se_lisent() {
        assert_eq!(compact(0), "0");
        assert_eq!(compact(842), "842");
        assert_eq!(compact(1_000), "1\u{a0}k");
        assert_eq!(compact(1_234), "1,2\u{a0}k");
        assert_eq!(compact(12_345), "12\u{a0}k");
        assert_eq!(compact(123_456), "123\u{a0}k");
        assert_eq!(compact(999_499), "999\u{a0}k");
        assert_eq!(compact(999_500), "1\u{a0}M");
        assert_eq!(compact(1_240_000), "1,2\u{a0}M");
        assert_eq!(compact(100_000), "100\u{a0}k");
        assert_eq!(compact(10_000_000), "10\u{a0}M");
        assert_eq!(compact(12_400_000), "12\u{a0}M");
        assert_eq!(compact(3_100_000_000), "3,1\u{a0}Md");
        assert_eq!(compact(-5), "0");
        assert_eq!(pourcent(0.873), "87,3\u{a0}%");
        assert_eq!(pourcent(0.0), "0,0\u{a0}%");
        assert_eq!(exact(1_234_567), "1\u{202f}234\u{202f}567");
    }

    #[test]
    fn le_nombre_de_runs_vient_de_la_liste_pas_des_lignes() {
        let aujourdhui = minuit(NOW);
        // Un seul run, deux modèles : deux lignes (`runs` vaut 1 dans chacune).
        let stats = Statistiques {
            historique: Historique {
                lignes: vec![
                    ligne(
                        aujourdhui,
                        "haiku",
                        "perso",
                        "explorateur",
                        10,
                        5,
                        100,
                        1_000,
                    ),
                    ligne(
                        aujourdhui,
                        "sonnet",
                        "perso",
                        "explorateur",
                        20,
                        15,
                        200,
                        3_000,
                    ),
                ],
                ..Default::default()
            },
            runs: vec![run(aujourdhui + 60, Some(120), false, "perso")],
            runs_tronque: false,
        };
        let vue = construire(&stats, Periode::Sept, None, NOW);
        assert_eq!(vue.cartes.runs, 1);
        assert_eq!(vue.cartes.echecs, 0);
        assert_eq!(vue.cartes.duree_mediane, Some(120));
        assert_eq!(vue.cartes.tokens.entree, 30);
        assert_eq!(vue.cartes.tokens.cache_lu, 4_000);
        assert_eq!(vue.cartes.tokens.cache_ecrit, 300);
        assert_eq!(vue.jours.last().unwrap().runs, 1);
    }

    #[test]
    fn regroupements_par_jour_compte_modele_et_filtre() {
        let aujourdhui = minuit(NOW);
        let hier = aujourdhui - JOUR;
        let tres_vieux = aujourdhui - 40 * JOUR;
        let stats = Statistiques {
            historique: Historique {
                lignes: vec![
                    ligne(tres_vieux, "opus", "perso", "a", 1_000, 1_000, 0, 0),
                    ligne(hier, "haiku", "perso", "explorateur", 10, 5, 100, 1_000),
                    ligne(aujourdhui, "sonnet", "école", "testeur", 20, 15, 200, 3_000),
                    ligne(aujourdhui, "sonnet", "perso", "testeur", 30, 25, 0, 0),
                    // Hors de la période (futur) : ignorée.
                    ligne(aujourdhui + JOUR, "opus", "perso", "a", 9, 9, 9, 9),
                ],
                ..Default::default()
            },
            runs: vec![
                run(hier + 5, Some(60), true, "perso"),
                run(aujourdhui + 5, Some(100), false, "école"),
                run(aujourdhui + 9, None, false, "perso"),
                run(tres_vieux, Some(5), false, "perso"),
            ],
            runs_tronque: false,
        };
        // 30 jours : la ligne de il y a 40 jours n'y est pas.
        let vue = construire(&stats, Periode::Trente, None, NOW);
        assert_eq!(vue.jours.len(), 30);
        assert_eq!(vue.jours[29].jour, aujourdhui);
        assert_eq!(vue.jours[28].jour, hier);
        assert_eq!(vue.jours[29].tokens.entree, 50);
        assert_eq!(vue.jours[28].tokens.entree, 10);
        assert_eq!(vue.jours[28].runs, 1);
        assert_eq!(vue.jours[29].runs, 2);
        assert_eq!(vue.jours[0].tokens, Tokens::default());
        assert_eq!(vue.cartes.runs, 3);
        assert_eq!(vue.cartes.echecs, 1);
        // Un run sans fin n'entre pas dans la médiane : (60 + 100) / 2.
        assert_eq!(vue.cartes.duree_mediane, Some(80));
        assert_eq!(
            vue.cartes.part_echecs().map(|p| (p * 300.0).round()),
            Some(100.0)
        );
        let noms = |g: &Groupes| g.lignes.iter().map(|l| l.nom.clone()).collect::<Vec<_>>();
        // Tri par tokens dessinés (entrée + sortie + cache écrit), du plus gros.
        assert_eq!(noms(&vue.groupes[0]), ["sonnet", "haiku"]);
        assert_eq!(noms(&vue.groupes[1]), ["école", "perso"]);
        assert_eq!(noms(&vue.groupes[2]), ["testeur", "explorateur"]);
        // Sept jours : plus de run de « il y a 40 jours », mais le reste.
        assert_eq!(construire(&stats, Periode::Sept, None, NOW).cartes.runs, 3);
        // Filtre par compte : les lignes et les runs de ce compte seulement.
        let ecole = construire(&stats, Periode::Trente, Some("école"), NOW);
        assert_eq!(ecole.cartes.runs, 1);
        assert_eq!(ecole.cartes.tokens.entree, 20);
        assert_eq!(noms(&ecole.groupes[1]), ["école"]);
        // Un compte inconnu n'a rien : la vue est vide, sans erreur.
        let inconnu = construire(&stats, Periode::Trente, Some("nulle-part"), NOW);
        assert!(inconnu.vide && inconnu.cartes.runs == 0);
        assert!(inconnu.groupes.iter().all(|g| g.lignes.is_empty()));
    }

    #[test]
    fn la_mediane_et_les_groupes_en_trop() {
        assert_eq!(mediane(vec![]), None);
        assert_eq!(mediane(vec![7]), Some(7));
        assert_eq!(mediane(vec![9, 1, 5]), Some(5));
        assert_eq!(mediane(vec![1, 2, 3, 10]), Some(2));

        let aujourdhui = minuit(NOW);
        let lignes: Vec<HistoriqueLigne> = (0..12)
            .map(|i| {
                ligne(
                    aujourdhui,
                    &format!("m{i:02}"),
                    "",
                    "x",
                    10 * (i + 1),
                    0,
                    0,
                    0,
                )
            })
            .collect();
        let stats = Statistiques {
            historique: Historique {
                lignes,
                ..Default::default()
            },
            ..Default::default()
        };
        let vue = construire(&stats, Periode::Sept, None, NOW);
        let modeles = &vue.groupes[0].lignes;
        assert_eq!(modeles.len(), GROUPES_MAX + 1);
        assert_eq!(modeles[0].nom, "m11");
        assert_eq!(modeles[GROUPES_MAX].nom, "Autres");
        // m00 à m03 : 10 + 20 + 30 + 40.
        assert_eq!(modeles[GROUPES_MAX].tokens.entree, 100);
        // Un compte vide devient « (non précisé) ».
        assert_eq!(vue.groupes[1].lignes[0].nom, NON_PRECISE);
    }

    #[test]
    fn des_nombres_negatifs_du_service_comptent_zero() {
        let aujourdhui = minuit(NOW);
        let mut l = ligne(aujourdhui, "x", "a", "b", -50, 10, -5, -9);
        l.usage.reflexion = -1;
        let stats = Statistiques {
            historique: Historique {
                lignes: vec![l],
                ..Default::default()
            },
            ..Default::default()
        };
        let vue = construire(&stats, Periode::Sept, None, NOW);
        let t = vue.cartes.tokens;
        assert_eq!(
            (t.entree, t.sortie, t.cache_ecrit, t.cache_lu, t.reflexion),
            (0, 10, 0, 0, 0)
        );
        assert_eq!(t.taux_cache(), None);
    }

    /// Ce qu'un histogramme doit toujours tenir, quelles que soient les données.
    fn verifier(h: &Histo) {
        for c in &h.colonnes {
            assert!(c.largeur >= 1 && c.barre_largeur >= 1 && c.barre_largeur <= c.largeur);
            assert!(c.barre_x >= c.x && c.barre_x + c.barre_largeur <= c.x + c.largeur);
            assert!(c.x >= h.gauche && c.x + c.largeur <= h.droite);
            let mut bas = h.base;
            for s in &c.segments {
                assert!(s.hauteur > 0, "hauteur nulle ou négative : {s:?}");
                assert!(s.y >= MARGE_HAUT, "dépasse le haut : {s:?}");
                assert!(s.y + s.hauteur <= bas, "se chevauche : {s:?}");
                bas = s.y;
            }
        }
        for g in &h.graduations {
            assert!(g.y >= MARGE_HAUT && g.y <= h.base);
        }
        assert!(h.hauteur > h.base);
    }

    fn point(libelle: &str, valeurs: &[i64]) -> Point {
        Point {
            libelle: libelle.into(),
            titre: libelle.into(),
            valeurs: valeurs.to_vec(),
        }
    }

    #[test]
    fn les_hauteurs_sont_proportionnelles_et_jamais_negatives() {
        let points = [
            point("a", &[100, 50, 50]),
            point("b", &[50, 25, 25]),
            point("c", &[0, 0, 0]),
            point("d", &[-10, 30, -1]),
        ];
        let h = histogramme(&points, &CLASSES_TOKENS, String::new());
        verifier(&h);
        let total = |i: usize| {
            h.colonnes[i]
                .segments
                .iter()
                .map(|s| s.hauteur)
                .sum::<i64>()
        };
        // « b » vaut la moitié de « a » (à un pixel d'arrondi près).
        assert!(
            (total(0) - 2 * total(1)).abs() <= 1,
            "{} {}",
            total(0),
            total(1)
        );
        // Dans « a », l'entrée vaut la moitié du total, sortie et cache le quart.
        let a = &h.colonnes[0].segments;
        assert_eq!(a.len(), 3);
        assert!((a[0].hauteur - 2 * a[1].hauteur).abs() <= 1);
        assert!((a[1].hauteur - a[2].hauteur).abs() <= 1);
        // Les segments vont de bas en haut dans l'ordre des classes.
        assert_eq!(
            a.iter().map(|s| s.classe).collect::<Vec<_>>(),
            CLASSES_TOKENS
        );
        assert!(h.colonnes[2].segments.is_empty());
        // Les valeurs négatives comptent zéro : seule la sortie de « d » reste.
        assert_eq!(h.colonnes[3].segments.len(), 1);
        assert_eq!(h.colonnes[3].segments[0].classe, "hist-sortie");
        // La plus haute barre tient dans le tracé et reste sous le plafond.
        assert!(total(0) <= TRACE);
        assert_eq!(h.graduations.len(), 3);
        assert_eq!(h.graduations[0].y, h.base);
        assert_eq!(h.graduations[0].texte, "0");
    }

    #[test]
    fn histogramme_sans_donnee_ni_jour_ne_plante_pas() {
        verifier(&histogramme(&[], &CLASSES_TOKENS, String::new()));
        verifier(&histogramme(
            &[point("a", &[0, 0, 0])],
            &CLASSES_TOKENS,
            String::new(),
        ));
        // Des valeurs énormes ne débordent pas.
        let enorme = i64::MAX / 4;
        verifier(&histogramme(
            &[point("a", &[enorme, 0, 0])],
            &CLASSES_TOKENS,
            String::new(),
        ));
    }

    #[test]
    fn le_pas_de_graduation_couvre_le_maximum() {
        for max in [
            1,
            2,
            3,
            5,
            7,
            99,
            100,
            101,
            12_345,
            987_654_321,
            5_000_000_000_000,
        ] {
            let pas = pas_graduation(max);
            assert!(2 * pas >= max, "{max} : {pas}");
            // Pas plus de 25 % de vide au-dessus du maximum, hors tout petit.
            assert!(max < 8 || 2 * pas * 4 <= max * 5 + 8, "{max} : {pas}");
        }
    }

    #[test]
    fn les_colonnes_tiennent_sur_7_30_et_90_jours() {
        let aujourdhui = minuit(NOW);
        let lignes = (0..90)
            .map(|i| {
                ligne(
                    aujourdhui - i * JOUR,
                    "m",
                    "c",
                    "a",
                    1_000 + i,
                    500,
                    2_000,
                    9_000,
                )
            })
            .collect();
        let stats = Statistiques {
            historique: Historique {
                lignes,
                ..Default::default()
            },
            ..Default::default()
        };
        for periode in Periode::TOUTES {
            let vue = construire(&stats, periode, None, NOW);
            assert_eq!(vue.histo_tokens.colonnes.len() as i64, periode.jours());
            verifier(&vue.histo_tokens);
            verifier(&vue.histo_runs);
            let etiquettes = vue.histo_tokens.etiquettes.len() as i64;
            assert!((1..=ETIQUETTES_MAX).contains(&etiquettes), "{etiquettes}");
            assert!(!vue.vide);
            assert!(vue.histo_tokens.label.contains("pic le"));
            // Le cache lu n'est pas dessiné, mais il est dans les cartes.
            assert!(vue.cartes.tokens.cache_lu > 0);
        }
        // Sur 7 jours, une barre n'est pas un mur.
        let sept = construire(&stats, Periode::Sept, None, NOW);
        assert_eq!(sept.histo_tokens.colonnes[0].barre_largeur, BARRE_MAX);
    }

    #[test]
    fn les_barres_horizontales_sont_proportionnelles_et_sans_debordement() {
        let g = |nom: &str, entree, sortie, cache_ecrit| Groupe {
            nom: nom.into(),
            tokens: Tokens {
                entree,
                sortie,
                cache_ecrit,
                cache_lu: 9_999_999,
                ..Default::default()
            },
        };
        let groupes = [
            g("sonnet", 100, 100, 200),
            g("haiku", 50, 25, 25),
            g("un-nom-de-modele-beaucoup-trop-long-pour-tenir", 0, 0, 0),
        ];
        let b = barres("modèle", &groupes);
        let largeur = |i: usize| b.lignes[i].segments.iter().map(|s| s.largeur).sum::<i64>();
        assert_eq!(largeur(0), LARGEUR - 2 * MARGE_H);
        assert!((largeur(0) - 4 * largeur(1)).abs() <= 3);
        assert_eq!(largeur(2), 0);
        for l in &b.lignes {
            let mut x = MARGE_H;
            for s in &l.segments {
                assert!(s.largeur > 0 && s.x >= x, "{s:?}");
                x = s.x + s.largeur;
            }
            assert!(x <= b.droite);
            assert!(l.y_barre + BARRE <= b.hauteur);
        }
        assert!(
            b.lignes[2].nom.ends_with('…') && b.lignes[2].nom.chars().count() <= NOM_CARACTERES
        );
        assert!(
            b.lignes[2]
                .titre
                .starts_with("un-nom-de-modele-beaucoup-trop-long-pour-tenir")
        );
        assert!(b.label.contains("sonnet"));
        // Sans groupe, ou sans token dessiné : pas de division par zéro.
        assert!(barres("effort", &[]).lignes.is_empty());
        assert_eq!(largeur_totale(&barres("effort", &[g("x", 0, 0, 0)])), 0);
    }

    fn largeur_totale(b: &Barres) -> i64 {
        b.lignes
            .iter()
            .flat_map(|l| &l.segments)
            .map(|s| s.largeur)
            .sum()
    }
}
