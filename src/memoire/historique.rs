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
//! Les jours sont des jours de Paris (minuit à Paris, heure d'été comprise,
//! par `time.rs`) : le service groupe ainsi, et dashu y range aussi les runs.
//! Un jour fait donc 23, 24 ou 25 heures. Un service d'avant ce changement
//! rend encore des jours UTC (minuit UTC) : chaque ligne est rangée dans le
//! jour de Paris qui porte la même date, au pire un décalage d'un jour sur
//! 1 h ou 2 h de chiffres, le temps de la mise à jour (le service est mis à
//! jour avant dashu).

use std::collections::BTreeMap;

use chrono::{Duration, NaiveDate};

use super::modele::{
    FENETRE_5H, FENETRE_5H_SECS, FENETRE_7J, FENETRE_7J_SECS, Historique, HistoriqueLigne,
    RunResume, UsageModele, UsageTotaux,
};
use super::pages::thousands;
use super::prix;
use super::quota::{Releve, nom_fenetre};
use super::usage::AGENT_PRINCIPAL;
use crate::config::TarifsModele;
use crate::time;

/// « 0,01 $ », « 0,184 $ » : le montant d'un coût estimé (le même texte que
/// 1Life).
pub use crate::onelife::generation::money as argent;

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

/// `[depuis, jusqua[` : les `jours` derniers jours de Paris, aujourd'hui
/// compris. Les deux bornes tombent sur un minuit à Paris, donc chaque colonne
/// du graphique est un jour entier ; `jusqua` ne change qu'une fois par jour
/// (le cache de `Memoire::statistiques` s'en sert).
pub fn fenetre(periode: Periode, now: i64) -> (i64, i64) {
    let (premier, demain) = bornes(periode, now);
    (time::day_start(premier), time::day_start(demain))
}

/// Le premier jour de la période et le lendemain du dernier (aujourd'hui).
fn bornes(periode: Periode, now: i64) -> (NaiveDate, NaiveDate) {
    let demain = time::paris_date(now) + Duration::days(1);
    (demain - Duration::days(periode.jours()), demain)
}

// ---------------------------------------------------------------------
// Chiffres
// ---------------------------------------------------------------------

/// Un run, réduit à ce que la vue d'ensemble compte. La liste des runs
/// (`/api/runs`) sert au nombre de runs, à la part d'échecs et à la durée
/// médiane : une ligne de `/api/historique` compte un run une fois par
/// (modèle, palier), donc deux fois s'il en a changé.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunLeger {
    /// `AAAA-MM-JJ/HHMMSS-agent`.
    pub id: String,
    pub titre: String,
    pub agent: String,
    pub modele: String,
    /// Les tokens du run, avec le détail par (modèle, palier) quand le
    /// service le donne (voir `prix::cout_run`).
    pub usage: Option<UsageTotaux>,
    pub usage_modeles: Vec<UsageModele>,
    pub debut: i64,
    /// Secondes ; absente tant que le run n'est pas fini.
    pub duree: Option<i64>,
    pub echec: bool,
    pub compte: String,
}

