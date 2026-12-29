//! L'Accueil du téléphone, « Aujourd'hui » (décision de Rémi, 24 décembre
//! 2026) : le cours en cours ou le prochain, la journée, chaque cours avec sa
//! note, ce qui est à rendre, puis les dernières notes. Sous 861 px, il prend la place des widgets
//! tant que l'espace garde la disposition par défaut (voir [`super::layout`]) ;
//! l'ordinateur ne l'affiche ni ne le demande. Il a le rail ([`rail`]), qui lit
//! les mêmes données par la même route.
//!
//! La note d'un moment tient à lui par un lien en base ([`moment`]) : renommée,
//! elle est toujours trouvée. Une note d'avant ces liens, reconnue à son titre
//! « nom – date » ([`titre_de_note`]), reçoit le sien dès qu'elle est vue.

pub mod moment;
pub mod rail;

use askama::Template;
use axum::extract::{Query, State};
use axum::response::Response;
use chrono::{Datelike, Days, NaiveDate, Timelike};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::AppState;
use crate::auth::session::Ctx;
use crate::calendar::courbe::{self, Courbe};
use crate::calendar::{self, changements, ical};
use crate::spaces::SpaceTag;
use crate::time;
use crate::web::{self, AppResult};
use moment::{Note, Sujets};

/// Tâches montrées dans « À faire » ; les suivantes sont dans Tâches.
const TACHES_MAX: usize = 8;
/// « Dernières notes », au plus ; dashboard.js en cache si l'écran manque de hauteur.
const DERNIERES_MAX: i64 = 3;
/// Notes des autres séances montrées au plus.
const NOTES_MAX: usize = 20;
/// Entre le nom et la date, dans le titre d'une note de cours.
const SEPARATEUR: &str = " – ";

/// Ce que le téléphone et le rail lisent d'abord.
struct Journee {
    now: i64,
    aujourdhui: NaiveDate,
    /// Minuit prochain.
    demain: i64,
    jour: Vec<Evenement>,
    /// Le prochain, un autre jour ; cherché quand la journée est finie.
    suivant: Option<Evenement>,
    /// Il y a un agenda ou un événement, même passé.
    sources: bool,
    notes: Vec<Note>,
    sujets: Sujets,
}

/// Un cours (flux iCal) ou un événement de l'Agenda.
#[derive(Clone, sqlx::FromRow)]
pub(crate) struct Evenement {
    space_id: i64,
    title: String,
    location: String,
    starts_at: i64,
    ends_at: i64,
    all_day: bool,
    /// Créé dans Survol ; `None` : reçu par un lien iCal.
    event_id: Option<i64>,
    /// Qui l'a créé, s'il est à un autre membre du groupe.
    auteur: Option<String>,
    /// Dans un espace d'école.
    ecole: bool,
    /// L'espace où naissent, et où se cherchent, la note et les tâches du moment.
    fil: i64,
}

impl Evenement {
    /// Un vrai cours : l'emploi du temps reçu dans un espace d'école.
    fn cours(&self) -> bool {
        self.ecole && self.event_id.is_none()
    }

    fn nom(&self) -> String {
        moment::nom(&self.title, self.ecole)
    }

    /// L'événement d'un autre membre, montré au groupe.
    fn autre(&self) -> Option<i64> {
        self.event_id.filter(|_| self.auteur.is_some())
    }

    fn lieu(&self) -> String {
        calendar::events::lieu_et_auteur(self.location.clone(), self.auteur.as_deref())
    }
}

