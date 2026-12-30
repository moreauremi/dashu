//! Le rail du jour (décision de Rémi, 24 décembre 2026) : à droite des pages
//! de l'ordinateur, le cours en cours ou le prochain, la suite de la journée,
//! puis ce qui est à rendre. Replié, une bande de 44 px dit l'heure du
//! cours en tête et ce qui presse. Il se charge après la page, par `GET /widgets/aujourdhui?page=…` ;
//! `layout.html` ne pose que son cadre. Sous 861 px, il n'existe pas.
//!
//! Dans la note d'un moment, il parle de lui : ses autres séances et la
//! prochaine.

use askama::Template;
use axum::response::Response;
use chrono::{Datelike, Days, NaiveDate};
use serde::Deserialize;
use sqlx::SqlitePool;

use super::moment::{self, Note};
use super::{Evenement, Journee, Ligne, TacheDatee, Tete};
use crate::AppState;
use crate::auth::session::Ctx;
use crate::calendar::{changements, ical};
use crate::dashboard::depart;
use crate::spaces::SpaceTag;
use crate::time;
use crate::web::{self, AppResult};

/// Lignes montrées dans chaque liste du rail.
const LIGNES: usize = 3;
/// Tâches de la semaine montrées à côté de l'Agenda.
const TACHES_SEMAINE: usize = 8;
/// La page à côté de laquelle se tient le rail.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Page {
    /// Le rail complet, avec ce qui a changé et la fraîcheur de l'agenda.
    Accueil,
    /// Notes, Fichiers, un moment : le rail complet.
    Autre,
    Note,
    Agenda,
    Taches,
}

impl Page {
    /// `moment` : ce que l'adresse de la page d'un moment dit de lui (`espace=…&debut=…&empreinte=…`).
    fn adresse(self, note: Option<i64>, moment: Option<&str>) -> String {
        let nom = match self {
            Self::Accueil => "accueil",
            Self::Autre => "autre",
            Self::Note => "note",
            Self::Agenda => "agenda",
            Self::Taches => "taches",
        };
        let note = note.map(|id| format!("&note={id}")).unwrap_or_default();
        let moment = moment
            .map(|m| form_urlencoded::byte_serialize(m.as_bytes()).collect::<String>())
            .map(|m| format!("&moment={m}"))
            .unwrap_or_default();
        format!("/widgets/aujourdhui?page={nom}{note}{moment}")
    }
}

/// Le cadre du rail, posé par `layout.html`.
#[derive(Clone)]
pub struct Cadre {
    /// D'où vient son contenu.
    pub src: String,
    /// Replié au départ : le choix du compte, sinon celui de la page.
    pub replie: bool,
    /// Page large (Agenda, Tâches) : il ne la pousse qu'à partir de 1440 px.
    pub large: bool,
}

/// Le rail de cette adresse (sans le préfixe d'espace). `None` : cette page
/// n'en a pas, ou les modules coupés ne lui laissent rien à dire.
pub fn cadre(
    chemin: &str,
    requete: Option<&str>,
    tools: &crate::registry::Shown,
    choix: Option<bool>,
) -> Option<Cadre> {
    let (page, note) = page_de(chemin)?;
    let moment = requete.filter(|_| chemin == "/moment");
    if tools.is_cut("calendar") && (tools.is_cut("tasks") || page == Page::Taches) {
        return None;
    }
    Some(Cadre {
        src: page.adresse(note, moment),
        replie: choix.unwrap_or(false),
        large: matches!(page, Page::Agenda | Page::Taches),
    })
}

fn page_de(chemin: &str) -> Option<(Page, Option<i64>)> {
    let numero = |debut: &str| chemin.strip_prefix(debut)?.parse::<i64>().ok();
    match chemin {
        "/" => Some((Page::Accueil, None)),
        "/files" | "/moment" => Some((Page::Autre, None)),
        "/calendar" => Some((Page::Agenda, None)),
        "/tasks" => Some((Page::Taches, None)),
        _ => numero("/notes/")
            .map(|id| (Page::Note, Some(id)))
            .or_else(|| numero("/files/").map(|_| (Page::Autre, None)))
            .or_else(|| numero("/tasks/").map(|_| (Page::Taches, None))),
    }
}

