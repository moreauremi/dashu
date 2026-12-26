//! Ce qui a changé dans un agenda reçu par lien : à chaque relecture, les dates
//! d'avant sont comparées à celles du flux ([`comparer`]), et ce qui a bougé est
//! noté ([`noter`]) puis montré à qui voit cet agenda ([`a_montrer`]).
//!
//! Une fausse annulation ferait rater un cours : dans le doute, rien n'est
//! annoncé. « Annulé » n'est écrit que si le flux le dit (`STATUS:CANCELLED`).
//! Une date qui manque n'est annoncée qu'après deux lectures, et par « N'est
//! plus dans l'agenda », ce qui est vrai de toute façon.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::time::{Duration, Instant};

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::{Html, IntoResponse, Response};
use chrono::{Days, NaiveDate};
use serde::Deserialize;
use sqlx::{SqliteConnection, SqlitePool};

use super::ical::{self, Flux, ParsedEvent};
use crate::AppState;
use crate::auth::session::Ctx;
use crate::dashboard::jour::moment::nom;
use crate::time;
use crate::web::{self, AppError, AppResult};

/// raccourci : noter ce qui a changé et le montrer. Éteint tant qu'aucun vrai
/// flux d'école n'a été essayé (une fausse annulation ferait rater un cours). À
/// allumer sur décision de Rémi ; compare aussi, quoi que dise
/// [`COMPARER_AGENDAS`]. Les essais l'allument par `Config::changements`, qui en
/// vient.
pub const AFFICHER_CHANGEMENTS: bool = false;
/// Comparer sans rien montrer ni garder : des nombres dans le journal
/// ([`compter`]). Allumé sur décision de Rémi, le 26 décembre 2026.
pub const COMPARER_AGENDAS: bool = true;

/// Ce qu'une lecture fait de la comparaison avec la précédente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comparaison {
    Eteinte,
    /// Des nombres dans le journal, rien en base ([`compter`]).
    Compter,
    /// Les changements, en base, pour les montrer ([`noter`]).
    Noter,
}

impl Comparaison {
    pub fn de(afficher: bool) -> Self {
        if afficher {
            Self::Noter
        } else if COMPARER_AGENDAS {
            Self::Compter
        } else {
            Self::Eteinte
        }
    }
}

/// Entre la lecture où une date manque et celle qui le confirme, au moins.
const CONFIRMATION: i64 = 30 * 60;
/// Entre deux morceaux d'un même cours, au plus : la pause.
const PAUSE: i64 = 30 * 60;
/// Au-delà, un flux n'est pas comparé : la comparaison (sans coût au carré)
/// tourne pendant que la base est verrouillée en écriture.
pub const MAX_DATES: usize = 10_000;
/// Au plus, pour chaque étape de la comparaison qui ne fait que compter : au-delà,
/// on s'en passe.
const PATIENCE: Duration = Duration::from_secs(2);
/// Changements notés par lecture, et gardés par agenda, les plus proches d'abord.
const MAX_GARDES: usize = 500;
/// Au-delà, et si c'est plus d'un tiers des dates à venir, un seul changement
/// (`beaucoup`) : une liste de cent lignes ne se lit pas.
const BEAUCOUP: usize = 10;
/// Jours montrés après aujourd'hui.
const JOURS_MONTRES: u64 = 7;

// ------------------------------------------------------------ La comparaison

/// Ce qu'est devenue une date d'avant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort<'a> {
    /// Toujours là, ou rien d'assez sûr pour en parler.
    Retrouvee,
    Changee(&'a ParsedEvent),
    /// Le flux la dit annulée.
    Annulee,
    /// Elle manque, dans une période que le flux couvre toujours.
    Disparue,
}

/// Sans les majuscules ni les espaces en trop.
fn normaliser(texte: &str) -> String {
    texte
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Les salles d'un lieu, rangées : Hyperplanning ne garde pas leur ordre d'une
/// lecture à l'autre.
fn salles(lieu: &str) -> String {
    let mut salles: Vec<_> = lieu
        .split(',')
        .map(normaliser)
        .filter(|s| !s.is_empty())
        .collect();
    salles.sort_unstable();
    salles.join(", ")
}

/// « Cours annulé : Maths » : Pronote et Hyperplanning laissent un cours annulé à
/// sa place, sans `STATUS`. Rend son titre d'avant, « Maths ».
fn barre(e: &ParsedEvent) -> Option<&str> {
    const MARQUE: &str = "cours annulé";
    let (marque, titre) = e.title.split_at_checked(MARQUE.len())?;
    (marque.to_lowercase() == MARQUE)
        .then(|| titre.trim_start_matches(|c: char| c == ':' || c.is_whitespace()))
}

fn sujet(e: &ParsedEvent) -> String {
    normaliser(ical::subject(&e.title))
}

fn jour(e: &ParsedEvent) -> NaiveDate {
    time::paris_date(e.starts_at)
}

/// Ce qu'une personne lit d'une date, à la minute : deux dates égales là-dessus
/// sont la même, quel que soit leur `uid`.
fn identite(e: &ParsedEvent) -> (String, String, i64, i64) {
    (
        normaliser(&e.title),
        salles(&e.location),
        e.starts_at.div_euclid(60),
        e.ends_at.div_euclid(60),
    )
}

/// L'`uid` du flux et l'instant prévu à l'origine. La première occurrence d'une
/// série n'a pas de `#instant` (voir [`ParsedEvent::uid`]) : c'est son début.
fn origine(e: &ParsedEvent) -> (&str, i64) {
    e.uid
        .rsplit_once('#')
        .and_then(|(uid, prevu)| Some((uid, prevu.parse::<i64>().ok()?)))
        .unwrap_or((e.uid.as_str(), e.starts_at))
}

/// Un morceau d'un sujet, un jour donné ; les morceaux sont rangés par début.
struct Plage {
    debut: i64,
    /// La fin la plus tardive jusqu'à ce morceau compris.
    fin: i64,
    /// Où s'arrête la suite de morceaux que seules des pauses séparent.
    bout: i64,
}

struct Plages(HashMap<(String, NaiveDate), Vec<Plage>>);

impl Plages {
    fn de<'a>(dates: impl IntoIterator<Item = &'a ParsedEvent>) -> Self {
        let mut jours: HashMap<_, Vec<(i64, i64)>> = HashMap::new();
        for e in dates.into_iter().filter(|e| !e.all_day) {
            let heures = jours.entry((sujet(e), jour(e))).or_default();
            heures.push((e.starts_at, e.ends_at));
        }
        let plages = |mut heures: Vec<(i64, i64)>| {
            heures.sort_unstable();
            let mut fin = i64::MIN;
            let mut plages: Vec<Plage> = heures
                .into_iter()
                .map(|(debut, f)| {
                    fin = fin.max(f);
                    Plage {
                        debut,
                        fin,
                        bout: fin,
                    }
                })
                .collect();
            for n in (1..plages.len()).rev() {
                if plages[n].debut <= plages[n - 1].fin + PAUSE {
                    plages[n - 1].bout = plages[n].bout;
                }
            }
            plages
        };
        Self(jours.into_iter().map(|(cle, h)| (cle, plages(h))).collect())
    }

    /// Le dernier morceau du même sujet, ce jour-là, commencé à `limite` ou avant.
    fn jusqu_a(&self, e: &ParsedEvent, limite: i64) -> Option<&Plage> {
        let plages = self.0.get(&(sujet(e), jour(e)))?;
        plages[..plages.partition_point(|p| p.debut <= limite)].last()
    }

    /// Le même sujet a lieu pendant cette date, au moins en partie.
    fn touche(&self, e: &ParsedEvent) -> bool {
        self.jusqu_a(e, e.ends_at - 1)
            .is_some_and(|p| p.fin > e.starts_at)
    }

    /// Le même sujet occupe toute cette date, pauses comprises.
    fn couvre(&self, e: &ParsedEvent) -> bool {
        self.jusqu_a(e, e.starts_at)
            .is_some_and(|p| p.fin > e.starts_at && p.bout >= e.ends_at)
    }
}

/// Un cours coupé en deux par une pause, ou ses morceaux réunis : l'heure n'a
/// pas bougé, l'annoncer ferait partir trop tôt.
fn meme_cours_decoupe(avant: &Plages, apres: &Plages, x: &ParsedEvent, y: &ParsedEvent) -> bool {
    normaliser(&x.title) == normaliser(&y.title)
        && salles(&x.location) == salles(&y.location)
        && apres.couvre(x)
        && avant.couvre(y)
}