/// Les événements du compte `?1` qui répondent à `$suite` (la vue `agenda_items` est `e`).
/// `fil` : l'espace de l'événement. Pour une date du groupe (son agenda, ou
/// l'événement d'un autre), chez soi : École
/// si personne d'autre n'y est, sinon Perso. Personne n'écrit au milieu du
/// groupe sans l'avoir choisi.
macro_rules! evenement {
    ($suite:literal) => {
        concat!(
            "SELECT e.space_id, e.title, COALESCE(e.location, '') AS location, e.starts_at, e.ends_at,
                    e.all_day, e.event_id, e.auteur, s.icon = 'school' AS ecole,
                    CASE WHEN e.partagee THEN COALESCE(
                        (SELECT m.id FROM spaces m
                          WHERE m.user_id = ?1 AND m.slug = 'ecole' AND m.archived_at IS NULL AND m.deleted_at IS NULL
                            AND NOT EXISTS (SELECT 1 FROM space_members p WHERE p.space_id = m.id)),
                        (SELECT m.id FROM spaces m WHERE m.user_id = ?1 AND m.slug = 'perso'))
                    ELSE e.space_id END AS fil
             FROM agenda_items e JOIN spaces s ON s.id = e.space_id
             WHERE e.user_id = ?1 AND ",
            $suite
        )
    };
}
use evenement;

/// Une ligne de la journée.
struct Ligne {
    /// « 08:30 », vide pour une journée entière.
    heure: String,
    nom: String,
    lieu: String,
    /// Perso : l'espace d'un cours venu d'ailleurs.
    space: Option<SpaceTag>,
    en_cours: bool,
    fini: bool,
    journee: bool,
    cours: bool,
    /// Ce qui désigne le cours pour créer sa note.
    space_id: i64,
    debut: i64,
    empreinte: String,
    note: Option<i64>,
    /// L'adresse de sa page.
    moment: String,
}

/// Le cours en tête.
struct Tete {
    /// « En cours · jusqu'à 15:30 », « Ensuite · 13:30 – 15:30 »
    quand: String,
    ligne: Ligne,
    /// Les notes des séances d'avant : (identifiant, jour).
    notes: Vec<(i64, NaiveDate)>,
}

struct Tache {
    id: i64,
    title: String,
    done: bool,
    /// « en retard · hier », « aujourd'hui », « demain », « lun. 28 déc. »
    quand: String,
    retard: bool,
    aujourdhui: bool,
    space: Option<SpaceTag>,
}

/// Une ligne de « Dernières notes ».
struct NoteRecente {
    id: i64,
    nom: String,
    /// « il y a 8 min » ; dans un groupe, « Sarah · il y a 2 h » pour la note d'un autre.
    detail: String,
    /// Perso : l'espace d'une note venue d'ailleurs.
    space: Option<SpaceTag>,
}

#[derive(Template)]
#[template(path = "dashboard/_a_rendre.html")]
struct ARendre {
    taches: Vec<Tache>,
    /// Tâches à rendre qui ne tiennent pas dans la liste.
    reste: usize,
    /// Plus rien en retard ni pour aujourd'hui, et une tâche au moins cochée.
    bouclee: bool,
    /// Tâches est affiché dans cet espace.
    outil: bool,
}

#[derive(Template)]
#[template(path = "dashboard/_aujourdhui.html")]
struct Aujourdhui {
    /// « Bonjour Camille. » ; vide sans prénom.
    salut: String,
    /// « 3 cours aujourd'hui » ; vide sans agenda.
    resume: String,
    /// `None` : l'Agenda n'est pas affiché ici, ou rien à dessiner sans agenda.
    courbe: Option<Courbe>,
    changements: Option<changements::Section>,
    /// « Agenda mis à jour il y a 12 min » ; vide sans agenda reçu par lien.
    maj: String,
    tete: Option<Tete>,
    /// Ce qui suit le cours en tête : « Ta journée », puis « Demain ».
    suites: Vec<(String, Vec<Ligne>)>,
    /// « 1 cours terminé », et ces cours.
    finis: Option<(String, Vec<Ligne>)>,
    /// Le module Agenda est allumé, et affiché dans cet espace.
    agenda: bool,
    agenda_outil: bool,
    /// Il y a un agenda ou un événement à montrer.
    sources: bool,
    /// Sans agenda : « Pour commencer », au-dessus, propose déjà d'en ajouter un.
    deja_propose: bool,
    /// L'adresse de Perso, quand la journée est là-bas (voir [`journee_dans_perso`]).
    perso: Option<String>,
    notes: bool,
    /// `None` : le module Tâches est coupé.
    a_rendre: Option<ARendre>,
    dernieres: Vec<NoteRecente>,
    /// Notes est affiché dans cet espace : « Voir dans Fichiers » y mène.
    notes_outil: bool,
}