/// Ni agenda, ni événement, ni tâche, et « Pour commencer » pas encore fermé :
/// il propose déjà l'emploi du temps, le rail n'aurait rien d'autre à dire.
pub async fn compte_neuf(db: &SqlitePool, user: &crate::auth::session::User) -> AppResult<bool> {
    if !user.visite_a_voir {
        return Ok(false);
    }
    Ok(sqlx::query_scalar(
        "SELECT NOT EXISTS (SELECT 1 FROM agendas_vus WHERE user_id = ?1)
            AND NOT EXISTS (SELECT 1 FROM evenements_vus WHERE user_id = ?1)
            AND NOT EXISTS (SELECT 1 FROM tasks
                             WHERE space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1))",
    )
    .bind(user.id)
    .fetch_one(db)
    .await?)
}

/// La note ouverte, si elle tient à un moment.
struct Ouverte {
    id: i64,
    space_id: i64,
    /// L'espace de l'événement, et si c'est une école.
    agenda: (i64, bool),
    nom: String,
    date: NaiveDate,
}

/// La note `id` parmi celles que le compte peut lire. Celle d'un autre compte
/// répond comme une note qui n'existe pas : le rail complet, sans rien en dire.
async fn ouverte(
    db: &SqlitePool,
    ctx: &Ctx,
    notes: &[Note],
    id: i64,
) -> AppResult<Option<Ouverte>> {
    let note = notes.iter().find(|n| n.id == id);
    let Some((note, lien)) = note.and_then(|n| Some((n, n.lien.as_ref()?))) else {
        return Ok(None);
    };
    let agenda = match moment::evenement_de(db, ctx.user.id, note).await? {
        Some(e) => (e.space_id, e.ecole),
        None => (
            note.space_id,
            ctx.space_by_id(note.space_id)
                .is_some_and(|s| s.icon == "school"),
        ),
    };
    Ok(Some(Ouverte {
        id,
        space_id: note.space_id,
        agenda,
        nom: lien.nom(agenda.1),
        date: time::paris_date(lien.debut),
    }))
}

/// Une autre séance : l'identifiant de sa note, et son jour.
struct Seance {
    id: i64,
    jour: String,
}

/// Les séances, de la plus récente à la plus ancienne.
fn seances(mut dates: Vec<(i64, NaiveDate)>, aujourdhui: NaiveDate) -> Vec<Seance> {
    dates.sort_by_key(|&(id, date)| std::cmp::Reverse((date, id)));
    dates
        .into_iter()
        .map(|(id, date)| Seance {
            id,
            jour: moment::jour_dit(date, aujourdhui),
        })
        .collect()
}

/// La prochaine séance du même sujet.
struct Prochain {
    cours: bool,
    jour: String,
    /// « 15:30 – 18:30 · B112 »
    detail: String,
}

/// Le prochain cours de la matière, après le jour de la note.
async fn prochain(
    db: &SqlitePool,
    ctx: &Ctx,
    j: &Journee,
    o: &Ouverte,
) -> AppResult<Option<Prochain>> {
    if ctx.tools.is_cut("calendar") {
        return Ok(None);
    }
    let de = j.now.max(time::day_start(o.date + Days::new(1)));
    Ok(
        moment::prochaine(db, ctx.user.id, &j.sujets, (o.agenda.0, &o.nom), de)
            .await?
            .map(|e| {
                let heures = if e.all_day {
                    "toute la journée".to_string()
                } else {
                    time::span(e.starts_at, e.ends_at)
                };
                Prochain {
                    cours: e.cours(),
                    jour: time::weekday_day_month(time::paris_date(e.starts_at)),
                    detail: match e.lieu() {
                        lieu if lieu.is_empty() => heures,
                        lieu => format!("{heures} · {lieu}"),
                    },
                }
            }),
    )
}