/// Ce qui n'a pas encore trouvé son double, des deux côtés.
struct Restes<'x, 'y> {
    avant: Vec<(usize, &'x ParsedEvent)>,
    apres: Vec<&'y ParsedEvent>,
    paires: Vec<(usize, &'x ParsedEvent, &'y ParsedEvent)>,
}

impl Restes<'_, '_> {
    /// Réunit deux dates de même clé, si elles sont seules à l'avoir des deux
    /// côtés et que `sur` l'accepte.
    fn apparier<K: Eq + Hash>(
        &mut self,
        cle: impl Fn(&ParsedEvent) -> Option<K>,
        sur: impl Fn(&ParsedEvent, &ParsedEvent) -> bool,
    ) {
        let mut groupes: HashMap<K, (Vec<usize>, Vec<usize>)> = HashMap::new();
        for (n, (_, x)) in self.avant.iter().enumerate() {
            if let Some(cle) = cle(x) {
                groupes.entry(cle).or_default().0.push(n);
            }
        }
        for (n, y) in self.apres.iter().enumerate() {
            if let Some(cle) = cle(y) {
                groupes.entry(cle).or_default().1.push(n);
            }
        }
        let (mut pris_avant, mut pris_apres) = (HashSet::new(), HashSet::new());
        for (xs, ys) in groupes.into_values() {
            if let ([x], [y]) = (xs.as_slice(), ys.as_slice()) {
                let ((n, avant), apres) = (self.avant[*x], self.apres[*y]);
                if sur(avant, apres) {
                    self.paires.push((n, avant, apres));
                    pris_avant.insert(*x);
                    pris_apres.insert(*y);
                }
            }
        }
        retirer(&mut self.avant, &pris_avant);
        retirer(&mut self.apres, &pris_apres);
    }
}

fn retirer<T>(liste: &mut Vec<T>, rangs: &HashSet<usize>) {
    let mut rang = 0;
    liste.retain(|_| {
        rang += 1;
        !rangs.contains(&(rang - 1))
    });
}

/// Compare les dates d'avant au flux. `avant` : le cache de la dernière lecture ;
/// `parties` : celles qui en sont sorties et qu'on suit encore (voir [`noter`]).
/// Rend le rang de chaque date dans `avant` puis `parties`, et son sort ; une
/// date absente du résultat est passée, ou la lecture ne permet pas d'en juger.
/// Vrai avec elles : trop de dates manquent d'un coup, leur disparition est tue.
/// `None` : trop de dates, rien n'est comparé.
pub fn comparer<'a>(
    avant: &[ParsedEvent],
    parties: &[ParsedEvent],
    flux: &'a Flux,
    now: i64,
) -> Option<(Vec<(usize, Sort<'a>)>, bool)> {
    let lues = &flux.events;
    if avant.len() + parties.len() > MAX_DATES || lues.len() > MAX_DATES {
        return None;
    }
    let (barrees, apres): (Vec<&ParsedEvent>, Vec<&ParsedEvent>) =
        lues.iter().partition(|e| barre(e).is_some());

    // 1. Ce qui est identique, quel que soit l'`uid`. Au passage : les `uid`
    // tiennent-ils d'une lecture à l'autre, ou sont-ils refaits ?
    let mut presentes: HashMap<_, HashSet<&str>> = HashMap::new();
    for e in lues {
        presentes.entry(identite(e)).or_default().insert(&e.uid);
    }
    let mut sorts = Vec::new();
    let (mut tenus, mut refaits) = (0, 0);
    // La même date deux fois dans une liste n'en fait qu'une.
    let mut deja = HashSet::new();
    let mut restes = Restes {
        avant: Vec::new(),
        apres: Vec::new(),
        paires: Vec::new(),
    };
    for (n, e) in avant.iter().chain(parties).enumerate() {
        let identite = identite(e);
        if let Some(uids) = presentes.get(&identite) {
            if !e.uid.is_empty() && uids.contains(e.uid.as_str()) {
                tenus += 1;
            } else {
                refaits += 1;
            }
            sorts.push((n, Sort::Retrouvee));
            deja.insert(identite);
        } else if e.ends_at > now && deja.insert(identite) {
            restes.avant.push((n, e));
        }
    }
    let uid_fiables = tenus >= refaits;
    let minuit = time::day_start(time::paris_date(now));
    for &e in &apres {
        if e.ends_at > minuit && deja.insert(identite(e)) {
            restes.apres.push(e);
        }
    }

    // 2. Ce que le flux dit annulé.
    let mut comptes: HashMap<&str, (usize, usize)> = HashMap::new();
    for e in avant.iter().chain(parties) {
        comptes.entry(&e.uid).or_default().0 += 1;
    }
    for e in lues {
        comptes.entry(&e.uid).or_default().1 += 1;
    }
    let encore_la: HashSet<&str> = apres.iter().map(|&e| origine(e).0).collect();
    let annules = || flux.annules.iter().chain(barrees.iter().copied());
    let annules_titre: HashSet<(String, i64)> = annules()
        .map(|e| (normaliser(barre(e).unwrap_or(&e.title)), e.starts_at))
        .collect();
    let annules_origine: HashSet<(&str, i64)> = annules().map(origine).collect();
    // L'événement entier (toutes ses occurrences), s'il n'en reste aucune.
    let annules_entiers: HashSet<&str> = annules()
        .map(|e| e.uid.as_str())
        .filter(|uid| !encore_la.contains(uid))
        .collect();
    let annulee = |e: &ParsedEvent| {
        annules_titre.contains(&(normaliser(&e.title), e.starts_at))
            || (uid_fiables
                && !e.uid.is_empty()
                && (annules_origine.contains(&origine(e))
                    || annules_entiers.contains(origine(e).0)))
    };

    // 3. Les paires, de la plus sûre à la moins sûre.
    let meme_sujet_ou_jour =
        |x: &ParsedEvent, y: &ParsedEvent| sujet(x) == sujet(y) || jour(x) == jour(y);
    let meme_serie =
        |x: &ParsedEvent, y: &ParsedEvent| !x.uid.is_empty() && origine(x).0 == origine(y).0;
    let meme_titre =
        |x: &ParsedEvent, y: &ParsedEvent| normaliser(&x.title) == normaliser(&y.title);
    // Un cours annulé rétabli, même si un remplaçant occupait son heure.
    restes.apparier(
        |e| {
            let titre = barre(e).unwrap_or(&e.title);
            Some((normaliser(titre), e.starts_at.div_euclid(60)))
        },
        |x, _| barre(x).is_some(),
    );
    // Même sujet, même début : ce que la personne lit à cette heure-là.
    restes.apparier(
        |e| Some((sujet(e), e.starts_at.div_euclid(60))),
        |_, _| true,
    );
    if uid_fiables {
        // Un `uid` seul des deux côtés, dans les listes entières ; il peut avoir
        // été redonné à un autre cours, d'où le sujet ou le jour en commun.
        restes.apparier(
            |e| {
                (!e.uid.is_empty() && matches!(comptes[e.uid.as_str()], (0 | 1, 0 | 1)))
                    .then(|| e.uid.clone())
            },
            meme_sujet_ou_jour,
        );
        // La première occurrence d'une série, remplacée par une exception.
        restes.apparier(
            |e| {
                let (uid, prevu) = origine(e);
                (!uid.is_empty()).then(|| (uid.to_string(), prevu))
            },
            meme_sujet_ou_jour,
        );
    }
    // Même sujet, même jour. Avec des `uid` fiables, deux dates sans lien
    // (« Réunion - A » et « Réunion - B ») ne sont pas la même.
    restes.apparier(
        |e| Some((sujet(e), jour(e))),
        |x, y| !uid_fiables || meme_serie(x, y) || meme_titre(x, y) || annulee(x),
    );
    // Même sujet, même semaine : un cours passé du lundi au jeudi.
    restes.apparier(
        |e| Some((sujet(e), time::monday_of(jour(e)))),
        |x, y| meme_serie(x, y) || meme_titre(x, y) || annulee(x),
    );
    // Un autre titre à la même place, quand l'`uid` ne dit rien.
    if !uid_fiables {
        restes.apparier(
            |e| Some((e.starts_at.div_euclid(60), e.ends_at.div_euclid(60))),
            |_, _| true,
        );
    }

    let (heures_avant, heures_apres) = (Plages::de(avant), Plages::de(apres.iter().copied()));
    for (n, x, y) in restes.paires {
        let sort = if meme_cours_decoupe(&heures_avant, &heures_apres, x, y) {
            Sort::Retrouvee
        } else {
            Sort::Changee(y)
        };
        sorts.push((n, sort));
    }

    // 4. Ce qui reste d'avant : annulé, ou absent du flux.
    let nouvelles: HashSet<_> = restes.apres.iter().map(|e| (sujet(e), jour(e))).collect();
    // La période couverte par le flux. Une date avant sa première ou après sa
    // dernière est peut-être seulement hors de ce qu'il exporte ; une journée
    // entière isolée (des vacances) ne prouve rien pour un cours.
    let bornes = |journees: bool| {
        let debuts = || {
            lues.iter()
                .filter(|e| journees || !e.all_day)
                .map(|e| e.starts_at)
        };
        Some(debuts().min()?..=debuts().max()?)
    };
    let (toutes, a_heure_fixe) = (bornes(true), bornes(false));
    let couvre = |e: &ParsedEvent| {
        let bornes = if e.all_day { &toutes } else { &a_heure_fixe };
        bornes.as_ref().is_some_and(|b| b.contains(&e.starts_at))
    };
    let mut disparues = Vec::new();
    for (n, x) in restes.avant {
        if barre(x).is_some() {
            // Déjà annulée : qu'elle quitte l'agenda n'apprend rien.
            sorts.push((n, Sort::Retrouvee));
        } else if nouvelles.contains(&(sujet(x), jour(x))) || heures_apres.touche(x) {
            // Plusieurs candidates le même jour : laquelle est-ce ? Ou le sujet a
            // toujours lieu à cette heure (un remplaçant, un autre groupe) : même
            // si le flux annule celle-ci, « Annulé » ferait rater l'autre.
            sorts.push((n, Sort::Retrouvee));
        } else if annulee(x) {
            sorts.push((n, Sort::Annulee));
        } else if uid_fiables && !x.uid.is_empty() && comptes[x.uid.as_str()].1 > 0 {
            // Son `uid` est encore dans le flux, sous une forme inconnue.
            sorts.push((n, Sort::Retrouvee));
        } else if flux.complet && x.starts_at > now && couvre(x) {
            disparues.push(n);
        }
    }
    // Plus d'une à la fois, et plus d'un tiers de ce qui est à venir : c'est
    // plutôt le flux qui est mal arrivé.
    let a_venir = avant.iter().filter(|e| e.ends_at > now).count();
    let d_un_coup = disparues.iter().filter(|&&n| n < avant.len()).count();
    let massif = d_un_coup > (a_venir / 3).max(1);
    if !massif {
        sorts.extend(disparues.into_iter().map(|n| (n, Sort::Disparue)));
    }
    sorts.sort_unstable_by_key(|(n, _)| *n);
    Some((sorts, massif))
}

// --------------------------------------------------------------- Le rangement

/// Une date sortie de l'agenda, qu'on suit jusqu'à ce qu'elle soit passée : elle
/// peut revenir, ou manquer une deuxième fois.
#[derive(sqlx::FromRow)]
struct Partie {
    id: i64,
    etat: String,
    lu_avant: i64,
    lu_a: i64,
}

/// Ce qu'une lecture a changé, en nombres : la ligne du journal. Jamais un titre,
/// un lieu, un compte ni une adresse.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Bilan {
    pub dates: usize,
    /// Un changement peut compter dans plusieurs des quatre suivants.
    pub jours: usize,
    pub heures: usize,
    pub lieux: usize,
    pub titres: usize,
    pub annulees: usize,
    /// Manquent pour la première fois : pas encore annoncées.
    pub disparues: usize,
    /// Trop de dates manquent d'un coup : `disparues` ne les compte pas.
    pub massif: bool,
    /// Comparer ; avec [`noter`], lire et écrire en base aussi.
    pub duree_ms: u64,
}