/// Les événements de l'espace actif (de tous depuis Perso, comme l'Agenda) qui
/// touchent `[de, a[`, dans l'ordre. `journees` : avec les journées entières.
async fn evenements(
    db: &SqlitePool,
    ctx: &Ctx,
    (de, a): (i64, i64),
    journees: bool,
    limite: i64,
) -> AppResult<Vec<Evenement>> {
    Ok(sqlx::query_as(evenement!(
        "(?3 AND NOT e.doublon AND e.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR e.space_id = ?2)
             AND e.ends_at > ?4 AND e.starts_at < ?5 AND (?6 OR e.all_day = 0)
           ORDER BY e.all_day DESC, e.starts_at, e.ends_at
           LIMIT ?7"
    ))
    .bind(ctx.user.id)
    .bind(ctx.active.id)
    .bind(calendar::is_overview(&ctx.active))
    .bind(de)
    .bind(a)
    .bind(journees)
    .bind(limite)
    .fetch_all(db)
    .await?)
}

/// Le premier événement à une heure depuis `de`. Le mois d'abord : sans borne,
/// toutes les dates à venir sont lues et triées.
async fn premier(db: &SqlitePool, ctx: &Ctx, de: i64) -> AppResult<Option<Evenement>> {
    for a in [de + 31 * 86_400, i64::MAX] {
        if let Some(e) = evenements(db, ctx, (de, a), false, 1).await?.pop() {
            return Ok(Some(e));
        }
    }
    Ok(None)
}

/// Un cours (ou un événement à une heure) aujourd'hui dans cet espace : de quoi
/// montrer la journée avant « Pour commencer » sur le téléphone.
pub(super) async fn a_un_cours(db: &SqlitePool, ctx: &Ctx) -> AppResult<bool> {
    if ctx.tools.is_cut("calendar") {
        return Ok(false);
    }
    let aujourdhui = time::paris_date(time::now());
    let jour = (
        time::day_start(aujourdhui),
        time::day_start(aujourdhui + Days::new(1)),
    );
    Ok(!evenements(db, ctx, jour, false, 1).await?.is_empty())
}

/// La matière d'un cours : son titre sans l'enseignant ni la salle.
fn matiere(titre: &str) -> String {
    court(ical::subject(titre))
}

/// Un nom sur une ligne, assez court pour laisser la date dans le titre.
fn court(nom: &str) -> String {
    let nom = court_ou_vide(nom);
    if nom.is_empty() {
        "Cours".to_string()
    } else {
        nom
    }
}

fn court_ou_vide(texte: &str) -> String {
    let texte = texte.split_whitespace().collect::<Vec<_>>().join(" ");
    let court: String = texte.chars().take(150).collect();
    court.trim_end().to_string()
}

/// « CEJM – 24 décembre 2026 » : le titre de la note d'un moment ce jour-là.
fn titre_de_note(nom: &str, jour: NaiveDate) -> String {
    format!("{nom}{SEPARATEUR}{} {}", time::day_month(jour), jour.year())
}

fn ligne(ctx: &Ctx, notes: &[Note], e: Evenement, now: i64) -> Ligne {
    let nom = e.nom();
    Ligne {
        note: moment::note_de(notes, &e).map(|n| n.id),
        moment: moment::adresse(e.space_id, e.starts_at, &e.title, e.autre()),
        cours: e.cours(),
        heure: if e.all_day {
            String::new()
        } else {
            time::hm(e.starts_at)
        },
        lieu: e.lieu(),
        space: ctx.tag_of(e.space_id),
        en_cours: !e.all_day && e.starts_at <= now && e.ends_at > now,
        fini: e.ends_at <= now,
        journee: e.all_day,
        space_id: e.space_id,
        debut: e.starts_at,
        empreinte: moment::empreinte(&e.title),
        nom,
    }
}