/// La part du cours déjà passée, entre 0 et 1.
fn progression(debut: i64, fin: i64, now: i64) -> f64 {
    if fin <= debut {
        return 1.0;
    }
    ((now - debut) as f64 / (fin - debut) as f64).clamp(0.0, 1.0)
}

/// La ligne du cours en cours ; app.js la fait avancer.
struct Fil {
    debut: i64,
    fin: i64,
    /// « 39.4% »
    part: String,
    de: String,
    a: String,
}

/// « Maintenant ».
struct Maintenant {
    tete: Tete,
    fil: Option<Fil>,
    seances: Vec<Seance>,
    /// La note ouverte est celle de ce cours.
    ici: bool,
    /// La page ouverte est celle de ce moment : elle a déjà ses boutons.
    sa_page: bool,
    /// La page parle d'un autre cours : une ligne suffit.
    compact: bool,
    /// Proposer de créer sa note : aujourd'hui et demain seulement.
    creer: bool,
    /// Le cours est un autre jour.
    second: bool,
}

impl Maintenant {
    /// Le bouton de la note ; secondaire pour un autre jour.
    fn bouton(&self) -> &'static str {
        if self.second {
            "btn"
        } else {
            "btn btn-primary"
        }
    }
}

/// Une liste de cours : « Ta journée », « Demain » ou « Aujourd'hui, terminé ».
#[derive(Default)]
struct Suite {
    titre: String,
    lignes: Vec<Ligne>,
    /// « Et 3 autres, jusqu'à 21:00 »
    plus: String,
    /// Cours finis, montrés avec leur note.
    finis: bool,
}

/// Ce que la bande du rail replié dit du cours en tête : un mot et une heure.
struct Bref {
    mot: &'static str,
    heure: String,
    en_cours: bool,
}

#[derive(Template)]
#[template(path = "dashboard/_rail.html")]
struct Rail {
    src: String,
    /// L'instant où le rail change tout seul (début ou fin du cours en tête,
    /// minuit au plus tard) : app.js le recharge alors, une fois.
    recharge: i64,
    date: String,
    /// « Aujourd'hui : Bloc 2, en cours jusqu'à 18:30. »
    dit: String,
    /// Sur l'Accueil seulement.
    changements: Option<changements::Section>,
    /// « Agenda mis à jour il y a 12 min », sur l'Accueil seulement.
    maj: String,
    maintenant: Option<Maintenant>,
    /// Sans cours en tête : l'invitation, ou « Rien d'autre à venir ».
    vide: bool,
    /// L'adresse de Perso, quand la journée est là-bas.
    perso: Option<String>,
    sources: bool,
    notes: bool,
    agenda_outil: bool,
    suites: Vec<Suite>,
    /// « 3 cours terminés aujourd'hui », et ces cours.
    finis: Option<(String, Vec<Ligne>)>,
    /// La note d'un cours est ouverte : ses autres séances, et le prochain.
    cours: Option<(String, Vec<Seance>, Option<Prochain>)>,
    bref: Option<Bref>,
    rendre: Option<ARendre>,
}

/// « Fin 15:30 » pendant un cours, « Début 13:30 » avant ; rien pour un autre jour.
fn bref(tete: Option<&Evenement>, j: &Journee) -> Option<Bref> {
    let e = tete.filter(|e| !e.all_day && e.starts_at < j.demain)?;
    let en_cours = e.starts_at <= j.now;
    let (mot, heure) = if en_cours {
        ("Fin", e.ends_at)
    } else {
        ("Début", e.starts_at)
    };
    Some(Bref {
        mot,
        heure: time::hm(heure),
        en_cours,
    })
}

