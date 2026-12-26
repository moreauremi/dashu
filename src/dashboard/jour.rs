//! L'Accueil du téléphone, « Aujourd'hui » (décision de Rémi, 24 décembre
//! 2026) : le cours en cours ou le prochain, la journée, chaque cours avec sa
//! note, puis ce qui est à rendre. Sous 861 px, il prend la place des widgets
//! tant que l'espace garde la disposition par défaut (voir [`super::layout`]) ;
//! l'ordinateur ne l'affiche ni ne le demande. Il a le rail ([`rail`]), qui lit
//! les mêmes données par la même route.
//!
//! La note d'un cours n'a pas de lien en base : c'est la note de l'espace du
//! cours dont le titre est « matière – date » ([`titre_de_note`]). Renommée,
//! elle n'est plus reconnue. Les titres sont chiffrés : on les compare une fois
//! déchiffrés.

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
use crate::calendar::{self, ical};
use crate::spaces::SpaceTag;
use crate::time;
use crate::web::{self, AppError, AppResult};

/// Tâches montrées dans « À rendre » ; les suivantes sont dans Tâches.
const TACHES_MAX: usize = 8;
/// Anciennes notes d'un cours proposées dans sa feuille.
const NOTES_MAX: usize = 20;
/// Entre la matière et la date, dans le titre d'une note de cours.
const SEPARATEUR: &str = " – ";

/// Cherche puis crée : deux touchers rapprochés passent l'un après l'autre, le
/// second trouve la note du premier. Un verrou de processus suffit (un seul
/// binaire par base), les titres chiffrés ne permettant pas d'index unique.
static CREATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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
}

/// Un cours (flux iCal) ou un événement de l'Agenda.
#[derive(Clone, sqlx::FromRow)]
struct Evenement {
    space_id: i64,
    title: String,
    location: String,
    starts_at: i64,
    ends_at: i64,
    all_day: bool,
    /// Vient d'un agenda iCal, pas d'un événement créé dans Survol.
    cours: bool,
}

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
    titre: String,
    note: Option<i64>,
}