impl Bilan {
    pub fn journal(&self) {
        tracing::info!(
            dates = self.dates,
            jours = self.jours,
            heures = self.heures,
            lieux = self.lieux,
            titres = self.titres,
            annulees = self.annulees,
            disparues = self.disparues,
            massif = self.massif,
            duree_ms = self.duree_ms,
            "agenda comparé"
        );
    }

    fn compter(&mut self, etat: &str, x: &ParsedEvent, apres: Option<&ParsedEvent>) {
        match (etat, apres) {
            ("annule", _) => self.annulees += 1,
            // Déjà comptée dans `disparues`, à une lecture d'avant.
            ("absent", _) => {}
            (_, None) => self.disparues += 1,
            (_, Some(y)) => {
                let (a, b) = (identite(x), identite(y));
                let meme_jour = jour(x) == jour(y);
                self.jours += usize::from(!meme_jour);
                self.heures += usize::from(meme_jour && (a.2, a.3) != (b.2, b.3));
                self.lieux += usize::from(a.1 != b.1);
                self.titres += usize::from(a.0 != b.0);
            }
        }
    }
}

/// Efface les changements des dates passées, pour tous les agendas : ceux qui ne
/// répondent plus aussi. Une fois par passage de la synchro.
pub async fn menage(db: &SqlitePool, now: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM calendar_changes WHERE max(avant_ends_at, COALESCE(ends_at, 0)) <= ?")
        .bind(now)
        .execute(db)
        .await?;
    Ok(())
}

/// La dernière lecture rangée : son instant et ses dates, une de plus que
/// [`MAX_DATES`] au plus (elle ne sera pas comparée). `None` : aucune encore.
async fn derniere_lecture(
    db: &mut SqliteConnection,
    source: i64,
) -> sqlx::Result<Option<(i64, Vec<ParsedEvent>)>> {
    let derniere: Option<i64> =
        sqlx::query_scalar("SELECT last_fetched_at FROM calendar_sources WHERE id = ?")
            .bind(source)
            .fetch_one(&mut *db)
            .await?;
    let Some(derniere) = derniere else {
        return Ok(None);
    };
    let avant: Vec<ParsedEvent> = sqlx::query_as(
        "SELECT uid, title, location, starts_at, ends_at, all_day
           FROM calendar_events WHERE source_id = ? ORDER BY starts_at, ends_at, id LIMIT ?",
    )
    .bind(source)
    .bind(MAX_DATES as i64 + 1)
    .fetch_all(&mut *db)
    .await?;
    Ok(Some((derniere, avant)))
}

/// La lecture d'avant, à prendre avant de ranger la nouvelle, pour [`compter`].
/// `None` : première lecture, trop de dates, erreur ou base trop lente ; l'agenda
/// se range sans.
pub async fn lecture_d_avant(db: &SqlitePool, source: i64) -> Option<Vec<ParsedEvent>> {
    let lecture = async {
        let mut db = db.acquire().await?;
        derniere_lecture(&mut db, source).await
    };
    match tokio::time::timeout(PATIENCE, lecture).await {
        Ok(Ok(derniere)) => derniere
            .map(|(_, avant)| avant)
            .filter(|avant| avant.len() <= MAX_DATES),
        Ok(Err(error)) => {
            tracing::warn!(%error, "lecture d'avant d'un agenda impossible");
            None
        }
        Err(_) => {
            tracing::warn!("lecture d'avant d'un agenda trop lente");
            None
        }
    }
}

/// Compare deux lectures et n'en rend que des nombres : rien n'est écrit. À
/// appeler une fois la nouvelle rangée, sans verrou : sur un autre fil, une
/// panique ou une lenteur ne coûte que ces nombres.
pub async fn compter(avant: Vec<ParsedEvent>, flux: Flux, now: i64) -> Option<Bilan> {
    let calcul = tokio::task::spawn_blocking(move || nombres(&avant, &flux, now));
    match tokio::time::timeout(PATIENCE, calcul).await {
        Ok(Ok(bilan)) => bilan,
        // Sans le texte de l'erreur, mais Rust écrit quand même celui d'une
        // panique dans le journal, et il peut citer un titre : ne jamais découper
        // un titre par rang (`&titre[..n]`) dans la comparaison.
        _ => {
            tracing::warn!("comparaison d'un agenda abandonnée");
            None
        }
    }
}

/// Une date qui manque compte à la première lecture seulement : rien n'est gardé
/// pour la confirmer.
fn nombres(avant: &[ParsedEvent], flux: &Flux, now: i64) -> Option<Bilan> {
    let debut = Instant::now();
    let (sorts, massif) = comparer(avant, &[], flux, now)?;
    let mut bilan = Bilan {
        dates: flux.events.len(),
        massif,
        ..Bilan::default()
    };
    for (n, sort) in sorts {
        let (etat, apres) = match sort {
            Sort::Retrouvee => continue,
            Sort::Changee(apres) => ("change", Some(apres)),
            Sort::Annulee => ("annule", None),
            Sort::Disparue => ("a_confirmer", None),
        };
        bilan.compter(etat, &avant[n], apres);
    }
    bilan.duree_ms = debut.elapsed().as_millis() as u64;
    Some(bilan)
}