/// « 3 cours terminés aujourd'hui », « 1 cours et 2 événements terminés »
pub(super) fn finis(lignes: &[Ligne], aujourdhui: bool) -> String {
    let cours = lignes.iter().filter(|l| l.cours).count();
    let autres = lignes.len() - cours;
    let s = |n: usize| if n > 1 { "s" } else { "" };
    let quoi = match (cours, autres) {
        (c, 0) => format!("{c} cours"),
        (0, e) => format!("{e} événement{}", s(e)),
        (c, e) => format!("{c} cours et {e} événement{}", s(e)),
    };
    let fin = if aujourdhui { " aujourd'hui" } else { "" };
    format!("{quoi} terminé{}{fin}", s(lignes.len()))
}

/// `GET /widgets/aujourdhui?page=…&note=…` : le contenu du rail.
pub(super) async fn fragment(
    state: &AppState,
    ctx: &Ctx,
    page: Page,
    note: Option<i64>,
    moment: Option<&str>,
) -> AppResult<Response> {
    let db = &state.db;
    let note = note.filter(|_| page == Page::Note);
    let j = Journee::lire(db, ctx, note.is_some()).await?;
    let ouverte = match note {
        Some(id) => ouverte(db, ctx, &j.notes, id).await?,
        None => None,
    };
    let agenda = !ctx.tools.is_cut("calendar");

    let en_tete = j.en_tete();
    let maintenant = en_tete.map(|e| Maintenant {
        sa_page: moment
            .is_some_and(|m| m == moment::requete(e.space_id, e.starts_at, &e.title, e.autre())),
        ..maintenant(ctx, &j, e, ouverte.as_ref())
    });
    let mut suites = Vec::new();
    let mut termines = None;
    if page != Page::Agenda && ouverte.is_none() {
        let tete_du_jour = en_tete.is_some_and(|e| e.starts_at < j.demain);
        let (passes, reste) = j.partage();
        let ensuite = j.ensuite(db, ctx, &reste).await?;
        if !reste.is_empty() {
            suites.push(Suite {
                titre: "Ta journée".into(),
                lignes: j.lignes(ctx, &reste[..reste.len().min(LIGNES)]),
                plus: autres(&reste),
                ..Suite::default()
            });
        }
        if let Some(e) = &ensuite {
            suites.push(Suite {
                titre: time::relative_day(time::paris_date(e.starts_at), j.aujourdhui),
                lignes: j.lignes(ctx, &[e]),
                ..Suite::default()
            });
        }
        if !passes.is_empty() {
            let lignes = j.lignes(ctx, &passes);
            if tete_du_jour {
                termines = Some((finis(&lignes, reste.is_empty()), lignes));
            } else {
                suites.push(Suite {
                    titre: "Aujourd'hui, terminé".into(),
                    lignes,
                    finis: true,
                    ..Suite::default()
                });
            }
        }
    }
    let cours = match &ouverte {
        Some(o) => {
            let memes = j.sujets.du_sujet(&j.notes, o.space_id, o.agenda, &o.nom);
            let ici = maintenant.as_ref().filter(|m| m.ici);
            // Une note préparée pour plus tard n'est pas « d'avant ».
            let memes = memes
                .into_iter()
                .filter(|(n, jour)| n.id != o.id && (ici.is_none() || *jour <= o.date));
            let titre = match ici {
                Some(m) if m.tete.ligne.cours => "Séances d'avant de ce cours".to_string(),
                Some(_) => "Les fois d'avant".to_string(),
                None => format!("Autres séances de {}", ical::titre_d_avant(&o.nom)),
            };
            Some((
                titre,
                seances(memes.map(|(n, jour)| (n.id, jour)).collect(), j.aujourdhui),
                prochain(db, ctx, &j, o).await?,
            ))
        }
        None => None,
    };
    // La page Tâches montre déjà ce qui est à rendre.
    let rendre = if ctx.tools.is_cut("tasks") || page == Page::Taches {
        None
    } else {
        let portee = match page {
            Page::Agenda => Portee::Semaine,
            _ if ouverte.is_some() => Portee::Presse,
            _ => Portee::Jour,
        };
        Some(a_rendre(db, ctx, portee, false).await?)
    };
    let (changements, maj) = if page == Page::Accueil {
        (
            changements::section(state, ctx, j.now, true).await?,
            super::fraicheur(db, ctx, j.now).await?,
        )
    } else {
        (None, String::new())
    };
    Ok(web::html(Rail {
        changements,
        maj,
        src: page.adresse(note, moment),
        recharge: recharge(en_tete, &j),
        date: time::date_short(j.aujourdhui),
        dit: match &maintenant {
            Some(m) => format!(
                "Aujourd'hui\u{a0}: {}, {}.",
                m.tete.ligne.nom,
                minuscule(&m.tete.quand).replace(" · ", " ")
            ),
            None => "Aujourd'hui.".into(),
        },
        vide: maintenant.is_none()
            && agenda
            && (j.sources || !depart::propose_l_agenda(state, ctx).await?),
        maintenant,
        perso: if agenda && !j.sources {
            super::journee_dans_perso(db, ctx, "/").await?
        } else {
            None
        },
        sources: j.sources,
        notes: !ctx.tools.is_cut("notes"),
        agenda_outil: ctx.tools.is_shown("calendar"),
        suites,
        finis: termines,
        cours,
        bref: bref(en_tete, &j),
        rendre,
    }))
}