/// Le cours en tête.
struct Tete {
    /// « En cours · jusqu'à 15:30 », « Ensuite · 13:30 – 15:30 »
    quand: String,
    ligne: Ligne,
    /// Les notes des autres séances : (identifiant, titre).
    notes: Vec<(i64, String)>,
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
    tete: Option<Tete>,
    lignes: Vec<Ligne>,
    /// Le module Agenda est allumé, et affiché dans cet espace.
    agenda: bool,
    agenda_outil: bool,
    /// Il y a un agenda ou un événement à montrer.
    sources: bool,
    /// Sans agenda : « Pour commencer », au-dessus, propose déjà d'en ajouter un.
    deja_propose: bool,
    notes: bool,
    /// `None` : le module Tâches est coupé.
    a_rendre: Option<ARendre>,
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
    Ok(sqlx::query_as(
        r#"SELECT e.space_id, e.title, COALESCE(e.location, '') AS location, e.starts_at, e.ends_at, e.all_day,
                  e.event_id IS NULL AS cours
           FROM agenda_items e
           WHERE e.user_id = ?1
             AND (?3 AND NOT e.doublon AND e.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR e.space_id = ?2)
             AND e.ends_at > ?4 AND e.starts_at < ?5 AND (?6 OR e.all_day = 0)
           ORDER BY e.all_day DESC, e.starts_at, e.ends_at
           LIMIT ?7"#,
    )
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

/// La matière, sur une ligne et assez courte pour laisser la date dans le titre.
fn matiere(titre: &str) -> String {
    let nom = ical::subject(titre)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if nom.is_empty() {
        return "Cours".to_string();
    }
    let court: String = nom.chars().take(150).collect();
    court.trim_end().to_string()
}

/// « CEJM – 24 décembre 2026 » : le titre de la note d'un cours ce jour-là.
fn titre_de_note(matiere: &str, jour: NaiveDate) -> String {
    format!(
        "{matiere}{SEPARATEUR}{} {}",
        time::day_month(jour),
        jour.year()
    )
}

/// Une note d'une séance de cette matière, quelle que soit sa date. La matière
/// peut contenir le séparateur : seule la dernière partie est la date.
fn de_la_matiere(titre: &str, matiere: &str) -> bool {
    titre.rsplit_once(SEPARATEUR).is_some_and(|(nom, date)| {
        nom.to_lowercase() == matiere.to_lowercase()
            && date.starts_with(|c: char| c.is_ascii_digit())
    })
}

struct Note {
    id: i64,
    space_id: i64,
    titre: String,
}

/// Les notes titrées de l'espace (de tous ceux du compte sans `espace`), les
/// plus récentes d'abord.
// raccourci : tous les titres sont déchiffrés (quelques microsecondes chacun), à borner si un compte dépasse quelques milliers de notes.
async fn notes(db: &SqlitePool, user: i64, espace: Option<i64>) -> AppResult<Vec<Note>> {
    let rows: Vec<(i64, i64, String)> = sqlx::query_as(
        r#"SELECT id, space_id, title FROM notes
           WHERE space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
             AND (?2 IS NULL OR space_id = ?2) AND title <> ''
           ORDER BY updated_at DESC, id DESC"#,
    )
    .bind(user)
    .bind(espace)
    .fetch_all(db)
    .await?;
    let cle = crate::notes::cle::cle();
    rows.into_iter()
        .map(|(id, space_id, titre)| {
            Ok(Note {
                id,
                space_id,
                titre: cle.titre(id, &titre)?,
            })
        })
        .collect()
}

/// La note de ce titre, dans cet espace.
fn trouver(notes: &[Note], espace: i64, titre: &str) -> Option<i64> {
    let titre = titre.to_lowercase();
    notes
        .iter()
        .find(|n| n.space_id == espace && n.titre.trim().to_lowercase() == titre)
        .map(|n| n.id)
}

fn ligne(ctx: &Ctx, notes: &[Note], e: Evenement, now: i64) -> Ligne {
    let nom = matiere(&e.title);
    let titre = titre_de_note(&nom, time::paris_date(e.starts_at));
    Ligne {
        heure: if e.all_day {
            String::new()
        } else {
            time::hm(e.starts_at)
        },
        lieu: e.location,
        space: ctx.tag_of(e.space_id),
        en_cours: !e.all_day && e.starts_at <= now && e.ends_at > now,
        fini: e.ends_at <= now,
        journee: e.all_day,
        cours: e.cours,
        space_id: e.space_id,
        debut: e.starts_at,
        note: trouver(notes, e.space_id, &titre),
        titre: e.title,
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
        (c, 0) => format!("{c} cours aujourd'hui"),
        (0, e) => format!("{e} événement{} aujourd'hui", s(e)),
        (c, e) => format!("{c} cours et {e} événement{} aujourd'hui", s(e)),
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
                suivant = evenements(db, ctx, (demain, i64::MAX), false, 1)
                    .await?
                    .pop();
            }
            sources = !jour.is_empty() || suivant.is_some() || a_un_agenda(db, ctx).await?;
        }
        let cours = !jour.is_empty() || suivant.is_some();
        let notes = if !ctx.tools.is_cut("notes") && (cours || note_ouverte) {
            notes(db, ctx.user.id, None).await?
        } else {
            Vec::new()
        };
        Ok(Self {
            now,
            aujourdhui,
            demain,
            jour,
            suivant,
            sources,
            notes,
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
                .notes
                .iter()
                .filter(|n| n.space_id == ligne.space_id && Some(n.id) != ligne.note)
                .filter(|n| de_la_matiere(n.titre.trim(), &ligne.nom))
                .take(NOTES_MAX)
                .map(|n| (n.id, n.titre.clone()))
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
        return rail::fragment(db, &ctx, page, q.note).await;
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
    let Journee {
        now,
        jour,
        sources,
        notes: toutes,
        ..
    } = journee;

    let cours = jour.iter().filter(|e| !e.all_day && e.cours).count();
    let autres = jour.iter().filter(|e| !e.all_day && !e.cours).count();
    // Un seul cours, déjà en tête : la liste le répéterait.
    let seul = matches!(jour.as_slice(), [e] if !e.all_day && e.ends_at > now);
    let lignes = if seul {
        Vec::new()
    } else {
        jour.into_iter()
            .map(|e| ligne(&ctx, &toutes, e, now))
            .collect()
    };
    let deja_propose = agenda && !sources && super::depart::propose_l_agenda(db, &ctx).await?;
    Ok(web::html(Aujourdhui {
        deja_propose,
        salut: salutation(&ctx.user.first_name, now),
        resume: if sources {
            resume(cours, autres)
        } else {
            String::new()
        },
        courbe,
        tete,
        lignes,
        agenda,
        agenda_outil,
        sources,
        notes: !ctx.tools.is_cut("notes"),
        a_rendre: if ctx.tools.is_cut("tasks") {
            None
        } else {
            Some(a_rendre(db, &ctx).await?)
        },
    }))
}

/// Un agenda iCal ou un événement, même passé : l'espace a un emploi du temps.
pub(crate) async fn a_un_agenda(db: &SqlitePool, ctx: &Ctx) -> AppResult<bool> {
    Ok(sqlx::query_scalar(
        r#"SELECT EXISTS (
               SELECT 1 FROM (
                   SELECT space_id FROM agendas_vus WHERE user_id = ?1
                   UNION ALL SELECT space_id FROM events WHERE user_id = ?1
               )
               WHERE ?3 AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR space_id = ?2
           )"#,
    )
    .bind(ctx.user.id)
    .bind(ctx.active.id)
    .bind(calendar::is_overview(&ctx.active))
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

/// La section « À rendre » seule, après avoir coché une tâche.
pub(super) async fn section_a_rendre(db: &SqlitePool, ctx: &Ctx) -> AppResult<Response> {
    Ok(web::html(a_rendre(db, ctx).await?))
}

#[derive(Deserialize)]
pub struct NoteForm {
    espace: i64,
    debut: i64,
    titre: String,
}

/// `POST /widgets/aujourdhui/note` : ouvre la note de ce cours, créée dans
/// l'espace du cours si elle n'existe pas encore. Le cours doit être dans
/// l'agenda du compte.
pub async fn ouvrir_note(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<NoteForm>,
) -> AppResult<Response> {
    let db = &state.db;
    let espace = ctx.space_by_id(form.espace).ok_or(AppError::NotFound)?.id;
    let connu: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM agenda_items WHERE user_id = ?1 AND space_id = ?2 AND starts_at = ?3 AND title = ?4)",
    )
    .bind(ctx.user.id)
    .bind(espace)
    .bind(form.debut)
    .bind(&form.titre)
    .fetch_one(db)
    .await?;
    if !connu || ctx.tools.is_cut("notes") {
        return Err(AppError::NotFound);
    }
    let titre = titre_de_note(&matiere(&form.titre), time::paris_date(form.debut));
    let _un_a_la_fois = CREATION.lock().await;
    let id = match trouver(&notes(db, ctx.user.id, Some(espace)).await?, espace, &titre) {
        Some(id) => id,
        None => crate::notes::create_note(db, ctx.user.id, espace, &titre).await?,
    };
    Ok(web::see_other(&format!("/notes/{id}")))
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
    fn la_salutation_suit_l_heure_de_paris() {
        let a = |h: i64| time::day_start(NaiveDate::from_ymd_opt(2027, 1, 11).unwrap()) + h * 3600;
        assert_eq!(salutation(" Camille ", a(0)), "Bonjour Camille.");
        assert_eq!(salutation("Camille", a(18) - 1), "Bonjour Camille.");
        assert_eq!(salutation("Camille", a(18)), "Bonsoir Camille.");
        assert_eq!(salutation("  ", a(9)), "");
    }

    #[test]
    fn les_notes_d_une_matiere() {
        assert!(de_la_matiere("Cejm – 3 décembre 2026", "CEJM"));
        assert!(de_la_matiere(
            "Bloc 2 – SQL – 1er mars 2027",
            "Bloc 2 – SQL"
        ));
        assert!(!de_la_matiere("Bloc 2 – SQL – 1er mars 2027", "Bloc 2"));
        assert!(!de_la_matiere("CEJM – fiches", "CEJM"));
        assert!(!de_la_matiere("CEJM", "CEJM"));
    }

    #[test]
    fn le_resume_de_la_journee() {
        assert_eq!(resume(0, 0), "Rien de prévu aujourd'hui");
        assert_eq!(resume(1, 0), "1 cours aujourd'hui");
        assert_eq!(resume(3, 1), "3 cours et 1 événement aujourd'hui");
        assert_eq!(resume(0, 2), "2 événements aujourd'hui");
    }
}