/// « Bonjour Camille. », « Bonsoir Camille. » dès 18 h à Paris ; vide sans prénom.
pub(super) fn salutation(prenom: &str, now: i64) -> String {
    let prenom = prenom.trim();
    if prenom.is_empty() {
        return String::new();
    }
    // La démo est une page écrite d'avance : l'heure de sa fabrication ne dit rien.
    let mot = if crate::DEMO || time::paris(now).hour() < 18 {
        "Bonjour"
    } else {
        "Bonsoir"
    };
    format!("{mot} {prenom}.")
}

/// « 3 cours et 1 événement aujourd'hui »
fn resume(cours: usize, evenements: usize) -> String {
    let s = |n: usize| if n > 1 { "s" } else { "" };
    match (cours, evenements) {
        (0, 0) => "Rien de prévu aujourd'hui".to_string(),
        (c, 0) => format!("{c}\u{a0}cours aujourd'hui"),
        (0, e) => format!("{e} événement{} aujourd'hui", s(e)),
        (c, e) => format!("{c}\u{a0}cours et {e} événement{} aujourd'hui", s(e)),
    }
}

impl Journee {
    /// `note_ouverte` : les notes sont lues même sans cours à montrer.
    async fn lire(db: &SqlitePool, ctx: &Ctx, note_ouverte: bool) -> AppResult<Self> {
        let now = time::now();
        let aujourdhui = time::paris_date(now);
        let demain = time::day_start(aujourdhui + Days::new(1));
        let mut jour = Vec::new();
        let mut suivant = None;
        let mut sources = false;
        if !ctx.tools.is_cut("calendar") {
            jour = evenements(db, ctx, (time::day_start(aujourdhui), demain), true, 50).await?;
            if !jour.iter().any(|e| !e.all_day && e.ends_at > now) {
                suivant = premier(db, ctx, demain).await?;
            }
            sources = !jour.is_empty() || suivant.is_some() || a_un_agenda(db, ctx).await?;
        }
        let cours = !jour.is_empty() || suivant.is_some();
        let notes = if !ctx.tools.is_cut("notes") && (cours || note_ouverte) {
            moment::notes(db, ctx).await?
        } else {
            Vec::new()
        };
        for e in &jour {
            if let Some(note) = moment::note_de(&notes, e) {
                moment::adopter(db, ctx, note, e).await;
            }
        }
        Ok(Self {
            now,
            aujourdhui,
            demain,
            jour,
            suivant,
            sources,
            notes,
            sujets: Sujets::lire(db, ctx.user.id).await?,
        })
    }

    /// En tête : le cours en cours commencé le plus tard, sinon le prochain.
    fn en_tete(&self) -> Option<&Evenement> {
        let horaire = |e: &&Evenement| !e.all_day && e.ends_at > self.now;
        self.jour
            .iter()
            .filter(horaire)
            .filter(|e| e.starts_at <= self.now)
            .max_by_key(|e| e.starts_at)
            .or_else(|| self.jour.iter().find(horaire))
            .or(self.suivant.as_ref())
    }

    /// La journée sans le cours en tête, qui a déjà sa carte : ce qui est fini,
    /// puis ce qui reste, journées entières comprises.
    fn partage(&self) -> (Vec<&Evenement>, Vec<&Evenement>) {
        let en_tete = self.en_tete();
        self.jour
            .iter()
            .filter(|e| !en_tete.is_some_and(|t| std::ptr::eq(*e, t)))
            .partition(|e| !e.all_day && e.ends_at <= self.now)
    }

    /// Plus rien d'autre à heure fixe aujourd'hui : le premier cours d'après.
    async fn ensuite(
        &self,
        db: &SqlitePool,
        ctx: &Ctx,
        reste: &[&Evenement],
    ) -> AppResult<Option<Evenement>> {
        let tete_du_jour = self.en_tete().is_some_and(|e| e.starts_at < self.demain);
        if !tete_du_jour || reste.iter().any(|e| !e.all_day) {
            return Ok(None);
        }
        // Un cours en tête qui passe minuit n'est pas le suivant.
        let suivant = premier(db, ctx, self.demain).await?;
        Ok(suivant.filter(|e| e.starts_at >= self.demain))
    }