/// Compare le flux au cache de la source, et note ce qui a changé. À appeler
/// avant de remplacer le cache, dans la même transaction. `None` : rien n'est
/// comparé, c'est la première lecture ou il y a trop de dates.
pub async fn noter(
    db: &mut SqliteConnection,
    source: i64,
    flux: &Flux,
    now: i64,
) -> sqlx::Result<Option<Bilan>> {
    let debut = Instant::now();
    let Some((derniere, avant)) = derniere_lecture(db, source).await? else {
        return Ok(None);
    };
    let suivies: Vec<Partie> = sqlx::query_as(
        "SELECT id, etat, lu_avant, lu_a
           FROM calendar_changes WHERE source_id = ? AND title IS NULL ORDER BY id",
    )
    .bind(source)
    .fetch_all(&mut *db)
    .await?;
    let parties: Vec<ParsedEvent> = sqlx::query_as(
        "SELECT uid, avant_title AS title, avant_location AS location,
                avant_starts_at AS starts_at, avant_ends_at AS ends_at, avant_all_day AS all_day
           FROM calendar_changes WHERE source_id = ? AND title IS NULL ORDER BY id",
    )
    .bind(source)
    .fetch_all(&mut *db)
    .await?;

    let Some((sorts, massif)) = comparer(&avant, &parties, flux, now) else {
        return Ok(None);
    };
    let mut bilan = Bilan {
        dates: flux.events.len(),
        massif,
        ..Bilan::default()
    };
    // Les dates sont dans l'ordre : au-delà du plafond, les plus lointaines
    // passent, et l'écriture reste bornée.
    let mut notees = 0;
    let a_venir = avant.iter().filter(|e| e.ends_at > now).count();
    let bougees = sorts
        .iter()
        .filter(|(n, s)| *n < avant.len() && matches!(s, Sort::Changee(_) | Sort::Annulee))
        .count();
    let en_masse = bougees > BEAUCOUP.max(a_venir / 3);
    if en_masse {
        // Une seule ligne, pendant sept jours, à la place de tout ce qui était
        // annoncé pour cet agenda. `title` vide : ce n'est pas une date suivie.
        sqlx::query("DELETE FROM calendar_changes WHERE source_id = ? AND title IS NOT NULL")
            .bind(source)
            .execute(&mut *db)
            .await?;
        sqlx::query(
            "INSERT INTO calendar_changes
                 (source_id, uid, etat, avant_title, avant_location, avant_starts_at, avant_ends_at,
                  avant_all_day, title, location, starts_at, ends_at, all_day, lu_avant, lu_a)
             VALUES (?1, '', 'beaucoup', '', '', ?2, ?3, 0, '', '', ?2, ?3, 0, ?4, ?2)",
        )
        .bind(source)
        .bind(now)
        .bind(now + JOURS_MONTRES as i64 * 86_400)
        .bind(derniere)
        .execute(&mut *db)
        .await?;
    }
    for (n, sort) in sorts {
        let suivie = n.checked_sub(avant.len()).map(|n| &suivies[n]);
        let date = avant.get(n).unwrap_or_else(|| &parties[n - avant.len()]);
        let (etat, apres) = match (sort, suivie) {
            (Sort::Retrouvee, None) => continue,
            (Sort::Retrouvee, Some(suivie)) => {
                effacer(db, suivie.id).await?;
                continue;
            }
            (Sort::Changee(apres), _) => ("change", Some(apres)),
            (Sort::Annulee, Some(suivie)) if suivie.etat == "annule" => continue,
            (Sort::Annulee, _) => ("annule", None),
            (Sort::Disparue, None) => ("a_confirmer", None),
            // Déjà annoncée, ou vue manquante il y a trop peu de temps.
            (Sort::Disparue, Some(suivie))
                if suivie.etat != "a_confirmer" || now - suivie.lu_a < CONFIRMATION =>
            {
                continue;
            }
            (Sort::Disparue, Some(_)) => ("absent", None),
        };
        bilan.compter(etat, date, apres);
        if en_masse && suivie.is_none() && etat != "a_confirmer" {
            continue;
        }
        if suivie.is_none() {
            notees += 1;
            if notees > MAX_GARDES {
                continue;
            }
        }
        if let Some(suivie) = suivie {
            effacer(db, suivie.id).await?;
        }
        if etat != "a_confirmer" {
            // Un second changement de la même date remplace le premier, avec un
            // nouvel identifiant : il redevient à voir.
            sqlx::query(
                "DELETE FROM calendar_changes
                  WHERE source_id = ? AND title = ? AND location = ? AND starts_at = ? AND ends_at = ?",
            )
            .bind(source)
            .bind(&date.title)
            .bind(&date.location)
            .bind(date.starts_at)
            .bind(date.ends_at)
            .execute(&mut *db)
            .await?;
        }
        sqlx::query(
            "INSERT INTO calendar_changes
                 (source_id, uid, etat, avant_title, avant_location, avant_starts_at, avant_ends_at,
                  avant_all_day, title, location, starts_at, ends_at, all_day, lu_avant, lu_a)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(source)
        .bind(&date.uid)
        .bind(etat)
        .bind(&date.title)
        .bind(&date.location)
        .bind(date.starts_at)
        .bind(date.ends_at)
        .bind(date.all_day)
        .bind(apres.map(|e| &e.title))
        .bind(apres.map(|e| &e.location))
        .bind(apres.map(|e| e.starts_at))
        .bind(apres.map(|e| e.ends_at))
        .bind(apres.map(|e| e.all_day))
        .bind(suivie.map_or(derniere, |s| s.lu_avant))
        .bind(now)
        .execute(&mut *db)
        .await?;
    }
    sqlx::query(
        "DELETE FROM calendar_changes WHERE source_id = ?1 AND id NOT IN (
             SELECT id FROM calendar_changes WHERE source_id = ?1 ORDER BY avant_starts_at, id LIMIT ?2)",
    )
    .bind(source)
    .bind(MAX_GARDES as i64)
    .execute(&mut *db)
    .await?;
    bilan.duree_ms = debut.elapsed().as_millis() as u64;
    Ok(Some(bilan))
}

async fn effacer(db: &mut SqliteConnection, id: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM calendar_changes WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

// ---------------------------------------------------------------- La lecture

/// Un changement, tel qu'il est noté.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Changement {
    pub id: i64,
    /// `change`, `annule`, `absent` ou `beaucoup`.
    pub etat: String,
    pub avant_title: String,
    pub avant_location: String,
    pub avant_starts_at: i64,
    pub avant_ends_at: i64,
    pub avant_all_day: bool,
    pub title: Option<String>,
    pub location: Option<String>,
    pub starts_at: Option<i64>,
    pub ends_at: Option<i64>,
    pub all_day: Option<bool>,
    pub lu_avant: i64,
    pub lu_a: i64,
    /// Le nom de l'agenda, donné par la personne.
    pub agenda: String,
    /// Dans un espace d'école.
    pub ecole: bool,
    /// Dans l'espace ouvert, ou un espace en service depuis la vue d'ensemble.
    ici: bool,
    /// Déjà vu par ce compte.
    vu: bool,
}

/// Les changements à montrer à ce compte : dates d'aujourd'hui aux sept jours
/// suivants, avant ou après, qu'il n'a pas encore vus. Dans l'espace ouvert, ou
/// dans tous depuis la vue d'ensemble, comme l'Agenda.
pub async fn a_montrer(
    db: &SqlitePool,
    user: i64,
    space: i64,
    overview: bool,
    now: i64,
) -> sqlx::Result<Vec<Changement>> {
    let fin = time::day_start(time::paris_date(now) + Days::new(JOURS_MONTRES + 1));
    // Un changement dont l'heure n'est plus dans l'agenda n'est plus vrai. Une date
    // partie d'un agenda, mais encore dans un autre, a peut-être lieu : on se tait.
    let mut changements: Vec<Changement> = sqlx::query_as(
        "SELECT c.id, c.etat, c.avant_title, c.avant_location, c.avant_starts_at, c.avant_ends_at,
                c.avant_all_day, c.title, c.location, c.starts_at, c.ends_at, c.all_day,
                c.lu_avant, c.lu_a, a.name AS agenda, s.icon = 'school' AS ecole,
                (?3 AND a.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR a.space_id = ?2) AS ici,
                EXISTS (SELECT 1 FROM calendar_changes_vus v WHERE v.change_id = c.id AND v.user_id = ?1) AS vu
           FROM agendas_vus a
           JOIN calendar_changes c ON c.source_id = a.source_id
           JOIN spaces s ON s.id = a.space_id
          WHERE a.user_id = ?1
            AND c.etat <> 'a_confirmer'
            AND (c.avant_ends_at > ?4 AND c.avant_starts_at < ?5 OR c.ends_at > ?4 AND c.starts_at < ?5)
            AND (c.etat <> 'change' OR EXISTS (
                    SELECT 1 FROM calendar_events e
                     WHERE e.source_id = c.source_id AND e.starts_at = c.starts_at AND e.ends_at = c.ends_at))
            AND (c.etat NOT IN ('annule', 'absent') OR NOT EXISTS (
                    SELECT 1 FROM agenda_items i
                     WHERE i.user_id = ?1 AND i.starts_at = c.avant_starts_at AND i.title = c.avant_title
                       AND i.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL)))
          ORDER BY min(c.avant_starts_at, COALESCE(c.starts_at, c.avant_starts_at)), c.id",
    )
    .bind(user)
    .bind(space)
    .bind(overview)
    .bind(now)
    .bind(fin)
    .fetch_all(db)
    .await?;
    // Le même agenda chez soi et dans un groupe : dit une fois, vu une fois.
    let contenu = |c: &Changement| {
        (
            (
                c.etat.clone(),
                c.avant_title.clone(),
                c.avant_location.clone(),
            ),
            (c.avant_starts_at, c.avant_ends_at),
            (c.title.clone(), c.location.clone()),
            (c.starts_at, c.ends_at),
        )
    };
    let mut deja: HashSet<_> = changements.iter().filter(|c| c.vu).map(contenu).collect();
    changements.retain(|c| c.ici && deja.insert(contenu(c)));
    Ok(changements)
}

/// « J'ai vu », pour ce compte seulement. Faux : il ne voit pas ce changement
/// (ou plus), à traiter comme une adresse qui n'existe pas.
pub async fn vu(db: &SqlitePool, user: i64, changement: i64) -> sqlx::Result<bool> {
    // `DO UPDATE` sans effet : un second appui compte aussi une ligne.
    let ligne = sqlx::query(
        "INSERT INTO calendar_changes_vus (change_id, user_id)
         SELECT c.id, a.user_id FROM calendar_changes c
           JOIN agendas_vus a ON a.source_id = c.source_id
          WHERE c.id = ?1 AND a.user_id = ?2 AND c.etat <> 'a_confirmer'
          LIMIT 1
         ON CONFLICT DO UPDATE SET user_id = excluded.user_id",
    )
    .bind(changement)
    .bind(user)
    .execute(db)
    .await?;
    Ok(ligne.rows_affected() > 0)
}