impl From<&RunResume> for RunLeger {
    fn from(r: &RunResume) -> Self {
        Self {
            id: r.id.clone(),
            titre: r.titre.clone(),
            agent: r.agent_type.clone(),
            modele: r.modele.clone(),
            usage: r.usage,
            usage_modeles: r.usage_modeles.clone(),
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
    /// Coût estimé des lignes qui ont un tarif, en millionièmes de dollar.
    pub cout: i64,
    /// Tokens des lignes sans tarif (modèle inconnu) : hors du coût.
    pub non_chiffres: i64,
}

impl Tokens {
    /// Ajoute une ligne de l'API : ses tokens, et son coût ou, sans tarif,
    /// ses tokens non chiffrés.
    fn ajouter_ligne(&mut self, l: &HistoriqueLigne, tarifs: &[TarifsModele]) {
        self.ajouter(&l.usage);
        match prix::cout(tarifs, &l.modele, &l.palier, &l.usage) {
            Some(c) => self.cout += c,
            None => self.non_chiffres += prix::tokens(&l.usage),
        }
    }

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
        self.cout += autre.cout;
        self.non_chiffres += autre.non_chiffres;
    }

    /// Le coût en « 0,45 $ » ; « – » quand rien n'a de tarif.
    pub fn cout_court(&self) -> String {
        if self.cout == 0 && self.non_chiffres > 0 {
            "–".into()
        } else {
            argent(self.cout)
        }
    }

    /// Le coût d'une ligne de tableau : « sans tarif » en entier, ou le coût
    /// suivi de ce qui n'est pas chiffré.
    pub fn cout_texte(&self) -> String {
        match (self.cout, self.non_chiffres) {
            (_, 0) => argent(self.cout),
            (0, _) => "sans tarif".into(),
            (c, n) => format!("{} + {} sans tarif", argent(c), compact(n)),
        }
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
        (entree_totale > 0).then_some(self.cache_lu as f64 / entree_totale as f64)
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
    /// Coût estimé des sous-agents seuls : la conversation principale n'est
    /// pas un run, elle n'entre pas dans le coût moyen par run.
    pub cout_runs: i64,
}

impl Cartes {
    /// Part des runs en échec, de 0 à 1 ; rien sans run.
    pub fn part_echecs(&self) -> Option<f64> {
        (self.runs > 0).then_some(self.echecs as f64 / self.runs as f64)
    }

    pub fn echecs_texte(&self) -> String {
        self.part_echecs().map_or("–".into(), pourcent)
    }

    pub fn mediane_texte(&self) -> String {
        self.duree_mediane
            .map_or("–".into(), super::pages::duration_label)
    }

    /// Le coût estimé moyen d'un run : le coût des sous-agents sur le nombre
    /// de runs de la liste ; « – » sans run ou sans coût.
    pub fn cout_moyen_texte(&self) -> String {
        if self.runs > 0 && self.cout_runs > 0 {
            argent((self.cout_runs + self.runs / 2) / self.runs)
        } else {
            "–".into()
        }
    }
}

/// Un jour de la période.
#[derive(Clone, Debug, PartialEq)]
pub struct Jour {
    /// Début du jour de Paris, en secondes Unix.
    pub jour: i64,
    /// « 12 déc. »
    pub libelle: String,
    pub tokens: Tokens,
    pub runs: i64,
    /// Coût estimé du jour par modèle de la légende (`Vue::legende_cout`).
    pub couts: Vec<i64>,
}

/// Un modèle du graphique de coût : sa couleur et son nom.
#[derive(Clone, Debug, PartialEq)]
pub struct LegendeModele {
    pub classe: &'static str,
    pub nom: String,
}

/// Un run parmi les plus chers de la période.
#[derive(Clone, Debug, PartialEq)]
pub struct RunCher {
    pub href: String,
    pub titre: String,
    pub compte: String,
    pub agent: String,
    pub modele: String,
    pub cout: String,
    /// Le service n'a pas détaillé l'usage par modèle : coût approché
    /// (`prix::cout_run`).
    pub approche: bool,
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
    /// Coût par jour, empilé par modèle.
    pub histo_cout: Histo,
    pub legende_cout: Vec<LegendeModele>,
    /// Les runs les plus chers, du plus cher au moins cher.
    pub chers: Vec<RunCher>,
    /// Au moins un des runs les plus chers est chiffré sans détail.
    pub chers_approches: bool,
    pub groupes: Vec<Groupes>,
    /// Rien à montrer sur la période.
    pub vide: bool,
    /// Un avertissement quand les chiffres sont incomplets.
    pub avertissement: Option<String>,
}

/// Construit la vue d'une période, pour un compte ou pour tous.
pub fn construire(
    stats: &Statistiques,
    periode: Periode,
    compte: Option<&str>,
    now: i64,
    tarifs: &[TarifsModele],
) -> Vue {
    let (premier, demain) = bornes(periode, now);
    let (depuis, jusqua) = (time::day_start(premier), time::day_start(demain));
    let dans = |t: i64| (depuis..jusqua).contains(&t);
    // Le jour (indice de `jours`) d'un instant de la période.
    let indice = |t: i64| {
        (time::paris_date(t) - premier)
            .num_days()
            .clamp(0, periode.jours() - 1) as usize
    };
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
        cout_runs: 0,
    };
    let legende_cout = legende_cout(&lignes, tarifs);
    let mut jours: Vec<Jour> = (0..periode.jours())
        .map(|i| {
            let date = premier + Duration::days(i);
            Jour {
                jour: time::day_start(date),
                libelle: time::day_month_short(date),
                tokens: Tokens::default(),
                runs: 0,
                couts: vec![0; legende_cout.len()],
            }
        })
        .collect();
    for l in &lignes {
        let avant = cartes.tokens.cout;
        cartes.tokens.ajouter_ligne(l, tarifs);
        if l.agent != AGENT_PRINCIPAL {
            cartes.cout_runs += cartes.tokens.cout - avant;
        }
        let jour = &mut jours[indice(l.jour)];
        jour.tokens.ajouter_ligne(l, tarifs);
        if let Some(c) = prix::cout(tarifs, &l.modele, &l.palier, &l.usage) {
            // Un modèle hors de la légende va dans « Autres », la dernière.
            let place = legende_cout
                .iter()
                .position(|m| m.nom == l.modele)
                .unwrap_or(legende_cout.len().saturating_sub(1));
            if let Some(case) = jour.couts.get_mut(place) {
                *case += c;
            }
        }
    }
    // Les runs du jour viennent de la liste des runs, rangés dans le même
    // jour de Paris que les tokens du jour.
    for r in &runs {
        jours[indice(r.debut)].runs += 1;
    }

    let groupes = vec![
        grouper("modèle", "Modèle", &lignes, tarifs, |l| &l.modele),
        grouper("compte", "Compte", &lignes, tarifs, |l| &l.compte),
        grouper("type d'agent", "Agent", &lignes, tarifs, |l| &l.agent),
        grouper("effort", "Effort", &lignes, tarifs, |l| &l.effort),
    ];
    let chers = runs_chers(&runs, tarifs);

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
        histo_cout: histo_cout(&jours, &legende_cout),
        legende_cout,
        chers_approches: chers.iter().any(|r| r.approche),
        chers,
        vide: cartes.runs == 0 && cartes.tokens.vide(),
        cartes,
        jours,
        groupes,
        avertissement: (!avertissement.is_empty()).then(|| avertissement.join(" ")),
    }
}

/// Modèles distincts dessinés au plus dans le graphique de coût ; le reste
/// est regroupé en « Autres ».
const MODELES_COUT_MAX: usize = 4;
/// Une couleur par modèle de la légende, « Autres » comprise.
pub const CLASSES_MODELES: [&str; MODELES_COUT_MAX + 1] =
    ["hist-m1", "hist-m2", "hist-m3", "hist-m4", "hist-m5"];

/// Les modèles du graphique de coût : les plus chers de la période, puis
/// « Autres » s'il en reste. Un modèle sans tarif n'a pas de coût à dessiner.
fn legende_cout(lignes: &[&HistoriqueLigne], tarifs: &[TarifsModele]) -> Vec<LegendeModele> {
    let mut par_modele: BTreeMap<&str, i64> = BTreeMap::new();
    for l in lignes {
        if let Some(c) = prix::cout(tarifs, &l.modele, &l.palier, &l.usage).filter(|&c| c > 0) {
            *par_modele.entry(&l.modele).or_default() += c;
        }
    }
    let mut tries: Vec<(&str, i64)> = par_modele.into_iter().collect();
    tries.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let plus = tries.len() > MODELES_COUT_MAX;
    let mut noms: Vec<String> = tries
        .iter()
        .take(MODELES_COUT_MAX)
        .map(|(nom, _)| nom.to_string())
        .collect();
    if plus {
        noms.push("Autres".into());
    }
    noms.into_iter()
        .zip(CLASSES_MODELES)
        .map(|(nom, classe)| LegendeModele { classe, nom })
        .collect()
}

/// Runs montrés au plus dans « les plus chers ».
const CHERS_MAX: usize = 10;
/// Titre d'un run coupé à cette longueur, en caractères.
const TITRE_MAX: usize = 80;