    fn lignes(&self, ctx: &Ctx, evenements: &[&Evenement]) -> Vec<Ligne> {
        evenements
            .iter()
            .map(|e| ligne(ctx, &self.notes, (*e).clone(), self.now))
            .collect()
    }

    fn tete(&self, ctx: &Ctx, e: &Evenement) -> Tete {
        let ligne = ligne(ctx, &self.notes, e.clone(), self.now);
        let date = time::paris_date(e.starts_at);
        Tete {
            quand: if ligne.en_cours {
                format!("En cours · jusqu'à {}", time::hm(e.ends_at))
            } else if date == self.aujourdhui {
                format!("Ensuite · {}", time::span(e.starts_at, e.ends_at))
            } else {
                format!(
                    "{} · {}",
                    time::relative_day(date, self.aujourdhui),
                    time::span(e.starts_at, e.ends_at)
                )
            },
            notes: self
                .sujets
                .fil(&self.notes, e)
                .into_iter()
                .filter(|(n, jour)| Some(n.id) != ligne.note && *jour <= date)
                .map(|(n, jour)| (n.id, jour))
                .take(NOTES_MAX)
                .collect(),
            ligne,
        }
    }
}

#[derive(Deserialize)]
pub struct PageQuery {
    /// Le rail de cette page de l'ordinateur ; absente : l'Accueil du téléphone.
    page: Option<rail::Page>,
    /// La note ouverte, avec `page=note`.
    note: Option<i64>,
    /// Le moment ouvert (la requête de son adresse), avec `page=autre`.
    moment: Option<String>,
}

/// `GET /widgets/aujourdhui` : tout l'Accueil du téléphone, sous la date. Avec
/// `?page=`, le rail de l'ordinateur.
pub async fn page(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(q): Query<PageQuery>,
) -> AppResult<Response> {
    let db = &state.db;
    if let Some(page) = q.page {
        return rail::fragment(&state, &ctx, page, q.note, q.moment.as_deref()).await;
    }
    let agenda = !ctx.tools.is_cut("calendar");
    let journee = Journee::lire(db, &ctx, false).await?;
    let agenda_outil = ctx.tools.is_shown("calendar");
    let courbe = if agenda_outil {
        Some(courbe::semaine(db, &ctx, journee.aujourdhui, journee.now, false).await?)
            .filter(|c| journee.sources || !c.vide)
    } else {
        None
    };
    let tete = journee.en_tete().map(|e| journee.tete(&ctx, e));
    let (passes, reste) = journee.partage();
    let ensuite = journee.ensuite(db, &ctx, &reste).await?;
    let mut suites = Vec::new();
    if !reste.is_empty() {
        suites.push(("Ta journée".to_string(), journee.lignes(&ctx, &reste)));
    }
    if let Some(e) = &ensuite {
        suites.push((
            time::relative_day(time::paris_date(e.starts_at), journee.aujourdhui),
            journee.lignes(&ctx, &[e]),
        ));
    }
    let finis = (!passes.is_empty()).then(|| {
        let lignes = journee.lignes(&ctx, &passes);
        // Dans « Ta journée », « aujourd'hui » serait dit deux fois.
        let ailleurs = reste.is_empty() || ensuite.is_some();
        (rail::finis(&lignes, ailleurs), lignes)
    });
    let Journee {
        now, jour, sources, ..
    } = journee;

    let cours = jour.iter().filter(|e| !e.all_day && e.cours()).count();
    let autres = jour.iter().filter(|e| !e.all_day && !e.cours()).count();
    let deja_propose = agenda && !sources && super::depart::propose_l_agenda(&state, &ctx).await?;
    let perso = if agenda && !sources {
        journee_dans_perso(db, &ctx).await?
    } else {
        None
    };
    Ok(web::html(Aujourdhui {
        perso,
        changements: changements::section(&state, &ctx, now, false).await?,
        maj: fraicheur(db, &ctx, now).await?,
        deja_propose,
        salut: salutation(&ctx.user.first_name, now),
        resume: if sources {
            resume(cours, autres)
        } else {
            String::new()
        },
        courbe,
        tete,
        suites,
        finis,
        agenda,
        agenda_outil,
        sources,
        notes: !ctx.tools.is_cut("notes"),
        a_rendre: if ctx.tools.is_cut("tasks") {
            None
        } else {
            Some(a_rendre(db, &ctx).await?)
        },
        dernieres: if ctx.tools.is_cut("notes") {
            Vec::new()
        } else {
            dernieres_notes(db, &ctx, now).await?
        },
        notes_outil: ctx.tools.is_shown("notes"),
    }))
}