/// La section à afficher ; `None` : rien à dire, Agenda coupé, ou mode muet.
pub async fn section(
    state: &AppState,
    ctx: &Ctx,
    now: i64,
    rail: bool,
) -> sqlx::Result<Option<Section>> {
    if !state.config.changements || ctx.tools.is_cut("calendar") {
        return Ok(None);
    }
    let overview = super::is_overview(&ctx.active);
    let changements = a_montrer(&state.db, ctx.user.id, ctx.active.id, overview, now).await?;
    let lignes: Vec<Ligne> = changements.iter().map(|c| Ligne::de(c, now)).collect();
    Ok((!lignes.is_empty()).then_some(Section {
        lignes,
        rail,
        suite: false,
    }))
}

#[derive(Deserialize)]
pub struct VuQuery {
    /// Depuis le rail de l'ordinateur.
    #[serde(default)]
    rail: bool,
}

/// `POST /widgets/changements/{id}/vu` : rend la section qui reste, vide s'il
/// n'y a plus rien.
pub async fn marquer_vu(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<VuQuery>,
) -> AppResult<Response> {
    if !state.config.changements || !vu(&state.db, ctx.user.id, id).await? {
        return Err(AppError::NotFound);
    }
    Ok(match section(&state, &ctx, time::now(), q.rail).await? {
        Some(section) => web::html(Section {
            suite: true,
            ..section
        }),
        None => Html("").into_response(),
    })
}

// ---------------------------------------------------------------- Les phrases

/// Un changement, en mots.
pub struct Ligne {
    pub id: i64,
    /// « Lieu changé : A03 → B12 », « Annulé », « N'est plus dans l'agenda ».
    pub titre: String,
    /// « Réseaux » ; vide : beaucoup de dates à la fois.
    pub nom: String,
    /// « aujourd'hui à 14:00 »
    pub quand: String,
    pub agenda: String,
    /// « mar. 12 janv. · 14:00 – 16:00 · A03 »
    pub avant: String,
    pub maintenant: String,
    /// « à 12:48 », « hier à 12:48 »
    pub lu_avant: String,
    pub lu_a: String,
}

/// Ce qu'on lit d'une date.
struct Vue<'a> {
    titre: &'a str,
    lieu: &'a str,
    debut: i64,
    fin: i64,
    journee: bool,
}

impl Vue<'_> {
    fn jour(&self) -> NaiveDate {
        time::paris_date(self.debut)
    }

    fn heures(&self) -> String {
        if self.journee {
            let dernier = time::paris_date(self.fin - 1);
            if dernier > self.jour() {
                return format!("toute la journée, jusqu'au {}", time::date_short(dernier));
            }
            "toute la journée".into()
        } else {
            time::span(self.debut, self.fin)
        }
    }

    fn entiere(&self, avec_titre: bool) -> String {
        let jour = time::date_short(self.jour());
        let heures = self.heures();
        [
            if avec_titre { self.titre } else { "" },
            &jour,
            &heures,
            self.lieu,
        ]
        .into_iter()
        .filter(|m| !m.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
    }
}

/// « aujourd'hui à 14:00 », « mar. 12 janv. »
fn quand(jour: NaiveDate, heure: Option<i64>, now: i64) -> String {
    let jour = time::relative_day(jour, time::paris_date(now)).to_lowercase();
    match heure {
        Some(heure) => format!("{jour} à {}", time::hm(heure)),
        None => jour,
    }
}

/// « à 13:48 », avec le jour si ce n'est pas aujourd'hui.
fn lu(ts: i64, now: i64) -> String {
    let jour = time::paris_date(ts);
    if jour == time::paris_date(now) {
        format!("à {}", time::hm(ts))
    } else {
        quand(jour, Some(ts), now)
    }
}