/// Le rail change à la fin du cours en tête, au début d'un cours (même pendant un autre), et à minuit.
fn recharge(tete: Option<&Evenement>, j: &Journee) -> i64 {
    j.jour
        .iter()
        .filter(|e| !e.all_day)
        .chain(tete)
        .map(|e| e.starts_at)
        .chain(tete.map(|e| e.ends_at))
        .filter(|t| *t > j.now)
        .fold(j.demain, i64::min)
}

/// « En cours · … » dans une phrase : « en cours · … »
fn minuscule(texte: &str) -> String {
    let mut lettres = texte.chars();
    lettres
        .next()
        .map(|c| c.to_lowercase().chain(lettres).collect())
        .unwrap_or_default()
}

/// « Et 3 autres, jusqu'à 21:00 » ; vide si tout tient.
fn autres(reste: &[&Evenement]) -> String {
    let caches = reste.get(LIGNES..).unwrap_or_default();
    let fin = caches
        .iter()
        .filter(|e| !e.all_day)
        .map(|e| e.ends_at)
        .max();
    let fin = fin.map_or(String::new(), |t| format!(", jusqu'à {}", time::hm(t)));
    match caches.len() {
        0 => String::new(),
        1 => format!("Et 1 autre{fin}"),
        n => format!("Et {n} autres{fin}"),
    }
}

fn maintenant(ctx: &Ctx, j: &Journee, e: &Evenement, ouverte: Option<&Ouverte>) -> Maintenant {
    let tete = j.tete(ctx, e);
    let ici = ouverte.is_some_and(|o| tete.ligne.note == Some(o.id));
    let jour = time::paris_date(e.starts_at);
    Maintenant {
        fil: tete.ligne.en_cours.then(|| Fil {
            debut: e.starts_at,
            fin: e.ends_at,
            part: format!("{:.1}%", progression(e.starts_at, e.ends_at, j.now) * 100.0),
            de: time::hm(e.starts_at),
            a: time::hm(e.ends_at),
        }),
        seances: seances(tete.notes.clone(), j.aujourdhui),
        ici,
        sa_page: false,
        compact: ouverte.is_some() && !ici,
        creer: jour <= j.aujourdhui + Days::new(1),
        second: jour > j.aujourdhui,
        tete,
    }
}

/// Ce que « À faire » montre, selon la page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Portee {
    /// Trois tâches au plus.
    Jour,
    /// Dans la note d'un cours : en retard et aujourd'hui seulement.
    Presse,
    /// À côté de l'Agenda : la semaine, jour par jour.
    Semaine,
}