/// Les dernières notes modifiées de l'espace actif (de tous depuis Perso).
/// `space_access` écarte la corbeille, un espace supprimé et un espace quitté.
async fn dernieres_notes(db: &SqlitePool, ctx: &Ctx, now: i64) -> AppResult<Vec<NoteRecente>> {
    let rows: Vec<(i64, i64, String, i64)> = sqlx::query_as(
        "SELECT id, space_id, title, updated_at FROM notes
          WHERE space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
            AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL)
            AND (?2 IS NULL OR space_id = ?2)
          ORDER BY updated_at DESC, id DESC LIMIT ?3",
    )
    .bind(ctx.user.id)
    .bind(ctx.scope(false))
    .bind(DERNIERES_MAX)
    .fetch_all(db)
    .await?;
    let mut auteurs = if rows.is_empty() || ctx.active.is_overview() {
        Default::default()
    } else {
        let ids: Vec<i64> = rows.iter().map(|r| r.0).collect();
        crate::notes::auteurs(db, ctx.user.id, Some(&ids)).await?
    };
    let mut notes = Vec::new();
    for (id, space_id, titre, modifiee) in rows {
        let titre = crate::notes::cle::cle().titre(id, &titre)?;
        let quand = time::ago(modifiee, now);
        notes.push(NoteRecente {
            id,
            nom: crate::notes::nom_de(db, id, titre).await?,
            detail: match auteurs.remove(&id) {
                Some(auteur) => format!("{} · {quand}", auteur.name),
                None => quand,
            },
            space: ctx.tag_of(space_id),
        });
    }
    Ok(notes)
}

/// « Agenda mis à jour il y a 12 min » : la plus ancienne lecture réussie des
/// agendas reçus par lien de cet espace. Vide s'il n'y en a pas.
async fn fraicheur(db: &SqlitePool, ctx: &Ctx, now: i64) -> AppResult<String> {
    // La démo est une page écrite d'avance : sa dernière lecture ne dit rien.
    if crate::DEMO || ctx.tools.is_cut("calendar") {
        return Ok(String::new());
    }
    let (lu, echec): (Option<i64>, bool) = sqlx::query_as(
        r#"SELECT min(last_fetched_at), COALESCE(max(last_error IS NOT NULL), 0) FROM agendas_vus
           WHERE user_id = ?1
             AND (?3 AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR space_id = ?2)"#,
    )
    .bind(ctx.user.id)
    .bind(ctx.active.id)
    .bind(calendar::is_overview(&ctx.active))
    .fetch_one(db)
    .await?;
    Ok(match lu {
        Some(lu) => format!(
            "Agenda mis à jour {}{}",
            time::ago(lu, now),
            if echec {
                " · dernière lecture ratée"
            } else {
                ""
            }
        ),
        None => String::new(),
    })
}

/// Un agenda iCal ou un événement, même passé : l'espace a un emploi du temps.
pub(crate) async fn a_un_agenda(db: &SqlitePool, ctx: &Ctx) -> AppResult<bool> {
    agenda_vu(db, ctx, calendar::is_overview(&ctx.active)).await
}