/// « Lieu changé : A03 → B12 » ; plusieurs choses à la fois : « Modifié : … ».
fn titre(a: &Vue, b: &Vue) -> String {
    let mut parts: Vec<(&str, String, String)> = Vec::new();
    let (jour_a, jour_b) = (a.jour(), b.jour());
    if jour_a != jour_b {
        // Dans la même semaine, le nom du jour suffit.
        let dit = |jour: NaiveDate| {
            if (jour_b - jour_a).num_days().abs() < 7 {
                time::weekday(chrono::Datelike::weekday(&jour)).to_string()
            } else {
                time::weekday_day_month(jour)
            }
        };
        parts.push(("Jour changé", dit(jour_a), dit(jour_b)));
    }
    let (heures_a, heures_b) = (a.heures(), b.heures());
    if heures_a != heures_b {
        let horaire = !a.journee && !b.journee;
        if horaire && a.fin - a.debut == b.fin - b.debut {
            parts.push(("Heure changée", time::hm(a.debut), time::hm(b.debut)));
        } else if horaire && time::hm(a.debut) == time::hm(b.debut) {
            parts.push(("Fin changée", time::hm(a.fin), time::hm(b.fin)));
        } else {
            parts.push(("Heure changée", heures_a, heures_b));
        }
    }
    if salles(a.lieu) != salles(b.lieu) {
        let mot = match (a.lieu.is_empty(), b.lieu.is_empty()) {
            (true, _) => "Lieu ajouté",
            (_, true) => "Lieu retiré",
            _ => "Lieu changé",
        };
        parts.push((mot, a.lieu.to_string(), b.lieu.to_string()));
    }
    if normaliser(a.titre) != normaliser(b.titre) {
        // Même sujet : seulement ce qui le suit (enseignant, salle dans le titre).
        let (da, db) = (ical::details(a.titre), ical::details(b.titre));
        let sujets = [a, b].map(|v| normaliser(ical::subject(v.titre)));
        if sujets[0] == sujets[1] && !da.is_empty() && !db.is_empty() {
            parts.push(("Modifié", da, db));
        } else {
            parts.push(("Modifié", a.titre.to_string(), b.titre.to_string()));
        }
    }
    let mot = match parts.as_slice() {
        [(mot, ..)] => *mot,
        _ => "Modifié",
    };
    let cote = |choisir: fn(&(&str, String, String)) -> String| {
        parts
            .iter()
            .map(choisir)
            .filter(|m| !m.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    };
    match (cote(|p| p.1.clone()), cote(|p| p.2.clone())) {
        (a, b) if a.is_empty() && b.is_empty() => mot.to_string(),
        (a, b) if a.is_empty() => format!("{mot} : {b}"),
        (a, b) if b.is_empty() => format!("{mot} : {a}"),
        (a, b) => format!("{mot} : {a} → {b}"),
    }
}

impl Ligne {
    pub fn de(c: &Changement, now: i64) -> Self {
        if c.etat == "beaucoup" {
            return Self {
                id: c.id,
                titre: format!(
                    "Beaucoup de dates ont changé dans «\u{a0}{}\u{a0}»",
                    c.agenda
                ),
                nom: String::new(),
                quand: String::new(),
                agenda: c.agenda.clone(),
                avant: String::new(),
                maintenant: String::new(),
                lu_avant: lu(c.lu_avant, now),
                lu_a: lu(c.lu_a, now),
            };
        }
        let avant = Vue {
            titre: &c.avant_title,
            lieu: &c.avant_location,
            debut: c.avant_starts_at,
            fin: c.avant_ends_at,
            journee: c.avant_all_day,
        };
        let apres = match (&c.title, c.starts_at, c.ends_at) {
            (Some(titre), Some(debut), Some(fin)) => Some(Vue {
                titre,
                lieu: c.location.as_deref().unwrap_or(""),
                debut,
                fin,
                journee: c.all_day.unwrap_or(false),
            }),
            _ => None,
        };
        let renomme = apres
            .as_ref()
            .is_some_and(|b| normaliser(avant.titre) != normaliser(b.titre));
        let (titre, maintenant) = match &apres {
            Some(b) => (titre(&avant, b), b.entiere(renomme)),
            None if c.etat == "annule" => ("Annulé".to_string(), "annulé".to_string()),
            None => (
                "N'est plus dans l'agenda".to_string(),
                "plus dans l'agenda".to_string(),
            ),
        };
        let date = apres.as_ref().unwrap_or(&avant);
        Self {
            id: c.id,
            titre,
            nom: nom(date.titre, c.ecole),
            quand: quand(date.jour(), (!date.journee).then_some(date.debut), now),
            agenda: c.agenda.clone(),
            avant: avant.entiere(renomme),
            maintenant,
            lu_avant: lu(c.lu_avant, now),
            lu_a: lu(c.lu_a, now),
        }
    }
}

/// La section « Ce qui a changé », la même sur l'Accueil du téléphone et dans le
/// rail. À n'afficher que s'il y a quelque chose à dire.
#[derive(Template)]
#[template(path = "dashboard/_changements.html")]
pub struct Section {
    pub lignes: Vec<Ligne>,
    /// Dans le rail de l'ordinateur.
    pub rail: bool,
    /// Réponse de « J'ai vu » : le bouton a disparu, le clavier reprend au titre.
    pub suite: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i64 = 3600;
    const J: i64 = 24 * H;
    /// Lundi 4 janvier 2027, minuit à Paris.
    const NOW: i64 = 1_799_017_200;

    fn date(uid: &str, titre: &str, lieu: &str, debut: i64) -> ParsedEvent {
        ParsedEvent {
            uid: uid.into(),
            title: titre.into(),
            location: lieu.into(),
            starts_at: debut,
            ends_at: debut + 2 * H,
            all_day: false,
        }
    }

    fn duree(mut e: ParsedEvent, heures: i64) -> ParsedEvent {
        e.ends_at = e.starts_at + heures * H;
        e
    }

    /// Un cours par jour, de trois jours avant à dix-neuf jours après.
    fn base() -> Vec<ParsedEvent> {
        (-3..20)
            .map(|i: i64| {
                date(
                    &format!("u{i}"),
                    &format!("C{} - Prof", i.rem_euclid(5)),
                    "A03",
                    NOW + i * J + 8 * H,
                )
            })
            .collect()
    }

    /// `base`, dont la date `n` est modifiée.
    fn avec(n: usize, changer: impl Fn(&mut ParsedEvent)) -> Vec<ParsedEvent> {
        let mut dates = base();
        changer(&mut dates[n]);
        dates
    }

    fn sans(rangs: &[usize]) -> Vec<ParsedEvent> {
        let mut dates = base();
        retirer(&mut dates, &rangs.iter().copied().collect());
        dates
    }

    fn uid_neufs(mut dates: Vec<ParsedEvent>) -> Vec<ParsedEvent> {
        for (n, e) in dates.iter_mut().enumerate() {
            e.uid = format!("z{n}");
        }
        dates
    }

    fn decaler(e: &mut ParsedEvent, de: i64) {
        e.starts_at += de;
        e.ends_at += de;
    }

    fn flux(events: Vec<ParsedEvent>, annules: Vec<ParsedEvent>) -> Flux {
        Flux {
            events,
            annules,
            complet: true,
        }
    }

    /// Ce qui est annoncé : « change A → B », « annule A », « absent A ».
    fn dits(avant: &[ParsedEvent], flux: &Flux, now: i64) -> Vec<String> {
        let court = |e: &ParsedEvent| {
            let debut = time::paris(e.starts_at).format("%d %H:%M");
            format!("{} {debut} {}", e.title, e.location)
        };
        comparer(avant, &[], flux, now)
            .unwrap_or_default()
            .0
            .into_iter()
            .filter_map(|(n, sort)| match sort {
                Sort::Retrouvee => None,
                Sort::Changee(b) => Some(format!("change {} → {}", court(&avant[n]), court(b))),
                Sort::Annulee => Some(format!("annule {}", court(&avant[n]))),
                Sort::Disparue => Some(format!("absent {}", court(&avant[n]))),
            })
            .collect()
    }

    /// Le nombre de chaque sorte d'annonce : (change, annule, absent).
    fn compte(avant: &[ParsedEvent], flux: &Flux) -> (usize, usize, usize) {
        let dits = dits(avant, flux, NOW);
        let n = |mot| dits.iter().filter(|d| d.starts_with(mot)).count();
        (n("change"), n("annule"), n("absent"))
    }

    const RIEN: (usize, usize, usize) = (0, 0, 0);
    const UN_CHANGE: (usize, usize, usize) = (1, 0, 0);

    #[test]
    fn les_cas_du_prototype() {
        let base = base();
        let dit = |nom: &str, apres: Vec<ParsedEvent>, attendu| {
            assert_eq!(compte(&base, &flux(apres, vec![])), attendu, "{nom}");
        };
        let salle = || avec(5, |e| e.location = "B12".into());
        let heure = || avec(5, |e| decaler(e, 2 * H));
        dit("rien", base.clone(), RIEN);
        dit("uid refaits", uid_neufs(base.clone()), RIEN);
        dit("lieu", salle(), UN_CHANGE);
        dit("lieu, uid refaits", uid_neufs(salle()), UN_CHANGE);
        dit(
            "salle dans le titre",
            avec(5, |e| e.title += " - B12"),
            UN_CHANGE,
        );
        dit("heure", heure(), UN_CHANGE);
        dit("heure, uid refaits", uid_neufs(heure()), UN_CHANGE);
        dit(
            "autre jour, uid stable",
            avec(5, |e| decaler(e, 2 * J)),
            UN_CHANGE,
        );
        dit("passé", avec(0, |e| e.location = "B12".into()), RIEN);
        dit("disparue", sans(&[5]), (0, 0, 1));
        dit("flux vide", vec![], RIEN);
        dit("flux coupé à la moitié", base[..12].to_vec(), RIEN);
        let milieu: Vec<usize> = (4..21).collect();
        dit("perte en masse au milieu", sans(&milieu), RIEN);
        dit("fenêtre raccourcie", base[..21].to_vec(), RIEN);
        assert_eq!(
            compte(&base, &flux(sans(&[5]), vec![base[5].clone()])),
            (0, 1, 0),
            "annulée"
        );
        let meme_uid = |mut dates: Vec<ParsedEvent>| {
            dates.iter_mut().for_each(|e| e.uid = "x".into());
            dates
        };
        assert_eq!(
            compte(&meme_uid(base.clone()), &flux(meme_uid(salle()), vec![])),
            UN_CHANGE,
            "même uid partout"
        );
    }

    /// Une série : « c » puis « c#instant », comme les écrit `ical.rs`.
    fn serie(decalage: i64) -> Vec<ParsedEvent> {
        (0..6)
            .map(|i| {
                let debut = NOW + i * 7 * J + 8 * H + decalage;
                let uid = if i == 0 {
                    "c".into()
                } else {
                    format!("c#{debut}")
                };
                date(&uid, "Foot", "Stade", debut)
            })
            .collect()
    }

    #[test]
    fn serie_decalee_et_exceptions() {
        let avant = serie(0);
        assert_eq!(compte(&avant, &flux(serie(H / 2), vec![])), (6, 0, 0));
        // Du lundi au mardi : chaque séance reste la même, aucune n'a « disparu ».
        assert_eq!(compte(&avant, &flux(serie(J), vec![])), (6, 0, 0));

        // La première occurrence, remplacée par une exception.
        let mut apres = serie(0);
        apres[0].uid = format!("c#{}", avant[0].starts_at);
        apres[0].location = "Gymnase".into();
        assert_eq!(compte(&avant, &flux(apres.clone(), vec![])), UN_CHANGE);
        // Déplacée à un autre jour, sous un autre nom : l'instant prévu la relie.
        decaler(&mut apres[0], 3 * J);
        assert_eq!(compte(&avant, &flux(apres, vec![])), UN_CHANGE);

        // Une occurrence annulée (`RECURRENCE-ID`), même avec un titre changé
        // (« Annulé : Foot »), et même si une exception l'avait déjà déplacée.
        let mut annulee = avant[2].clone();
        annulee.title = "Annulé : Foot".into();
        let mut apres = serie(0);
        apres.remove(2);
        let lu = flux(apres, vec![annulee]);
        assert_eq!(compte(&avant, &lu), (0, 1, 0));
        let mut deplacee = serie(0);
        decaler(&mut deplacee[2], H);
        assert_eq!(compte(&deplacee, &lu), (0, 1, 0));

        // La série entière annulée.
        let lu = flux(base(), vec![avant[0].clone()]);
        let mut tout = base();
        tout.extend(avant.clone());
        assert_eq!(compte(&tout, &lu), (0, 6, 0));

        // Le flux ne donne plus les séances passées : « c » change de date.
        let plus_tard = avant[1].starts_at - H;
        let mut apres = serie(0).split_off(1);
        apres[0].uid = "c".into();
        assert!(dits(&avant, &flux(apres.clone(), vec![]), plus_tard).is_empty());
        apres[0].location = "Gymnase".into();
        let dits = dits(&avant, &flux(apres, vec![]), plus_tard);
        assert_eq!(dits, ["change Foot 11 08:00 Stade → Foot 11 08:00 Gymnase"]);
    }

    #[test]
    fn deux_seances_du_meme_sujet_le_meme_jour() {
        let m = |lieu: &str, heure: i64| date("", "M", lieu, NOW + heure * H);
        // Une seule des deux est déplacée.
        let avant = [m("A", 9), m("A", 14)];
        let annonces = dits(&avant, &flux(vec![m("A", 9), m("A", 16)], vec![]), NOW);
        assert_eq!(annonces, ["change M 04 14:00 A → M 04 16:00 A"]);
        // Les deux ont bougé, sans `uid` : laquelle est laquelle ? Rien.
        let apres = vec![m("A", 10), m("A", 16)];
        assert_eq!(compte(&avant, &flux(apres, vec![])), RIEN);
        // Trois groupes à la même heure, l'un disparaît : le sujet y est encore.
        let avant = [m("A", 9), m("B", 9), m("C", 9), m("A", 14)];
        let apres = vec![m("A", 9), m("B", 9), m("A", 14)];
        assert_eq!(compte(&avant, &flux(apres, vec![])), RIEN);
    }

    #[test]
    fn cours_coupe_en_deux_ou_reuni() {
        let entier = vec![duree(date("m", "M", "A", NOW + 8 * H), 4)];
        let moities = vec![
            date("m1", "M", "A", NOW + 8 * H),
            duree(date("m2", "M", "A", NOW + 10 * H + 900), 2),
        ];
        // 8 h – 12 h, puis 8 h – 10 h et 10 h 15 – 12 h 15 : « Fin changée » mentirait.
        assert_eq!(compte(&entier, &flux(moities.clone(), vec![])), RIEN);
        let mut entier_long = entier.clone();
        entier_long[0].ends_at += 900;
        assert_eq!(compte(&moities, &flux(entier_long, vec![])), RIEN);
        // Un vrai retard d'un quart d'heure, lui, est annoncé.
        let mut retard = entier.clone();
        decaler(&mut retard[0], 900);
        assert_eq!(compte(&entier, &flux(retard, vec![])), UN_CHANGE);
        let court = vec![date("m", "M", "A", NOW + 8 * H)];
        assert_eq!(compte(&entier, &flux(court, vec![])), UN_CHANGE);
    }

    #[test]
    fn meme_date_deux_fois_dans_le_flux() {
        let base = base();
        let mut double = base.clone();
        let mut copie = base[5].clone();
        copie.uid = "copie".into();
        double.push(copie);
        assert_eq!(compte(&double, &flux(base.clone(), vec![])), RIEN);
        assert_eq!(compte(&base, &flux(double.clone(), vec![])), RIEN);
        // Les deux copies partent : une seule annonce.
        assert_eq!(compte(&double, &flux(sans(&[5]), vec![])), (0, 0, 1));
    }

    #[test]
    fn uid_redonnes_a_d_autres_cours() {
        // `uid` = rang dans le flux : une date retirée décale toutes les suivantes.
        let ranger = |mut dates: Vec<ParsedEvent>| {
            for (n, e) in dates.iter_mut().enumerate() {
                e.uid = n.to_string();
            }
            dates
        };
        let avant = ranger(base());
        assert_eq!(compte(&avant, &flux(ranger(sans(&[5])), vec![])), (0, 0, 1));
        // Retirée vers la fin : les `uid` ont l'air stables, le sien est encore là.
        assert_eq!(compte(&avant, &flux(ranger(sans(&[20])), vec![])), RIEN);
        // Son `uid` désigne maintenant un autre cours, un autre jour : pas de lien.
        let mut autre = base();
        autre[5] = date("u2", "Neuf - Prof", "Z", NOW + 9 * J + 15 * H);
        autre[5].uid = base()[5].uid.clone();
        assert_eq!(compte(&base(), &flux(autre, vec![])), RIEN);
        // Et l'annulation d'un `uid` redonné n'annule pas celui d'avant.
        let mut annule = date("6", "Autre", "Z", NOW + 30 * J);
        annule.uid = avant[5].uid.clone();
        let lu = flux(uid_neufs(sans(&[5])), vec![annule]);
        assert_eq!(compte(&avant, &lu), (0, 0, 1));
    }

    #[test]
    fn deux_reunions_sans_lien_ne_sont_pas_la_meme() {
        let mut avant = base();
        avant.push(date("a", "Réunion - Brun", "", NOW + 3 * J + 9 * H));
        let mut apres = base();
        apres.push(date("b", "Réunion - Mésange", "", NOW + 3 * J + 16 * H));
        assert_eq!(compte(&avant, &flux(apres, vec![])), RIEN);
        // Le même titre, recréé à une autre heure : c'est elle.
        let mut apres = base();
        apres.push(date("b", "Réunion - Brun", "", NOW + 3 * J + 16 * H));
        assert_eq!(compte(&avant, &flux(apres, vec![])), UN_CHANGE);
    }

    #[test]
    fn annule_mais_remplace() {
        let base = base();
        let annules = || vec![base[5].clone()];
        // Annulé à 8 h et recréé à 10 h, ou deux jours après : déplacé, pas annulé.
        for decalage in [2 * H, 2 * J] {
            let mut apres = sans(&[5]);
            let mut neuf = base[5].clone();
            neuf.uid = "neuf".into();
            neuf.title = "C2 - Autre prof".into();
            decaler(&mut neuf, decalage);
            apres.push(neuf);
            assert_eq!(compte(&base, &flux(apres, annules())), UN_CHANGE);
        }
        // Le flux garde aussi la date, confirmée : rien.
        assert_eq!(compte(&base, &flux(base.clone(), annules())), RIEN);
        // Déjà annulée avant la première lecture, ou annulée et jamais vue : rien.
        assert_eq!(compte(&sans(&[5]), &flux(sans(&[5]), annules())), RIEN);
        // Remplacé le même jour par deux séances : on ne sait pas, rien.
        let mut apres = sans(&[5]);
        for heure in [3, 6] {
            let mut neuf = base[5].clone();
            neuf.uid = format!("n{heure}");
            decaler(&mut neuf, heure * H);
            apres.push(neuf);
        }
        assert_eq!(compte(&base, &flux(apres, annules())), RIEN);
        // Un remplaçant, déjà là à la lecture d'avant : le cours a toujours lieu.
        let mut avec_deux = base.clone();
        let mut remplacant = base[5].clone();
        remplacant.uid = "r".into();
        remplacant.title = "C2 - Remplaçant".into();
        avec_deux.push(remplacant.clone());
        let mut apres = sans(&[5]);
        apres.push(remplacant);
        assert_eq!(compte(&avec_deux, &flux(apres, annules())), RIEN);
        // Hors de la période du flux, `STATUS:CANCELLED` suffit.
        let fin = base.len() - 1;
        let lu = flux(sans(&[fin]), vec![base[fin].clone()]);
        assert_eq!(compte(&base, &lu), (0, 1, 0));
    }

    #[test]
    fn flux_incomplet_ou_qui_ne_donne_que_la_suite() {
        let base = base();
        let mut lu = flux(sans(&[5]), vec![]);
        lu.complet = false;
        assert_eq!(compte(&base, &lu), RIEN);
        // Le flux ne donne que ce qui n'a pas commencé : le cours en cours n'a
        // pas disparu, même si un autre a commencé avant lui.
        let pendant = base[5].starts_at + 600;
        let mut apres = sans(&[5]);
        assert!(dits(&base, &flux(apres.clone(), vec![]), pendant).is_empty());
        apres.drain(..5);
        assert!(dits(&base, &flux(apres.clone(), vec![]), pendant).is_empty());
        // Il ne commence qu'à la semaine prochaine.
        apres.drain(..4);
        assert_eq!(compte(&base, &flux(apres, vec![])), RIEN);
        // Des vacances, loin après : elles ne prouvent rien pour les cours.
        let mut apres = base[..21].to_vec();
        let mut vacances = date("v", "Vacances", "", NOW + 60 * J);
        vacances.all_day = true;
        apres.push(vacances);
        assert_eq!(compte(&base, &flux(apres, vec![])), RIEN);
    }

    #[test]
    fn journee_entiere() {
        let entiere = |uid: &str, titre: &str, jour: i64| {
            let mut e = date(uid, titre, "", NOW + jour * J);
            e.ends_at = e.starts_at + J;
            e.all_day = true;
            e
        };
        let mut avant = base();
        avant.push(entiere("f", "Portes ouvertes", 4));
        // Écrite de minuit à minuit au lieu d'une date seule : la même.
        let mut apres = avant.clone();
        apres.last_mut().unwrap().all_day = false;
        assert_eq!(compte(&avant, &flux(apres, vec![])), RIEN);
        let mut apres = base();
        apres.push(entiere("f", "Portes ouvertes", 5));
        let lu = flux(apres, vec![]);
        assert_eq!(compte(&avant, &lu), UN_CHANGE);
        // Une heure précisée.
        let mut apres = base();
        apres.push(date("f", "Portes ouvertes", "Hall", NOW + 4 * J + 9 * H));
        assert_eq!(compte(&avant, &flux(apres, vec![])), UN_CHANGE);
    }

    /// Le même texte, relu plus tard : la fenêtre des répétitions a glissé, une
    /// heure d'été est passée ; rien n'a changé.
    #[test]
    fn meme_flux_relu_plus_tard() {
        let texte = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Essai//FR\r\n\
            BEGIN:VEVENT\r\nUID:c\r\nSUMMARY:Maths\r\n\
            DTSTART;TZID=Europe/Paris:20270104T083000\r\nDTEND;TZID=Europe/Paris:20270104T100000\r\n\
            RRULE:FREQ=WEEKLY\r\nEXDATE;TZID=Europe/Paris:20270201T083000\r\nEND:VEVENT\r\n\
            BEGIN:VEVENT\r\nUID:c\r\nSUMMARY:Maths\r\nRECURRENCE-ID;TZID=Europe/Paris:20270118T083000\r\n\
            DTSTART;TZID=Europe/Paris:20270119T083000\r\nDTEND;TZID=Europe/Paris:20270119T100000\r\nEND:VEVENT\r\n\
            BEGIN:VEVENT\r\nUID:p\r\nSUMMARY:Pont\r\nDTSTART;VALUE=DATE:20270328\r\nEND:VEVENT\r\n\
            END:VCALENDAR\r\n";
        let avant = ical::analyser(texte, NOW).unwrap();
        for jours in [0, 1, 13, 90, 200, 364] {
            let now = NOW + jours * J;
            let apres = ical::analyser(texte, now).unwrap();
            assert!(dits(&avant.events, &apres, now).is_empty(), "{jours} jours");
        }
        // Une date ajoutée aux exclusions après l'heure d'été : une seule manque.
        let retire = texte.replace(
            "EXDATE;",
            "EXDATE;TZID=Europe/Paris:20270405T083000\r\nEXDATE;",
        );
        let apres = ical::analyser(&retire, NOW).unwrap();
        assert_eq!(dits(&avant.events, &apres, NOW), ["absent Maths 05 08:30 "]);
    }

    /// Des flux inventés, avec la forme décrite pour chaque logiciel, lus deux
    /// fois. Pronote refait tous ses `uid` à chaque export et écrit « Cours
    /// annulé : » ; Hyperplanning l'écrit aussi, garde ses `uid`, et change
    /// l'ordre des salles ; ADE garde ses `uid` et retire un cours annulé. Pour
    /// les deux derniers, la période lue glisse.
    #[test]
    fn flux_des_logiciels_d_ecole() {
        macro_rules! lu {
            ($nom:literal) => {{
                let texte = include_str!(concat!("../../tests/fixtures/agendas/", $nom, ".ics"));
                ical::analyser(texte, NOW).unwrap()
            }};
        }
        let (avant, apres) = (lu!("pronote-avant"), lu!("pronote-apres"));
        assert_eq!(
            dits(&avant.events, &apres, NOW),
            [
                "annule MATHS - DUVAL A. 05 09:00 S12",
                "change HISTOIRE - MARTEL B. 05 14:00 S14 → ANGLAIS - PERRIN C. 05 14:00 S07",
                "change ANGLAIS - PERRIN C. 06 10:00 S07 → ANGLAIS - PERRIN C. 06 10:00 S08",
                "change SVT - ROCHE E. 08 08:00 S22 → SVT - ROCHE E. 08 11:00 S22",
            ]
        );
        // Les cours annulés ont lieu, finalement ; le remplacement de l'un, non.
        assert_eq!(
            dits(&apres.events, &avant, NOW)[..3],
            [
                "change Cours annulé : MATHS - DUVAL A. 05 09:00 S12 → MATHS - DUVAL A. 05 09:00 S12",
                "change Cours annulé : HISTOIRE - MARTEL B. 05 14:00 S14 → HISTOIRE - MARTEL B. 05 14:00 S14",
                "absent ANGLAIS - PERRIN C. 05 14:00 S07",
            ]
        );

        let (avant, apres) = (lu!("hyperplanning-avant"), lu!("hyperplanning-apres"));
        assert_eq!(
            dits(&avant.events, &apres, NOW),
            [
                "annule Gestion - PERRIN C. 06 09:00 A1",
                "change Statistiques - NOËL D. 07 09:00 A1 → Statistiques - NOËL D. 07 09:00 C4",
                "change Algorithmique - ROCHE E. 08 09:00 A1 → Algorithmique - ROCHE E. 08 14:00 A1",
            ]
        );
        // Le cours annulé quitte l'agenda : rien de neuf.
        let mut sans = lu!("hyperplanning-apres");
        sans.events.retain(|e| barre(e).is_none());
        assert!(dits(&apres.events, &sans, NOW).is_empty());

        let (avant, apres) = (lu!("ade-avant"), lu!("ade-apres"));
        assert_eq!(
            dits(&avant.events, &apres, NOW),
            [
                "change R1-02 TP 05 09:00 Salle 1 → R1-02 TP 05 09:00 Salle 9",
                "absent R1-03 CM 06 09:00 Amphi B",
                "change R1-04 TD 07 09:00 Salle 2 → R1-04 TD 07 13:00 Salle 2",
            ]
        );
    }

    /// Dix mille dates au même instant, `uid` refaits : la base est verrouillée
    /// pendant ce temps. La durée n'est pas jugée ici (machines trop inégales),
    /// mais un coût au carré ferait durer cet essai des minutes.
    #[test]
    fn dix_mille_dates_au_meme_instant() {
        let dates = |lieu: &str, titre: &str| -> Vec<ParsedEvent> {
            (0..MAX_DATES)
                .map(|n| date(&format!("{lieu}{n}"), &format!("{titre}{n}"), lieu, NOW + J))
                .collect()
        };
        // Autant de cours différents, puis un seul sujet.
        for (avant, apres, attendu) in [
            (dates("A", "T"), dates("B", "T"), (MAX_DATES, 0, 0)),
            (dates("A", "T"), dates("B", "U"), RIEN),
            (dates("A", "M - "), dates("B", "M - "), RIEN),
        ] {
            assert_eq!(compte(&avant, &flux(apres, vec![])), attendu);
        }
        let trop = [base(), dates("A", "T")].concat();
        assert_eq!(compte(&trop, &flux(uid_neufs(sans(&[5])), vec![])), RIEN);
    }

    #[test]
    fn retour_a_l_ordre_d_une_date_partie() {
        let base = base();
        let partie = [base[5].clone()];
        let sort = |apres: Vec<ParsedEvent>| {
            let lu = flux(apres, vec![]);
            comparer(&sans(&[5]), &partie, &lu, NOW)
                .unwrap()
                .0
                .into_iter()
                .find(|(n, _)| *n == base.len() - 1)
                .map(|(_, sort)| match sort {
                    Sort::Retrouvee => "retrouvee",
                    Sort::Changee(_) => "change",
                    Sort::Annulee => "annulee",
                    Sort::Disparue => "disparue",
                })
        };
        assert_eq!(sort(base.clone()), Some("retrouvee"));
        assert_eq!(sort(sans(&[5])), Some("disparue"));
        assert_eq!(sort(avec(5, |e| decaler(e, H))), Some("change"));
        // Le flux arrive vide : on ne sait pas, elle reste suivie.
        assert_eq!(sort(vec![]), None);
    }

    fn changement(etat: &str, apres: Option<ParsedEvent>) -> Changement {
        Changement {
            id: 7,
            etat: etat.into(),
            avant_title: "Réseaux - Dupont".into(),
            avant_location: "A03".into(),
            avant_starts_at: NOW + 14 * H,
            avant_ends_at: NOW + 16 * H,
            avant_all_day: false,
            title: apres.as_ref().map(|e| e.title.clone()),
            location: apres.as_ref().map(|e| e.location.clone()),
            starts_at: apres.as_ref().map(|e| e.starts_at),
            ends_at: apres.as_ref().map(|e| e.ends_at),
            all_day: apres.as_ref().map(|e| e.all_day),
            lu_avant: NOW - H,
            lu_a: NOW + 13 * H,
            agenda: "Agenda de l'école".into(),
            ecole: true,
            ici: true,
            vu: false,
        }
    }

    #[test]
    fn phrases() {
        let now = NOW + 13 * H + 60;
        let dit = |titre: &str, lieu: &str, debut: i64, heures: i64| {
            let apres = duree(date("u", titre, lieu, NOW + debut), heures);
            Ligne::de(&changement("change", Some(apres)), now).titre
        };
        let r = "Réseaux - Dupont";
        assert_eq!(dit(r, "B12", 14 * H, 2), "Lieu changé : A03 → B12");
        assert_eq!(dit(r, "", 14 * H, 2), "Lieu retiré : A03");
        assert_eq!(dit(r, "A03", 15 * H, 2), "Heure changée : 14:00 → 15:00");
        assert_eq!(dit(r, "A03", 14 * H, 3), "Fin changée : 16:00 → 17:00");
        assert_eq!(
            dit(r, "A03", 15 * H, 3),
            "Heure changée : 14:00 – 16:00 → 15:00 – 18:00"
        );
        assert_eq!(dit(r, "A03", J + 14 * H, 2), "Jour changé : lundi → mardi");
        assert_eq!(
            dit(r, "A03", 7 * J + 14 * H, 2),
            "Jour changé : lundi 4 janvier → lundi 11 janvier"
        );
        assert_eq!(
            dit("Réseaux - Martin", "A03", 14 * H, 2),
            "Modifié : Dupont → Martin"
        );
        assert_eq!(
            dit("COURS ANNULÉ - Réseaux", "A03", 14 * H, 2),
            "Modifié : Réseaux - Dupont → COURS ANNULÉ - Réseaux"
        );
        assert_eq!(
            dit(r, "B12", J + 16 * H, 2),
            "Modifié : lundi, 14:00, A03 → mardi, 16:00, B12"
        );

        let annule = Ligne::de(&changement("annule", None), now);
        assert_eq!(annule.titre, "Annulé");
        assert_eq!(annule.nom, "Réseaux");
        assert_eq!(annule.quand, "aujourd'hui à 14:00");
        assert_eq!(annule.avant, "lun. 4 janv. · 14:00 – 16:00 · A03");
        assert_eq!(annule.lu_avant, "hier à 23:00");
        assert_eq!(annule.lu_a, "à 13:00");
        // Une absence n'est jamais dite « annulée ».
        let absent = Ligne::de(&changement("absent", None), now);
        assert_eq!(absent.titre, "N'est plus dans l'agenda");
        assert!(!absent.maintenant.contains("annul"));
    }

    #[test]
    fn la_section_echappe_le_texte_du_flux() {
        let ligne = |id: i64| {
            let apres = date("u", "Réseaux - Dupont", "<b>B12</b>", NOW + 14 * H);
            let mut c = changement("change", Some(apres));
            c.id = id;
            c.agenda = "<i>École</i>".into();
            Ligne::de(&c, NOW + 13 * H)
        };
        for rail in [false, true] {
            let section = Section {
                lignes: (1..=5).map(ligne).collect(),
                rail,
                suite: false,
            };
            let html = section.render().unwrap();
            assert!(
                !html.contains("<b>B12") && !html.contains("<i>École"),
                "{html}"
            );
            assert!(html.contains("Ce qui a changé"));
            // Les cinq y sont ; deux derrière « Et 2 autres ».
            assert_eq!(html.matches(">J'ai vu</button>").count(), 5);
            assert!(html.contains("Et 2 autres"));
        }
    }
}