impl Portee {
    /// La valeur de `?vue=` d'une case du rail (`POST /tasks/{id}/toggle`).
    pub fn lire(vue: &str) -> Option<Self> {
        [Self::Jour, Self::Presse, Self::Semaine]
            .into_iter()
            .find(|p| p.vue() == vue)
    }

    fn vue(self) -> &'static str {
        match self {
            Self::Jour => "rail",
            Self::Presse => "rail-note",
            Self::Semaine => "rail-agenda",
        }
    }
}

struct Tache {
    id: i64,
    title: String,
    done: bool,
    quand: String,
    /// `is-late`, `is-today` ou rien.
    classe: &'static str,
    space: Option<SpaceTag>,
}

struct Groupe {
    /// « En retard », « Aujourd'hui », « vendredi 25 » ; vide : pas de titre.
    titre: String,
    retard: bool,
    taches: Vec<Tache>,
}

#[derive(Template)]
#[template(path = "dashboard/_rail_taches.html")]
struct ARendre {
    titre: &'static str,
    vue: &'static str,
    groupes: Vec<Groupe>,
    /// « Voir les 3 autres tâches » ; vide si tout est montré.
    plus: String,
    /// Rien à montrer : « Rien à faire cette semaine. »
    rien: &'static str,
    bouclee: bool,
    outil: bool,
    /// En retard ou pour aujourd'hui : le nombre du rail replié.
    urgent: usize,
    retard: bool,
    /// Réponse d'une case cochée : le nombre du rail replié suit.
    oob: bool,
}

/// « À faire » seul, après avoir coché une tâche.
pub(in crate::dashboard) async fn section(
    db: &SqlitePool,
    ctx: &Ctx,
    portee: Portee,
) -> AppResult<Response> {
    Ok(web::html(a_rendre(db, ctx, portee, true).await?))
}

async fn a_rendre(db: &SqlitePool, ctx: &Ctx, portee: Portee, oob: bool) -> AppResult<ARendre> {
    let aujourdhui = time::paris_date(time::now());
    let dimanche = time::monday_of(aujourdhui) + Days::new(6);
    let jusqu_a = match portee {
        Portee::Semaine => dimanche + Days::new(7),
        _ => aujourdhui + Days::new(7),
    };
    let rows = super::taches_datees(db, ctx, aujourdhui, jusqu_a).await?;
    let presse = |r: &&TacheDatee| !r.3 && r.4 <= aujourdhui;
    let urgent = rows.iter().filter(presse).count();
    let retard = rows.iter().any(|r| !r.3 && r.4 < aujourdhui);
    let bouclee = super::bouclee(&rows, aujourdhui);
    let dues = rows.iter().filter(|r| !r.3).count();

    let (groupes, plus) = if portee == Portee::Semaine {
        let semaine: Vec<TacheDatee> = rows
            .into_iter()
            .filter(|r| !r.3 && r.4 <= dimanche)
            .collect();
        let plus = match (
            semaine.len().saturating_sub(TACHES_SEMAINE),
            dues - semaine.len(),
        ) {
            (0, 0) => String::new(),
            (0, 1) => "1 autre la semaine prochaine".into(),
            (0, n) => format!("{n} autres la semaine prochaine"),
            (n, _) => voir(n),
        };
        (par_jour(ctx, aujourdhui, semaine), plus)
    } else {
        // Les tâches cochées viennent en dernier ; tout fait, en premier.
        let mut choix: Vec<TacheDatee> = rows
            .into_iter()
            .filter(|r| portee == Portee::Jour || r.3 || r.4 <= aujourdhui)
            .collect();
        if bouclee {
            choix.sort_by_key(|r| !r.3);
        }
        choix.truncate(LIGNES);
        let plus = voir(dues - choix.iter().filter(|r| !r.3).count());
        let taches: Vec<Tache> = choix
            .into_iter()
            .map(|r| tache(ctx, aujourdhui, r))
            .collect();
        let groupe = Groupe {
            titre: String::new(),
            retard: false,
            taches,
        };
        (
            Vec::from_iter((!groupe.taches.is_empty()).then_some(groupe)),
            plus,
        )
    };
    Ok(ARendre {
        titre: if portee == Portee::Semaine {
            "À faire cette semaine"
        } else {
            "À faire"
        },
        vue: portee.vue(),
        rien: if portee == Portee::Presse && dues > 0 {
            "Rien à faire aujourd'hui."
        } else {
            "Rien à faire cette semaine."
        },
        groupes,
        plus,
        bouclee,
        outil: ctx.tools.is_shown("tasks"),
        urgent,
        retard,
        oob,
    })
}