/// Hors de Perso, sans agenda ici alors que le compte en a un ailleurs :
/// l'adresse de Perso, où est sa journée.
async fn journee_dans_perso(db: &SqlitePool, ctx: &Ctx) -> AppResult<Option<String>> {
    if ctx.active.is_overview() || !agenda_vu(db, ctx, true).await? {
        return Ok(None);
    }
    let perso = ctx.spaces.iter().find(|s| s.is_overview());
    Ok(perso.map(|s| crate::spaces::url::prefixed(&s.slug, "/")))
}

/// Dans l'espace actif, ou `partout` (tous ceux que Perso réunit).
async fn agenda_vu(db: &SqlitePool, ctx: &Ctx, partout: bool) -> AppResult<bool> {
    Ok(sqlx::query_scalar(
        r#"SELECT EXISTS (
               SELECT 1 FROM (
                   SELECT space_id FROM agendas_vus WHERE user_id = ?1
                   UNION ALL SELECT space_id FROM evenements_vus WHERE user_id = ?1
               )
               WHERE ?3 AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR space_id = ?2
           )"#,
    )
    .bind(ctx.user.id)
    .bind(ctx.active.id)
    .bind(partout)
    .fetch_one(db)
    .await?)
}

/// Une tâche datée : identifiant, espace, titre, faite, échéance.
type TacheDatee = (i64, i64, String, bool, NaiveDate);

/// Les tâches datées à rendre, de la plus en retard à `jusqu_a`, puis celles
/// cochées aujourd'hui (sauf si le compte les fait disparaître).
async fn taches_datees(
    db: &SqlitePool,
    ctx: &Ctx,
    aujourdhui: NaiveDate,
    jusqu_a: NaiveDate,
) -> AppResult<Vec<TacheDatee>> {
    let depuis = (ctx.user.done_tasks != "now").then(|| time::day_start(aujourdhui));
    let rows: Vec<(i64, i64, String, bool, String)> = sqlx::query_as(
        r#"SELECT id, space_id, title, done, due_date FROM tasks
           WHERE space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
             AND (?2 IS NULL AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR space_id = ?2)
             AND due_date IS NOT NULL
             AND (done = 0 AND due_date <= ?3 OR done = 1 AND ?4 IS NOT NULL AND COALESCE(done_at, 0) >= ?4)
           ORDER BY done, due_date, created_at"#,
    )
    .bind(ctx.user.id)
    .bind(ctx.scope(false))
    .bind(jusqu_a.format("%Y-%m-%d").to_string())
    .bind(depuis)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, space_id, title, done, due)| {
            let jour = NaiveDate::parse_from_str(&due, "%Y-%m-%d").unwrap_or(aujourdhui);
            (id, space_id, title, done, jour)
        })
        .collect())
}

/// Plus rien en retard ni pour aujourd'hui, et une tâche au moins cochée.
fn bouclee(rows: &[TacheDatee], aujourdhui: NaiveDate) -> bool {
    rows.iter().any(|r| r.3) && !rows.iter().any(|r| !r.3 && r.4 <= aujourdhui)
}

fn tache(ctx: &Ctx, aujourdhui: NaiveDate, (id, space_id, title, done, jour): TacheDatee) -> Tache {
    let retard = !done && jour < aujourdhui;
    let quand = time::relative_day(jour, aujourdhui).to_lowercase();
    Tache {
        id,
        title,
        done,
        quand: if retard {
            format!("en retard · {quand}")
        } else {
            quand
        },
        retard,
        aujourdhui: jour == aujourdhui,
        space: ctx.tag_of(space_id),
    }
}

async fn a_rendre(db: &SqlitePool, ctx: &Ctx) -> AppResult<ARendre> {
    let aujourdhui = time::paris_date(time::now());
    let rows = taches_datees(db, ctx, aujourdhui, aujourdhui + Days::new(7)).await?;
    let reste = rows
        .iter()
        .filter(|r| !r.3)
        .count()
        .saturating_sub(TACHES_MAX);
    Ok(ARendre {
        bouclee: bouclee(&rows, aujourdhui),
        taches: rows
            .into_iter()
            .take(TACHES_MAX)
            .map(|row| tache(ctx, aujourdhui, row))
            .collect(),
        reste,
        outil: ctx.tools.is_shown("tasks"),
    })
}