/// Les runs les plus chers, du plus cher au moins cher (à égalité, le plus
/// récent) ; un run sans usage, sans tarif ou à zéro n'y est pas.
fn runs_chers(runs: &[&RunLeger], tarifs: &[TarifsModele]) -> Vec<RunCher> {
    let mut chers: Vec<(i64, i64, &RunLeger)> = runs
        .iter()
        .filter_map(|r| {
            let c = prix::cout_run(tarifs, &r.modele, r.usage.as_ref()?, &r.usage_modeles)?;
            (c > 0).then_some((c, r.debut, *r))
        })
        .collect();
    chers.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    chers
        .into_iter()
        .take(CHERS_MAX)
        .map(|(c, _, r)| RunCher {
            href: super::pages::run_href(&r.id),
            titre: court(
                Some(r.titre.trim())
                    .filter(|t| !t.is_empty())
                    .unwrap_or(&r.id),
                TITRE_MAX,
            ),
            compte: r.compte.clone(),
            agent: r.agent.clone(),
            modele: r.modele.clone(),
            cout: argent(c),
            approche: r.usage_modeles.is_empty(),
        })
        .collect()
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
    tarifs: &[TarifsModele],
    cle: impl Fn(&HistoriqueLigne) -> &str,
) -> Groupes {
    let mut par_nom: BTreeMap<&str, Tokens> = BTreeMap::new();
    for &l in lignes {
        let nom = Some(cle(l))
            .filter(|n| !n.is_empty())
            .unwrap_or(NON_PRECISE);
        par_nom.entry(nom).or_default().ajouter_ligne(l, tarifs);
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

/// Une graduation de coût : « 0,50 $ » sous 10 $, « 80 $ » au-delà (l'axe est
/// étroit).
fn argent_axe(micro: i64) -> String {
    if micro < 10_000_000 {
        argent(micro)
    } else {
        format!("{}\u{a0}$", thousands((micro + 500_000) / 1_000_000))
    }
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
fn histogramme(
    points: &[Point],
    classes: &[&'static str],
    label: String,
    unite: fn(i64) -> String,
) -> Histo {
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
            texte: unite(v),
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
    histogramme(&points, &CLASSES_TOKENS, label, compact)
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
    histogramme(&points, &["hist-runs"], label, compact)
}

fn histo_cout(jours: &[Jour], legende: &[LegendeModele]) -> Histo {
    let points: Vec<Point> = jours
        .iter()
        .map(|j| {
            let total: i64 = j.couts.iter().sum();
            let parts: Vec<String> = legende
                .iter()
                .zip(&j.couts)
                .filter(|(_, c)| **c > 0)
                .map(|(m, c)| format!("{} {}", m.nom, argent(*c)))
                .collect();
            Point {
                libelle: j.libelle.clone(),
                titre: if total > 0 {
                    format!("{} : {} ({})", j.libelle, argent(total), parts.join(", "))
                } else {
                    format!("{} : aucun coût", j.libelle)
                },
                valeurs: j.couts.clone(),
            }
        })
        .collect();
    let totaux: Vec<i64> = jours.iter().map(|j| j.couts.iter().sum()).collect();
    let total: i64 = totaux.iter().sum();
    let label = match totaux.iter().enumerate().max_by_key(|(_, c)| **c) {
        Some((i, pic)) if total > 0 => format!(
            "Coût estimé par jour, du {} au {} : {} au total, pic le {} ({}).",
            jours[0].libelle,
            jours[jours.len() - 1].libelle,
            argent(total),
            jours[i].libelle,
            argent(*pic)
        ),
        _ => "Coût estimé par jour : aucun coût sur la période.".into(),
    };
    histogramme(&points, &CLASSES_MODELES, label, argent_axe)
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
                    "{} : entrée {}, sortie {}, cache écrit {}, messages {}, coût estimé {}",
                    g.nom,
                    compact(t.entree),
                    compact(t.sortie),
                    compact(t.cache_ecrit),
                    t.messages,
                    t.cout_texte()
                ),
                valeur: format!("{} · {}", compact(t.dessine()), t.cout_court()),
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

// ---------------------------------------------------------------------
// Courbes de quota (relevés de `GET /api/quota/historique`)
// ---------------------------------------------------------------------

/// Un morceau de courbe : une fenêtre de quota entre deux remises à zéro (la
/// courbe retombe à chaque remise à zéro, on ne relie pas les deux fenêtres).
#[derive(Clone, Debug, PartialEq)]
pub struct Morceau {
    /// `hist-courbe-5h` ou `hist-courbe-7j`.
    pub classe: &'static str,
    /// Attribut `points` d'une `<polyline>` : « x,y x,y ».
    pub points: String,
}

/// Le dernier point d'une fenêtre, marqué d'un rond (un seul relevé ne
/// dessine aucune ligne).
#[derive(Clone, Debug, PartialEq)]
pub struct Rond {
    pub classe: &'static str,
    pub x: i64,
    pub y: i64,
    pub titre: String,
}

/// Un jour du tableau : le plus fort pourcentage de chaque fenêtre.
#[derive(Clone, Debug, PartialEq)]
pub struct JourQuota {
    pub libelle: String,
    pub cinq: Option<i64>,
    pub sept: Option<i64>,
}

/// La courbe d'un compte : 5 heures et 7 jours sur la période.
#[derive(Clone, Debug)]
pub struct CourbeQuota {
    pub compte: String,
    pub largeur: i64,
    pub hauteur: i64,
    pub base: i64,
    pub gauche: i64,
    pub droite: i64,
    pub graduations: Vec<Graduation>,
    pub etiquettes: Vec<Etiquette>,
    pub morceaux: Vec<Morceau>,
    pub ronds: Vec<Rond>,
    pub jours: Vec<JourQuota>,
    pub label: String,
}

/// Les courbes de quota, ou la raison de leur absence.
#[derive(Clone, Debug)]
pub enum Courbes {
    Disponibles {
        comptes: Vec<CourbeQuota>,
        tronque: bool,
    },
    /// Service d'avant la route (404).
    ServiceAncien,
    /// Autre échec : la section le dit, la page reste utilisable.
    Indisponibles,
}

/// Construit les courbes de `[depuis, jusqua[` à partir des points du
/// service, pour tous les comptes ou un seul.
pub fn courbes_quota(
    points: &[Releve],
    depuis: i64,
    jusqua: i64,
    compte: Option<&str>,
) -> Vec<CourbeQuota> {
    let mut noms: Vec<&str> = points
        .iter()
        .map(|p| p.compte.as_str())
        .filter(|c| compte.is_none_or(|k| k == *c))
        .collect();
    noms.sort_unstable();
    noms.dedup();
    let largeur_trace = LARGEUR - MARGE_G - MARGE_D;
    let base = MARGE_HAUT + TRACE;
    let span = (jusqua - depuis).max(1);
    let x = |t: i64| {
        MARGE_G
            + ((i128::from((t - depuis).clamp(0, span)) * i128::from(largeur_trace))
                / i128::from(span)) as i64
    };
    let y = |p: f64| base - (p.clamp(0.0, 100.0) * TRACE as f64 / 100.0).round() as i64;
    let graduations = [0, 50, 100]
        .map(|v| Graduation {
            y: y(v as f64),
            texte: format!("{v} %"),
        })
        .to_vec();
    let etiquettes: Vec<Etiquette> = (0..ETIQUETTES_MAX)
        .map(|i| {
            let t = depuis + span * i / ETIQUETTES_MAX;
            Etiquette {
                x: x(t),
                texte: time::day_month_short(time::paris_date(t)),
            }
        })
        .collect();

    noms.into_iter()
        .map(|nom| {
            let mut morceaux = Vec::new();
            let mut ronds = Vec::new();
            let mut jours: BTreeMap<NaiveDate, (Option<f64>, Option<f64>)> = BTreeMap::new();
            for (fenetre, classe, duree) in [
                (FENETRE_5H, "hist-courbe-5h", FENETRE_5H_SECS),
                (FENETRE_7J, "hist-courbe-7j", FENETRE_7J_SECS),
            ] {
                let mut suite: Vec<&Releve> = Vec::new();
                let mut fermer = |suite: &mut Vec<&Releve>| {
                    if suite.len() > 1 {
                        let pts: Vec<String> = suite
                            .iter()
                            .map(|p| format!("{},{}", x(p.releve_at), y(p.pourcentage)))
                            .collect();
                        morceaux.push(Morceau {
                            classe,
                            points: pts.join(" "),
                        });
                    }
                    suite.clear();
                };
                let mut dernier: Option<&Releve> = None;
                for p in points
                    .iter()
                    .filter(|p| p.compte == nom && p.fenetre == fenetre)
                {
                    if suite
                        .last()
                        .is_some_and(|q| (p.resets_at - q.resets_at).abs() >= duree / 2)
                    {
                        fermer(&mut suite);
                    }
                    suite.push(p);
                    dernier = Some(p);
                    let case = jours.entry(time::paris_date(p.releve_at)).or_default();
                    let m = if fenetre == FENETRE_5H {
                        &mut case.0
                    } else {
                        &mut case.1
                    };
                    *m = Some(m.map_or(p.pourcentage, |v| v.max(p.pourcentage)));
                }
                fermer(&mut suite);
                if let Some(p) = dernier {
                    ronds.push(Rond {
                        classe,
                        x: x(p.releve_at),
                        y: y(p.pourcentage),
                        titre: format!(
                            "{} {} : {} %, {}",
                            nom_fenetre(fenetre),
                            time::day_month_short(time::paris_date(p.releve_at)),
                            p.pourcentage.round() as i64,
                            time::hm(p.releve_at)
                        ),
                    });
                }
            }
            let jours: Vec<JourQuota> = jours
                .into_iter()
                .map(|(d, (c, s))| JourQuota {
                    libelle: time::day_month_short(d),
                    cinq: c.map(|v| v.round() as i64),
                    sept: s.map(|v| v.round() as i64),
                })
                .collect();
            let label = match ronds
                .iter()
                .map(|r| r.titre.as_str())
                .collect::<Vec<_>>()
                .as_slice()
            {
                [] => format!("Quota du compte {nom} : aucun relevé."),
                t => format!(
                    "Quota du compte {nom}, derniers relevés : {}.",
                    t.join(" ; ")
                ),
            };
            CourbeQuota {
                compte: nom.to_string(),
                largeur: LARGEUR,
                hauteur: base + MARGE_BAS,
                base,
                gauche: MARGE_G,
                droite: LARGEUR - MARGE_D,
                graduations: graduations.clone(),
                etiquettes: etiquettes.clone(),
                morceaux,
                ronds,
                jours,
                label,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le 12 décembre 2026 à midi UTC.
    const NOW: i64 = 1_797_076_800;

    /// Minuit à Paris du jour de `now`.
    fn minuit(now: i64) -> i64 {
        time::day_start(time::paris_date(now))
    }

    /// Minuit à Paris, `n` jours avant celui de `NOW` (négatif : après).
    fn il_y_a(n: i64) -> i64 {
        time::day_start(time::paris_date(NOW) - Duration::days(n))
    }

    /// Un instant lu « 2026-12-12T23:30:00Z ».
    fn instant(rfc3339: &str) -> i64 {
        chrono::DateTime::parse_from_rfc3339(rfc3339)
            .unwrap()
            .timestamp()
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
            ..Default::default()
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
    fn la_fenetre_est_faite_de_jours_de_paris_entiers() {
        for periode in Periode::TOUTES {
            let (depuis, jusqua) = fenetre(periode, NOW);
            // Aujourd'hui (le 12 à Paris) est le dernier jour.
            assert_eq!(jusqua, instant("2026-12-12T23:00:00Z"));
            assert_eq!(minuit(depuis), depuis);
            let attendu = periode.jours() * JOUR;
            // Sur 90 jours, la fenêtre passe le changement d'heure du 25 octobre
            // 2026 : un jour de 25 heures.
            let attendu = if periode == Periode::QuatreVingtDix {
                attendu + 3_600
            } else {
                attendu
            };
            assert_eq!(jusqua - depuis, attendu, "{periode:?}");
        }
        // L'hiver : 23 h UTC, c'est déjà demain à Paris.
        let sept = |now: &str| fenetre(Periode::Sept, instant(now));
        assert_eq!(
            sept("2026-12-12T22:59:59Z").1,
            instant("2026-12-12T23:00:00Z")
        );
        assert_eq!(
            sept("2026-12-12T23:00:00Z").1,
            instant("2026-12-13T23:00:00Z")
        );
        assert_eq!(
            sept("2026-12-12T23:30:00Z").1,
            instant("2026-12-13T23:00:00Z")
        );
        // L'été : 22 h UTC.
        assert_eq!(
            sept("2026-07-14T21:59:59Z").1,
            instant("2026-07-14T22:00:00Z")
        );
        assert_eq!(
            sept("2026-07-14T22:00:00Z").1,
            instant("2026-07-15T22:00:00Z")
        );
        // Le jour de 23 heures (28 mars 2027), dans la période.
        let (depuis, jusqua) = sept("2027-03-30T12:00:00Z");
        assert_eq!(depuis, instant("2027-03-23T23:00:00Z"));
        assert_eq!(jusqua - depuis, 7 * JOUR - 3_600);
    }

    /// Une vue sur 7 jours, avec une ligne par jour de Paris et des runs aux
    /// heures données ; rend, par jour, (tokens d'entrée de la ligne, runs).
    fn par_jour(now: &str, lignes_jour: &[i64], runs: &[&str]) -> Vec<(i64, i64, i64)> {
        let stats = Statistiques {
            historique: Historique {
                lignes: lignes_jour
                    .iter()
                    .map(|j| ligne(*j, "m", "c", "a", j / 3_600, 0, 0, 0))
                    .collect(),
                ..Default::default()
            },
            runs: runs
                .iter()
                .map(|r| run(instant(r), None, false, "c"))
                .collect(),
            runs_tronque: false,
        };
        construire(&stats, Periode::Sept, None, instant(now), &[])
            .jours
            .iter()
            .map(|j| (j.jour, j.tokens.entree, j.runs))
            .collect()
    }

    #[test]
    fn minuit_utc_n_est_pas_minuit_a_paris() {
        // 23 h 30 UTC le 12 décembre = 0 h 30 le 13 à Paris : le jour d'après.
        let jours = par_jour(
            "2026-12-13T12:00:00Z",
            &[],
            &[
                "2026-12-12T22:59:59Z",
                "2026-12-12T23:00:00Z",
                "2026-12-12T23:30:00Z",
                "2026-12-13T10:00:00Z",
            ],
        );
        let runs: Vec<i64> = jours.iter().map(|j| j.2).collect();
        assert_eq!(runs, [0, 0, 0, 0, 0, 1, 3]);
        assert_eq!(jours[6].0, instant("2026-12-12T23:00:00Z"));
        // En été, c'est 22 h UTC.
        let jours = par_jour(
            "2026-07-15T12:00:00Z",
            &[],
            &["2026-07-14T21:59:59Z", "2026-07-14T22:00:00Z"],
        );
        let runs: Vec<i64> = jours.iter().map(|j| j.2).collect();
        assert_eq!(runs, [0, 0, 0, 0, 0, 1, 1]);
    }

    #[test]
    fn les_jours_de_23_et_25_heures_gardent_leurs_runs_et_leurs_lignes() {
        // Fin d'heure d'été, le 25 octobre 2026 (25 heures).
        let jours_ligne = [
            instant("2026-10-24T22:00:00Z"), // le 25 à Paris
            instant("2026-10-25T23:00:00Z"), // le 26
        ];
        let jours = par_jour(
            "2026-10-27T12:00:00Z",
            &jours_ligne,
            &[
                "2026-10-24T21:59:59Z", // le 24
                "2026-10-24T22:00:00Z", // le 25, 0 h
                "2026-10-25T22:59:59Z", // le 25, 23 h 59 (heure d'hiver)
                "2026-10-25T23:00:00Z", // le 26, 0 h
            ],
        );
        let (starts, entree, runs): (Vec<i64>, Vec<i64>, Vec<i64>) = (
            jours.iter().map(|j| j.0).collect(),
            jours.iter().map(|j| j.1).collect(),
            jours.iter().map(|j| j.2).collect(),
        );
        assert_eq!(starts[5] - starts[4], 25 * 3_600); // du 25 au 26
        assert_eq!(runs, [0, 0, 0, 1, 2, 1, 0]);
        assert_eq!(entree.iter().filter(|e| **e > 0).count(), 2);
        assert!(entree[4] > 0 && entree[5] > 0, "{entree:?}");
        // Début d'heure d'été, le 28 mars 2027 (23 heures).
        let jours = par_jour(
            "2027-03-30T12:00:00Z",
            &[
                instant("2027-03-27T23:00:00Z"),
                instant("2027-03-28T22:00:00Z"),
            ],
            &[
                "2027-03-28T21:59:59Z", // le 28, 23 h 59
                "2027-03-28T22:00:00Z", // le 29, 0 h
                "2027-03-27T23:00:00Z", // le 28, 0 h
            ],
        );
        let starts: Vec<i64> = jours.iter().map(|j| j.0).collect();
        assert_eq!(starts[5] - starts[4], 23 * 3_600); // du 28 au 29
        let runs: Vec<i64> = jours.iter().map(|j| j.2).collect();
        assert_eq!(runs, [0, 0, 0, 0, 2, 1, 0]);
        let entree: Vec<i64> = jours.iter().map(|j| j.1).collect();
        assert!(entree[4] > 0 && entree[5] > 0, "{entree:?}");
    }

    #[test]
    fn un_service_ancien_donne_des_jours_utc_ranges_dans_le_jour_de_meme_date() {
        // Minuit UTC du 12 décembre : 1 h à Paris, le 12.
        let jours = par_jour(
            "2026-12-12T12:00:00Z",
            &[instant("2026-12-12T00:00:00Z")],
            &[],
        );
        assert_eq!(jours.len(), 7);
        assert!(jours[6].1 > 0, "{jours:?}");
        // Le premier jour d'une période n'est pas perdu non plus.
        let premier = instant("2026-12-06T00:00:00Z");
        let jours = par_jour("2026-12-12T12:00:00Z", &[premier], &[]);
        assert!(jours[0].1 > 0, "{jours:?}");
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
        let vue = construire(&stats, Periode::Sept, None, NOW, &[]);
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
        let hier = il_y_a(1);
        let tres_vieux = il_y_a(40);
        let stats = Statistiques {
            historique: Historique {
                lignes: vec![
                    ligne(tres_vieux, "opus", "perso", "a", 1_000, 1_000, 0, 0),
                    ligne(hier, "haiku", "perso", "explorateur", 10, 5, 100, 1_000),
                    ligne(aujourdhui, "sonnet", "école", "testeur", 20, 15, 200, 3_000),
                    ligne(aujourdhui, "sonnet", "perso", "testeur", 30, 25, 0, 0),
                    // Hors de la période (futur) : ignorée.
                    ligne(il_y_a(-1), "opus", "perso", "a", 9, 9, 9, 9),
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
        let vue = construire(&stats, Periode::Trente, None, NOW, &[]);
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
        assert_eq!(
            construire(&stats, Periode::Sept, None, NOW, &[])
                .cartes
                .runs,
            3
        );
        // Filtre par compte : les lignes et les runs de ce compte seulement.
        let ecole = construire(&stats, Periode::Trente, Some("école"), NOW, &[]);
        assert_eq!(ecole.cartes.runs, 1);
        assert_eq!(ecole.cartes.tokens.entree, 20);
        assert_eq!(noms(&ecole.groupes[1]), ["école"]);
        // Un compte inconnu n'a rien : la vue est vide, sans erreur.
        let inconnu = construire(&stats, Periode::Trente, Some("nulle-part"), NOW, &[]);
        assert!(inconnu.vide && inconnu.cartes.runs == 0);
        assert!(inconnu.groupes.iter().all(|g| g.lignes.is_empty()));
    }

    #[test]
    fn les_graduations_de_cout_restent_courtes() {
        assert_eq!(argent_axe(0), "0,00 $");
        assert_eq!(argent_axe(500_000), "0,50 $");
        assert_eq!(argent_axe(9_990_000), "9,99 $");
        assert_eq!(argent_axe(80_000_000), "80\u{a0}$");
        assert_eq!(argent_axe(1_234_000_000), "1\u{202f}234\u{a0}$");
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
        let vue = construire(&stats, Periode::Sept, None, NOW, &[]);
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
        let vue = construire(&stats, Periode::Sept, None, NOW, &[]);
        let t = vue.cartes.tokens;
        assert_eq!(
            (t.entree, t.sortie, t.cache_ecrit, t.cache_lu, t.reflexion),
            (0, 10, 0, 0, 0)
        );
        assert_eq!(t.taux_cache(), None);
    }

    // --- Prix estimés, avec une fausse table (les vrais prix : `prix::tests`) ---

    const fn t(e: f64, c5: f64, c1: f64, cl: f64, s: f64) -> crate::config::TarifMemoire {
        crate::config::TarifMemoire {
            entree: e,
            cache_5m: c5,
            cache_1h: c1,
            cache_lu: cl,
            sortie: s,
        }
    }

    const fn modele(prefixe: &'static str, prix: f64) -> TarifsModele {
        TarifsModele {
            prefixe,
            standard: t(prix, prix, prix, prix, prix),
            long: None,
            rapide: None,
        }
    }

    /// Chaque modèle coûte `n` $ le million de tokens, toutes catégories.
    const FAUSSE: &[TarifsModele] = &[
        modele("cher", 10.0),
        modele("moyen", 5.0),
        modele("pas-cher", 1.0),
        modele("m1", 1.0),
        modele("m2", 2.0),
        modele("m3", 3.0),
        modele("m4", 4.0),
        modele("m6", 6.0),
    ];

    /// Un million de tokens de sortie, rien d'autre.
    fn million(jour: i64, modele: &str, compte: &str) -> HistoriqueLigne {
        ligne(jour, modele, compte, "a", 0, 1_000_000, 0, 0)
    }

    fn stats(lignes: Vec<HistoriqueLigne>, runs: Vec<RunLeger>) -> Statistiques {
        Statistiques {
            historique: Historique {
                lignes,
                ..Default::default()
            },
            runs,
            runs_tronque: false,
        }
    }

    #[test]
    fn le_cout_suit_les_lignes_et_isole_ce_qui_n_a_pas_de_tarif() {
        let aujourdhui = minuit(NOW);
        let mut longue = million(il_y_a(1), "cher", "perso");
        longue.palier = "long".into();
        let s = stats(
            vec![
                million(aujourdhui, "cher", "perso"),
                million(aujourdhui, "pas-cher", "école"),
                // Sans tarif : 500 + 200 + 100 + 0 + 300 tokens, hors du coût.
                ligne(aujourdhui, "inconnu", "perso", "a", 500, 200, 100, 300),
                longue,
            ],
            vec![
                run(aujourdhui + 5, Some(10), false, "perso"),
                run(aujourdhui + 6, Some(10), false, "perso"),
                run(aujourdhui + 7, Some(10), false, "école"),
                run(aujourdhui + 8, Some(10), false, "école"),
            ],
        );
        let vue = construire(&s, Periode::Sept, None, NOW, FAUSSE);
        // 10 $ + 1 $ + 10 $ (le palier long est le standard : pas de tarif long).
        assert_eq!(vue.cartes.tokens.cout, 21_000_000);
        assert_eq!(vue.cartes.tokens.non_chiffres, 1_100);
        assert_eq!(vue.cartes.tokens.cout_court(), "21,00 $");
        assert_eq!(
            vue.cartes.tokens.cout_texte(),
            "21,00 $ + 1,1\u{a0}k sans tarif"
        );
        // 21 $ sur 4 runs : 5,25 $.
        assert_eq!(vue.cartes.cout_moyen_texte(), "5,25 $");
        // Par jour : hier 10 $, aujourd'hui 11 $ ; par modèle de la légende.
        let noms: Vec<_> = vue.legende_cout.iter().map(|m| m.nom.as_str()).collect();
        assert_eq!(noms, ["cher", "pas-cher"]);
        assert_eq!(vue.jours[5].couts, [10_000_000, 0]);
        assert_eq!(vue.jours[6].couts, [10_000_000, 1_000_000]);
        assert_eq!(vue.jours[6].tokens.cout, 11_000_000);
        assert!(
            vue.histo_cout.label.contains("21,00 $"),
            "{}",
            vue.histo_cout.label
        );
        assert!(vue.histo_cout.label.contains("pic le"));
        verifier(&vue.histo_cout);
        assert!(vue.histo_cout.colonnes[6].titre.contains("cher 10,00 $"));
        // Les répartitions portent le coût : par modèle, par compte.
        let cout = |g: &Groupes, nom: &str| g.lignes.iter().find(|l| l.nom == nom).unwrap().tokens;
        assert_eq!(cout(&vue.groupes[0], "cher").cout, 20_000_000);
        assert_eq!(cout(&vue.groupes[0], "inconnu").cout_texte(), "sans tarif");
        assert_eq!(cout(&vue.groupes[0], "inconnu").cout_court(), "–");
        assert_eq!(cout(&vue.groupes[1], "perso").cout, 20_000_000);
        assert_eq!(cout(&vue.groupes[1], "école").cout, 1_000_000);
        let barre = &vue.groupes[1].barres.lignes[0];
        assert!(barre.valeur.ends_with("20,00 $"), "{}", barre.valeur);
        assert!(
            barre
                .titre
                .contains("coût estimé 20,00 $ + 1,1\u{a0}k sans tarif")
        );
        // La somme des groupes est le total (même modèle de calcul partout).
        for g in &vue.groupes {
            let somme: i64 = g.lignes.iter().map(|l| l.tokens.cout).sum();
            assert_eq!(somme, vue.cartes.tokens.cout, "{}", g.titre);
        }
    }

    #[test]
    fn la_conversation_principale_compte_dans_les_tokens_pas_dans_les_runs() {
        let aujourdhui = minuit(NOW);
        let principal = ligne(aujourdhui, "cher", "perso", "principal", 0, 1_000_000, 0, 0);
        let s = stats(
            vec![
                million(aujourdhui, "cher", "perso"), // un sous-agent : 10 $
                principal,                            // la conversation principale : 10 $
            ],
            vec![run(aujourdhui + 5, Some(10), false, "perso")],
        );
        let vue = construire(&s, Periode::Sept, None, NOW, FAUSSE);
        // Les tokens et le coût comptent les deux ; runs, échecs et durée, le seul sous-agent.
        assert_eq!(vue.cartes.tokens.cout, 20_000_000);
        assert_eq!(vue.cartes.tokens.sortie, 2_000_000);
        assert_eq!(vue.cartes.runs, 1);
        assert_eq!(vue.cartes.echecs, 0);
        assert_eq!(vue.cartes.duree_mediane, Some(10));
        // Le coût moyen par run ne divise pas le coût de la conversation principale.
        assert_eq!(vue.cartes.cout_moyen_texte(), "10,00 $");
        // La répartition par agent montre « principal » à part.
        let agents = &vue.groupes[2];
        assert!(agents.lignes.iter().any(|l| l.nom == "principal"));
        // Rien d'autre que la conversation principale : pas de run, coût moyen « – ».
        let seul = stats(
            vec![ligne(
                aujourdhui,
                "cher",
                "perso",
                "principal",
                0,
                1_000_000,
                0,
                0,
            )],
            vec![],
        );
        let vue = construire(&seul, Periode::Sept, None, NOW, FAUSSE);
        assert!(!vue.vide);
        assert_eq!(vue.cartes.cout_moyen_texte(), "–");
    }

    #[test]
    fn sans_aucun_tarif_le_cout_est_un_tiret() {
        let s = stats(vec![million(minuit(NOW), "inconnu", "a")], vec![]);
        let vue = construire(&s, Periode::Sept, None, NOW, FAUSSE);
        assert_eq!(vue.cartes.tokens.cout_court(), "–");
        assert_eq!(vue.cartes.tokens.non_chiffres, 1_000_000);
        assert_eq!(vue.cartes.cout_moyen_texte(), "–");
        assert!(vue.legende_cout.is_empty());
        assert!(vue.chers.is_empty());
        assert!(vue.histo_cout.label.contains("aucun coût"));
        verifier(&vue.histo_cout);
        // Sans table du tout, comme les tests plus haut : tout est sans tarif.
        let sans = construire(&s, Periode::Sept, None, NOW, &[]);
        assert_eq!(sans.cartes.tokens.cout, 0);
    }

    #[test]
    fn la_legende_garde_quatre_modeles_et_range_le_reste_dans_autres() {
        let aujourdhui = minuit(NOW);
        // Six modèles de 1 à 6 $ : les quatre plus chers, puis « Autres ».
        let lignes = ["m1", "m2", "m3", "m4", "cher", "m6"]
            .iter()
            .map(|m| million(aujourdhui, m, "a"))
            .collect();
        let vue = construire(&stats(lignes, vec![]), Periode::Sept, None, NOW, FAUSSE);
        let noms: Vec<_> = vue.legende_cout.iter().map(|m| m.nom.as_str()).collect();
        assert_eq!(noms, ["cher", "m6", "m4", "m3", "Autres"]);
        let classes: Vec<_> = vue.legende_cout.iter().map(|m| m.classe).collect();
        assert_eq!(classes, CLASSES_MODELES);
        // m1 + m2 = 3 $ dans « Autres », et la somme du jour est le total.
        let jour = vue.jours.last().unwrap();
        assert_eq!(
            jour.couts,
            [10_000_000, 6_000_000, 4_000_000, 3_000_000, 3_000_000]
        );
        assert_eq!(jour.couts.iter().sum::<i64>(), vue.cartes.tokens.cout);
        verifier(&vue.histo_cout);
        assert_eq!(vue.histo_cout.colonnes.last().unwrap().segments.len(), 5);
    }

    #[test]
    fn les_dix_runs_les_plus_chers() {
        let aujourdhui = minuit(NOW);
        let avec = |i: i64, modele: &str, sortie: i64, compte: &str| RunLeger {
            id: format!("2026-12-12/{i:06}-a"),
            titre: format!("Run {i}"),
            agent: "testeur".into(),
            modele: modele.into(),
            usage: Some(UsageTotaux {
                messages: 1,
                sortie,
                ..Default::default()
            }),
            debut: aujourdhui + i,
            compte: compte.into(),
            ..Default::default()
        };
        // 12 runs à « cher » : de 1 à 12 millions de tokens de sortie.
        let mut runs: Vec<RunLeger> = (1..=12)
            .map(|i| avec(i, "cher", i * 1_000_000, "a"))
            .collect();
        runs.push(avec(20, "inconnu", 900_000_000, "a")); // sans tarif
        runs.push(avec(21, "cher", 0, "a")); // à zéro
        let mut sans_usage = avec(22, "cher", 1, "a");
        sans_usage.usage = None;
        runs.push(sans_usage);
        runs.push(avec(23, "cher", 99_000_000, "b")); // l'autre compte
        let mut vieux = avec(24, "cher", 99_000_000, "a");
        vieux.debut = il_y_a(40); // hors de la période
        runs.push(vieux);
        runs.push(RunLeger {
            titre: format!("<b>{}</b>", "x".repeat(200)),
            ..avec(25, "cher", 12_000_000, "a")
        });

        let s = stats(vec![], runs);
        let vue = construire(&s, Periode::Sept, Some("a"), NOW, FAUSSE);
        // Rien dans les lignes de l'API, mais les runs sont chiffrés.
        assert_eq!(vue.chers.len(), CHERS_MAX);
        // Run 25 et run 12 coûtent 120 $ : à égalité, le plus récent d'abord.
        assert_eq!(vue.chers[0].cout, "120,00 $");
        assert_eq!(
            vue.chers[0].href,
            super::super::pages::run_href("2026-12-12/000025-a")
        );
        let couts: Vec<&str> = vue.chers.iter().map(|r| r.cout.as_str()).collect();
        assert_eq!(
            couts,
            [
                "120,00 $", "120,00 $", "110,00 $", "100,00 $", "90,00 $", "80,00 $", "70,00 $",
                "60,00 $", "50,00 $", "40,00 $"
            ]
        );
        // Texte long : coupé ; le HTML reste du texte (l'échappement est celui d'askama).
        assert!(vue.chers[0].titre.chars().count() <= TITRE_MAX);
        assert!(vue.chers[0].titre.ends_with('…'));
        assert_eq!(vue.chers[2].titre, "Run 11");
        assert!(
            vue.chers
                .iter()
                .all(|r| r.compte == "a" && r.modele == "cher")
        );
        // Titre vide : l'identifiant.
        let mut sans_titre = avec(30, "cher", 1_000_000, "a");
        sans_titre.titre = "  ".into();
        let vue = construire(
            &stats(vec![], vec![sans_titre]),
            Periode::Sept,
            None,
            NOW,
            FAUSSE,
        );
        assert_eq!(vue.chers[0].titre, "2026-12-12/000030-a");
    }

    #[test]
    fn le_cout_d_un_run_a_plusieurs_modeles_est_exact_et_le_repli_sert_sans_detail() {
        use crate::config::TARIFS_MEMOIRE;
        let million = |entree: i64, sortie: i64| UsageTotaux {
            messages: 1,
            entree,
            sortie,
            ..Default::default()
        };
        let m = 1_000_000;
        let detail = vec![
            UsageModele {
                modele: "claude-opus-5-5".into(),
                palier: "standard".into(),
                usage: million(m, m),
            },
            UsageModele {
                modele: "claude-haiku-5-5".into(),
                palier: "long".into(),
                usage: million(m, m),
            },
        ];
        let totaux = million(2 * m, 2 * m);
        let run = |id: &str, usage_modeles: Vec<UsageModele>| RunLeger {
            id: format!("2026-12-12/{id}-a"),
            titre: id.into(),
            modele: "claude-opus-5-5".into(),
            usage: Some(totaux),
            usage_modeles,
            debut: minuit(NOW) + 10,
            compte: "a".into(),
            ..Default::default()
        };
        // Opus 5.5 : 4 $ + 20 $ ; Haiku 5.5 au palier long : 0,5 $ + 2,5 $.
        // Au modèle du run (Opus), les mêmes totaux auraient coûté 48 $.
        let s = stats(vec![], vec![run("exact", detail), run("ancien", vec![])]);
        let vue = construire(&s, Periode::Sept, None, NOW, TARIFS_MEMOIRE);
        let couts: Vec<(&str, &str)> = vue
            .chers
            .iter()
            .map(|r| (r.titre.as_str(), r.cout.as_str()))
            .collect();
        assert_eq!(couts, [("ancien", "48,00 $"), ("exact", "27,00 $")]);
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
        let h = histogramme(&points, &CLASSES_TOKENS, String::new(), compact);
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
        verifier(&histogramme(&[], &CLASSES_TOKENS, String::new(), compact));
        verifier(&histogramme(
            &[point("a", &[0, 0, 0])],
            &CLASSES_TOKENS,
            String::new(),
            compact,
        ));
        // Des valeurs énormes ne débordent pas.
        let enorme = i64::MAX / 4;
        verifier(&histogramme(
            &[point("a", &[enorme, 0, 0])],
            &CLASSES_TOKENS,
            String::new(),
            compact,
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
        let lignes = (0..90)
            .map(|i| ligne(il_y_a(i), "m", "c", "a", 1_000 + i, 500, 2_000, 9_000))
            .collect();
        let stats = Statistiques {
            historique: Historique {
                lignes,
                ..Default::default()
            },
            ..Default::default()
        };
        for periode in Periode::TOUTES {
            let vue = construire(&stats, periode, None, NOW, &[]);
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
        let sept = construire(&stats, Periode::Sept, None, NOW, &[]);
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

    fn releve(compte: &str, fenetre: &str, p: f64, resets_at: i64, releve_at: i64) -> Releve {
        Releve {
            compte: compte.into(),
            fenetre: fenetre.into(),
            pourcentage: p,
            resets_at,
            releve_at,
        }
    }

    #[test]
    fn courbes_quota_geometrie_morceaux_et_tableau() {
        let depuis = instant("2026-12-01T00:00:00Z");
        let jusqua = depuis + 10 * JOUR;
        let fin1 = depuis + 5 * 3_600;
        let fin2 = fin1 + FENETRE_5H_SECS;
        let points = vec![
            releve("a", FENETRE_5H, 0.0, fin1, depuis),
            releve("a", FENETRE_5H, 100.0, fin1, depuis + 5 * JOUR),
            // Nouvelle fenêtre : la courbe ne relie pas les deux.
            releve("a", FENETRE_5H, 40.0, fin2, jusqua - 1),
            releve("a", FENETRE_5H, 60.0, fin2, jusqua - 1),
            // Un seul relevé : un rond, pas de ligne.
            releve("b", FENETRE_7J, 50.0, jusqua, depuis + JOUR),
        ];
        let c = courbes_quota(&points, depuis, jusqua, None);
        assert_eq!(c.len(), 2);
        let a = &c[0];
        assert_eq!(a.compte, "a");
        let base = MARGE_HAUT + TRACE;
        assert_eq!(a.morceaux.len(), 2);
        let (x0, x1) = (MARGE_G, MARGE_G + (LARGEUR - MARGE_G - MARGE_D) / 2);
        assert!(
            a.morceaux[0]
                .points
                .starts_with(&format!("{x0},{base} {x1},{MARGE_HAUT}")),
            "{}",
            a.morceaux[0].points
        );
        // Tout reste dans la zone de tracé.
        for m in &a.morceaux {
            for xy in m.points.split(' ') {
                let (x, y) = xy.split_once(',').unwrap();
                let (x, y): (i64, i64) = (x.parse().unwrap(), y.parse().unwrap());
                assert!((MARGE_G..=LARGEUR - MARGE_D).contains(&x), "{xy}");
                assert!((MARGE_HAUT..=base).contains(&y), "{xy}");
            }
        }
        // Tableau : plus haut pourcentage du jour.
        assert_eq!(a.jours.len(), 3);
        assert_eq!((a.jours[0].cinq, a.jours[0].sept), (Some(0), None));
        assert_eq!(a.jours[1].cinq, Some(100));
        assert_eq!(a.jours[2].cinq, Some(60));
        let b = &c[1];
        assert!(b.morceaux.is_empty());
        assert_eq!(b.ronds.len(), 1);
        assert_eq!(b.jours[0].sept, Some(50));
        // Un compte demandé seul ; une période sans point : rien.
        assert_eq!(courbes_quota(&points, depuis, jusqua, Some("b")).len(), 1);
        assert!(courbes_quota(&[], depuis, jusqua, None).is_empty());
    }
}