fn voir(n: usize) -> String {
    match n {
        0 => String::new(),
        1 => "Voir l'autre tâche".into(),
        n => format!("Voir les {n} autres tâches"),
    }
}

fn tache(ctx: &Ctx, aujourdhui: NaiveDate, row: TacheDatee) -> Tache {
    let t = super::tache(ctx, aujourdhui, row);
    Tache {
        id: t.id,
        title: t.title,
        done: t.done,
        quand: t.quand,
        classe: if t.retard {
            "is-late"
        } else if t.aujourdhui && !t.done {
            "is-today"
        } else {
            ""
        },
        space: t.space,
    }
}

/// Les tâches de la semaine (triées par date) sous le jour de chacune.
fn par_jour(ctx: &Ctx, aujourdhui: NaiveDate, rows: Vec<TacheDatee>) -> Vec<Groupe> {
    let mut groupes: Vec<Groupe> = Vec::new();
    for row in rows.into_iter().take(TACHES_SEMAINE) {
        let jour = row.4;
        let retard = jour < aujourdhui;
        let titre = if retard {
            "En retard".to_string()
        } else if jour == aujourdhui {
            "Aujourd'hui".into()
        } else {
            format!("{} {}", time::weekday(jour.weekday()), jour.day())
        };
        let mut t = tache(ctx, aujourdhui, row);
        // Le titre du groupe dit déjà le jour.
        t.quand = if retard {
            time::relative_day(jour, aujourdhui).to_lowercase()
        } else {
            String::new()
        };
        match groupes.last_mut().filter(|g| g.titre == titre) {
            Some(groupe) => groupe.taches.push(t),
            None => groupes.push(Groupe {
                titre,
                retard,
                taches: vec![t],
            }),
        }
    }
    groupes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jour(annee: i32, mois: u32, jour: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(annee, mois, jour).unwrap()
    }

    #[test]
    fn les_seances_vont_de_la_plus_recente_a_la_plus_ancienne() {
        let notes = vec![
            (1, jour(2026, 12, 10)),
            (2, jour(2026, 12, 24)),
            (3, jour(2025, 9, 3)),
        ];
        let liste = seances(notes, jour(2026, 12, 24));
        let dit: Vec<_> = liste.iter().map(|s| (s.id, s.jour.as_str())).collect();
        assert_eq!(
            dit,
            [
                (2, "jeudi 24 décembre"),
                (1, "jeudi 10 décembre"),
                (3, "mercredi 3 septembre 2025")
            ]
        );
    }

    #[test]
    fn le_rail_se_recharge_au_prochain_changement() {
        let evenement = |starts_at, ends_at, all_day| Evenement {
            space_id: 1,
            title: "Cours".into(),
            location: String::new(),
            starts_at,
            ends_at,
            all_day,
            event_id: None,
            auteur: None,
            ecole: true,
            fil: 1,
        };
        let au = |now, jour: Vec<Evenement>| {
            let j = Journee {
                now,
                aujourdhui: NaiveDate::from_ymd_opt(2026, 12, 24).unwrap(),
                demain: 1000,
                jour,
                suivant: None,
                sources: true,
                notes: Vec::new(),
                sujets: Default::default(),
            };
            recharge(j.en_tete(), &j)
        };
        let long = evenement(100, 900, false);
        let court = evenement(500, 600, false);
        assert_eq!(au(50, vec![long.clone(), court.clone()]), 100);
        // Pendant le long, le début du court compte.
        assert_eq!(au(200, vec![long.clone(), court.clone()]), 500);
        assert_eq!(au(550, vec![long.clone(), court.clone()]), 600);
        assert_eq!(au(700, vec![long, court]), 900);
        assert_eq!(au(200, vec![evenement(0, 1000, true)]), 1000);
        assert_eq!(au(200, Vec::new()), 1000);
    }

    #[test]
    fn la_progression_reste_entre_0_et_1() {
        assert_eq!(progression(100, 200, 150), 0.5);
        assert_eq!(progression(100, 200, 50), 0.0);
        assert_eq!(progression(100, 200, 900), 1.0);
        assert_eq!(progression(100, 100, 100), 1.0);
    }

    #[test]
    fn les_cours_finis_tiennent_en_une_ligne() {
        let ligne = |cours| Ligne {
            heure: String::new(),
            nom: String::new(),
            lieu: String::new(),
            space: None,
            en_cours: false,
            fini: true,
            journee: false,
            cours,
            space_id: 1,
            debut: 0,
            empreinte: String::new(),
            moment: String::new(),
            note: None,
        };
        assert_eq!(
            finis(&[ligne(true), ligne(true)], true),
            "2 cours terminés aujourd'hui"
        );
        assert_eq!(finis(&[ligne(true)], false), "1 cours terminé");
        assert_eq!(
            finis(&[ligne(true), ligne(false)], false),
            "1 cours et 1 événement terminés"
        );
    }

    #[test]
    fn la_bande_dit_la_fin_ou_le_debut_du_cours_d_aujourd_hui() {
        let minuit = time::day_start(jour(2026, 12, 24));
        let a = |heure: i64| minuit + heure * 3600;
        let vu = |now, debut, fin, all_day| {
            let j = Journee {
                now,
                aujourdhui: jour(2026, 12, 24),
                demain: a(24),
                jour: Vec::new(),
                suivant: None,
                sources: true,
                notes: Vec::new(),
                sujets: Default::default(),
            };
            let e = Evenement {
                space_id: 1,
                title: "Cours".into(),
                location: String::new(),
                starts_at: debut,
                ends_at: fin,
                all_day,
                event_id: None,
                auteur: None,
                ecole: true,
                fil: 1,
            };
            bref(Some(&e), &j).map(|b| format!("{} {} {}", b.mot, b.heure, b.en_cours))
        };
        assert_eq!(vu(a(9), a(8), a(10), false).unwrap(), "Fin 10:00 true");
        assert_eq!(vu(a(9), a(13), a(15), false).unwrap(), "Début 13:00 false");
        // Demain, ou toute la journée : la bande n'en dit rien.
        assert_eq!(vu(a(9), a(32), a(34), false), None);
        assert_eq!(vu(a(9), a(0), a(24), true), None);
    }

    #[test]
    fn chaque_page_a_son_rail_ou_aucun() {
        assert_eq!(page_de("/"), Some((Page::Accueil, None)));
        assert_eq!(page_de("/notes/12"), Some((Page::Note, Some(12))));
        assert_eq!(page_de("/files/3"), Some((Page::Autre, None)));
        assert_eq!(page_de("/calendar"), Some((Page::Agenda, None)));
        for sans in [
            "/settings",
            "/messages",
            "/revisions",
            "/tableaux",
            "/tools",
            "/aide",
            "/plus",
            "/notes/new",
            "/notes/12/live",
            "/app/notes/12",
            "/calendar/ajouter",
        ] {
            assert_eq!(page_de(sans), None, "{sans}");
        }
    }

    #[test]
    fn la_portee_se_relit_depuis_l_adresse() {
        for portee in [Portee::Jour, Portee::Presse, Portee::Semaine] {
            assert_eq!(Portee::lire(portee.vue()), Some(portee));
        }
        assert_eq!(Portee::lire("jour"), None);
    }
}