/// La section « À faire » seule, après avoir coché une tâche.
pub(super) async fn section_a_rendre(db: &SqlitePool, ctx: &Ctx) -> AppResult<Response> {
    Ok(web::html(a_rendre(db, ctx).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_titre_d_une_note_de_cours() {
        let jour = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
        assert_eq!(matiere("CEJM  – Droit - MARTIN P. - A03"), "CEJM – Droit");
        assert_eq!(matiere(" - A03"), "Cours");
        assert_eq!(titre_de_note("CEJM", jour), "CEJM – 24 décembre 2026");
        let long = titre_de_note(&matiere(&"é".repeat(400)), jour);
        assert!(long.chars().count() <= crate::notes::TITLE_MAX_CHARS);
    }

    #[test]
    fn chaque_cours_de_la_journee_une_seule_fois() {
        let h = 3600;
        let e = |nom: &str, de: i64, a: i64| Evenement {
            space_id: 1,
            title: nom.into(),
            location: String::new(),
            starts_at: de * h,
            ends_at: a * h,
            all_day: a - de == 24,
            event_id: None,
            auteur: None,
            ecole: true,
            fil: 1,
        };
        // (en tête, finis, la suite) à cette heure-là.
        let a = |heure: i64, jour: &[Evenement], suivant: Option<Evenement>| {
            let j = Journee {
                now: heure * h,
                aujourdhui: NaiveDate::from_ymd_opt(2026, 12, 24).unwrap(),
                demain: 24 * h,
                jour: jour.to_vec(),
                suivant,
                sources: true,
                notes: Vec::new(),
                sujets: Sujets::default(),
            };
            let noms = |l: &[&Evenement]| {
                let noms: Vec<&str> = l.iter().map(|e| e.title.as_str()).collect();
                noms.join(" ")
            };
            let (passes, reste) = j.partage();
            let tete = j.en_tete().map(|e| e.title.clone()).unwrap_or_default();
            format!("{tete} | {} | {}", noms(&passes), noms(&reste))
        };
        let jour = [
            e("férié", 0, 24),
            e("maths", 8, 10),
            e("réseaux", 10, 12),
            e("oral", 11, 13),
            e("sport", 18, 19),
        ];
        assert_eq!(a(9, &jour, None), "maths |  | férié réseaux oral sport");
        // Deux en même temps : le dernier commencé en tête, l'autre dans la liste.
        assert_eq!(a(11, &jour, None), "oral | maths | férié réseaux sport");
        // Entre deux cours, puis la journée finie.
        assert_eq!(a(14, &jour, None), "sport | maths réseaux oral | férié");
        let lundi = Some(e("lundi", 80, 82));
        assert_eq!(
            a(20, &jour, lundi.clone()),
            "lundi | maths réseaux oral sport | férié"
        );
        assert_eq!(a(9, &[], lundi), "lundi |  | ");
        assert_eq!(a(9, &[], None), " |  | ");
    }

    #[test]
    fn la_salutation_suit_l_heure_de_paris() {
        let a = |h: i64| time::day_start(NaiveDate::from_ymd_opt(2027, 1, 11).unwrap()) + h * 3600;
        assert_eq!(salutation(" Camille ", a(0)), "Bonjour Camille.");
        assert_eq!(salutation("Camille", a(18) - 1), "Bonjour Camille.");
        assert_eq!(salutation("Camille", a(18)), "Bonsoir Camille.");
        assert_eq!(salutation("  ", a(9)), "");
    }

    #[test]
    fn le_resume_de_la_journee() {
        assert_eq!(resume(0, 0), "Rien de prévu aujourd'hui");
        assert_eq!(resume(1, 0), "1\u{a0}cours aujourd'hui");
        assert_eq!(resume(3, 1), "3\u{a0}cours et 1 événement aujourd'hui");
        assert_eq!(resume(0, 2), "2 événements aujourd'hui");
    }
}
