//! Page d'accueil : en-tête et widgets de l'espace actif, en grille bento.
//!
//! Chaque espace a sa disposition (voir [`layout`]) : quels widgets, dans
//! quel ordre, de quelle taille. On la modifie sur la page même (mode
//! édition, frontend/js/dashboard.js), qui l'envoie à `POST /dashboard/layout`.
//!
//! La page ne contient que des emplacements vides. Chaque widget est un
//! fragment chargé à part par htmx (`hx-trigger="load"`), qui reçoit sa
//! taille pour n'afficher que ce qui tient : un widget lent ou en erreur ne
//! retarde pas les autres.

pub mod depart;
pub mod jour;
pub mod layout;

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::{Datelike, NaiveDate};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::calendar::{
    self,
    courbe::{self, Courbe},
    ical,
};
use crate::files;
use crate::spaces::Space;
use crate::time;
use crate::verrou::{self, Sorte};
use crate::web::{self, AppError, AppResult};
use layout::{Ecran, Kind, SizeQuery, Widget};

const TASK_MAX_CHARS: usize = 200;

#[derive(Template)]
#[template(path = "dashboard/page.html")]
struct DashboardPage {
    shell: Shell,
    /// « Bonjour Camille. » (voir [`jour::salutation`]) ; vide sans prénom.
    salut: String,
    date: String,
    /// « mar. 22 déc. » : en haut du téléphone, une fois la page défilée.
    date_short: String,
    /// Ordinateur : la semaine en tête ; `None` si l'Agenda est masqué dans l'espace.
    courbe: Option<Courbe>,
    /// Le téléphone montre « Aujourd'hui » (voir [`jour`]) ; sinon il demande
    /// sa propre grille.
    jour: bool,
    /// L'écran de la grille de la page : l'ordinateur.
    ecran: Ecran,
    widgets: Vec<Widget>,
    /// Widgets qu'on peut ajouter (tous, sauf Fichiers s'il n'est pas activé).
    catalog: Vec<&'static Kind>,
    /// Liens d'en-tête vers un outil masqué dans cet espace.
    masked: Vec<&'static str>,
    /// Annonces de l'administrateur (voir [`crate::annonces`]).
    annonces: Vec<crate::annonces::Annonce>,
    /// Invitations à un espace, en attente : les mêmes que dans Réglages.
    invitations: Vec<crate::settings::InvitationRow>,
    /// Avec qui l'espace ouvert est partagé ; `None` dans Perso.
    personnes: Option<crate::spaces::Personnes>,
    /// Bloc « Pour commencer » d'un compte neuf (voir [`depart`]).
    depart: Option<depart::Depart>,
    /// Téléphone : un cours aujourd'hui, la journée passe avant « Pour commencer » (dans le
    /// document, donc aussi pour un lecteur d'écran).
    jour_d_abord: bool,
    /// Fenêtre de profil de la première connexion (voir [`crate::profil`]).
    profil: Option<crate::profil::Fenetre>,
}

#[derive(Template)]
#[template(path = "dashboard/_grid.html")]
struct GridFragment {
    ecran: Ecran,
    widgets: Vec<Widget>,
    masked: Vec<&'static str>,
}

/// Les liens d'en-tête des widgets qui mènent à un outil masqué dans
/// l'espace (« Voir dans Fichiers » avec Notes masqué) : on ne les montre pas,
/// ils ramèneraient sur ce dashboard avec un message d'erreur.
fn masked_links(ctx: &Ctx) -> Vec<&'static str> {
    layout::KINDS
        .iter()
        .filter_map(|kind| kind.link.map(|(href, _)| href))
        .filter(|href| {
            // « Voir dans Fichiers » mène à Fichiers, mais suit l'outil Notes.
            let tool = if *href == crate::notes::LISTE {
                Some("notes")
            } else {
                crate::registry::at(href).map(|tool| tool.id)
            };
            tool.is_some_and(|id| !ctx.tools.is_shown(id))
        })
        .collect()
}

/// Le lien d'en-tête est montré (gabarit de la grille).
pub fn shows(masked: &[&str], href: &str) -> bool {
    !masked.contains(&href)
}

/// Types de widgets que ce compte peut ajouter sur ce serveur.
fn catalog(hidden: &[&str]) -> Vec<&'static Kind> {
    layout::KINDS
        .iter()
        .filter(|k| !hidden.contains(&k.key))
        .collect()
}

/// Réglage « espace du moment » : l'espace du cours en cours ou du prochain
/// cours de la journée, sinon l'espace choisi pour les jours sans cours.
async fn moment_space(db: &SqlitePool, ctx: &Ctx, fallback: i64) -> AppResult<i64> {
    let now = time::now();
    let tomorrow = time::day_start(time::paris_date(now) + chrono::Days::new(1));
    let current = sqlx::query_scalar!(
        r#"SELECT e.space_id AS "space_id!: i64"
           FROM agenda_items e
           JOIN spaces sp ON sp.id = e.space_id
           WHERE e.user_id = ? AND sp.archived_at IS NULL AND e.all_day = 0 AND NOT e.doublon
             AND e.ends_at > ? AND e.starts_at < ?
           ORDER BY e.starts_at
           LIMIT 1"#,
        ctx.user.id,
        now,
        tomorrow
    )
    .fetch_optional(db)
    .await?;
    Ok(current.unwrap_or(fallback))
}

/// `GET /`
pub async fn page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    // À l'ouverture de l'app (chargement complet, sans espace dans l'adresse),
    // le réglage « espace du moment » choisit l'espace.
    if ctx.launch
        && !ctx.from_url
        && !ctx.visite_demandee()
        && !ctx.tools.is_cut("calendar")
        && let Some(fallback) = ctx.user.moment_space
    {
        let target = moment_space(&state.db, &ctx, fallback).await?;
        if let Some(space) = ctx.spaces.iter().find(|s| s.id == target) {
            return Ok(web::see_other(&crate::spaces::url::prefixed(
                &space.slug,
                "/",
            )));
        }
    }
    rendre(ctx, &state, None).await
}

/// La page, avec la fenêtre de profil si le compte doit la remplir ; `refus`
/// : le refus de `POST /profil/premiere`, à montrer dans la fenêtre rouverte.
pub async fn rendre(
    ctx: Ctx,
    state: &AppState,
    reprise: Option<crate::profil::Reprise>,
) -> AppResult<Response> {
    let now = time::now();
    let today = time::paris_date(now);
    let hidden = layout::hidden(state, ctx.user.id).await?;
    let reglee = layout::reglee(&state.db, ctx.user.id, ctx.active.id).await?;
    let mut shell = ctx.shell("dashboard").await?;
    // Une grille réglée garde sa largeur : le rail arrive replié, sauf choix du compte.
    if let Some(rail) = &mut shell.rail {
        // La grille posée à la création (`layout::NEUVE`) n'est pas un réglage du compte.
        let reglee = reglee
            .as_ref()
            .is_some_and(|w| layout::encode(w) != layout::NEUVE);
        rail.replie = ctx.user.rail_replie.unwrap_or(reglee);
    }
    let mut widgets = reglee.unwrap_or_else(layout::par_defaut);
    widgets.retain(|w| !hidden.contains(&w.kind.key));
    let depart = depart::depart(state, &ctx).await?;
    let jour_seul = layout::du_telephone(&state.db, ctx.user.id, ctx.active.id)
        .await?
        .is_none();
    let jour_d_abord = depart.is_some() && jour_seul && jour::a_un_agenda(&state.db, &ctx).await?;
    let page = DashboardPage {
        salut: jour::salutation(&ctx.user.first_name, now),
        masked: masked_links(&ctx),
        widgets,
        catalog: catalog(&hidden),
        date: time::weekday_day_month(today),
        date_short: time::date_short(today),
        courbe: if ctx.tools.is_shown("calendar") {
            Some(courbe::semaine(&state.db, &ctx, today, now, false).await?)
        } else {
            None
        },
        jour: jour_seul,
        jour_d_abord,
        ecran: Ecran::Ordi,
        annonces: crate::annonces::bandeau(&state.db, ctx.user.id).await?,
        invitations: crate::settings::received_invitations(&state.db, ctx.user.id).await?,
        personnes: crate::spaces::personnes(&state.db, &ctx).await?,
        depart,
        profil: crate::profil::fenetre(&state.db, &ctx, reprise).await?,
        shell,
    };
    Ok(web::html(page))
}

#[derive(Deserialize)]
pub struct EcranQuery {
    #[serde(default)]
    ecran: Ecran,
}

/// `GET /dashboard/grid?ecran=tel` : la grille seule d'un écran, rechargée
/// après l'ajout d'un widget ; le téléphone y prend la sienne.
pub async fn grid(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(EcranQuery { ecran }): Query<EcranQuery>,
) -> AppResult<Response> {
    let hidden = layout::hidden(&state, ctx.user.id).await?;
    let mut widgets = layout::load_ecran(&state.db, ctx.user.id, ctx.active.id, ecran).await?;
    widgets.retain(|w| !hidden.contains(&w.kind.key));
    Ok(web::html(GridFragment {
        ecran,
        masked: masked_links(&ctx),
        widgets,
    }))
}

#[derive(Deserialize)]
pub struct LayoutForm {
    /// « courses:2x2,tasks:2x2 » ; vide : retour à la disposition par défaut.
    #[serde(default)]
    layout: String,
    /// « 1 » : disposition vide voulue (tous les widgets retirés), et non
    /// retour à celle par défaut.
    #[serde(default)]
    empty: Option<String>,
    /// L'écran réglé : l'autre ne change pas.
    #[serde(default)]
    ecran: Ecran,
}

/// `POST /dashboard/layout` : enregistre la disposition de ce compte dans
/// l'espace actif, pour l'ordinateur ou pour le téléphone.
pub async fn save_layout(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<LayoutForm>,
) -> AppResult<Response> {
    let mut widgets = layout::parse(&form.layout).map_err(AppError::BadRequest)?;
    let keep_empty = form.empty.as_deref() == Some("1");
    let (user, space) = (ctx.user.id, ctx.active.id);
    if widgets.is_empty() && !keep_empty {
        layout::save(&state.db, user, space, form.ecran, None).await?;
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    // Un widget que ce compte ne voit pas (module coupé, Portfolio) reste
    // enregistré : sa page ne le montrait pas, il n'a pas été retiré.
    let hidden = layout::hidden(&state, ctx.user.id).await?;
    let cut = layout::cut_kinds(&state.db, ctx.user.id).await?;
    for kept in layout::load_ecran(&state.db, user, space, form.ecran)
        .await?
        .into_iter()
        .filter(|w| {
            // Fichiers non activés sur le serveur : le widget s'efface ; coupé
            // par le compte, il revient avec le module.
            hidden.contains(&w.kind.key) && (w.kind.key != "files" || cut.contains(&"files"))
        })
    {
        if !widgets.iter().any(|w| w.kind.key == kept.kind.key) {
            widgets.push(kept);
        }
    }
    layout::save(&state.db, user, space, form.ecran, Some(&widgets)).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

// ---------------------------------------------------------------------
// Widget « Calendrier »
// ---------------------------------------------------------------------

#[derive(Template)]
#[template(path = "dashboard/_calendar.html")]
struct CalendarWidget {
    grid: calendar::view::Grid,
    has_sources: bool,
}

/// `GET /widgets/calendar?w=2&h=3` : la grille de la page Agenda, sur
/// aujourd'hui (1 colonne), trois jours (2 colonnes) ou la semaine (au-delà ;
/// aussi sans taille). La hauteur ne change que la part visible : le widget
/// défile et s'ouvre sur l'heure en cours (frontend/js/dashboard.js).
pub async fn calendar_widget(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(size): Query<SizeQuery>,
) -> AppResult<Response> {
    let columns = size.get().map_or(layout::MAX_SPAN, |(w, _)| w);
    let prefs = calendar::Prefs::of(&ctx.user);
    let (grid, has_sources) = calendar::widget_grid(
        &state.db,
        ctx.user.id,
        &ctx.active,
        columns,
        time::now(),
        &prefs,
    )
    .await?;
    Ok(web::html(CalendarWidget { grid, has_sources }))
}

// ---------------------------------------------------------------------
// Widget « Mois » : mini-calendrier, les jours chargés en points
// ---------------------------------------------------------------------

struct MonthDay {
    number: u32,
    /// Ouvre l'Agenda à ce jour.
    href: String,
    /// Lu par un lecteur d'écran : « mardi 17 novembre, 2 événements et 1 tâche ».
    label: String,
    /// « 2 événements et 1 tâche »
    prevu: String,
    /// Points affichés (3 au plus) ; le nombre exact est dans `label`.
    dots: usize,
    today: bool,
}

#[derive(Template)]
#[template(path = "dashboard/_month.html")]
struct MonthWidget {
    /// « novembre 2026 »
    title: String,
    /// Cases vides avant le 1er (semaine du lundi).
    lead: Vec<()>,
    days: Vec<MonthDay>,
    /// 1 × 1 (et 1 rangée) : le jour et ce qui y est prévu seulement.
    compact: bool,
    today: Option<usize>,
}

fn count_label(evenements: usize, taches: usize) -> String {
    let compte = |n: usize, nom: &str| format!("{n} {nom}{}", if n > 1 { "s" } else { "" });
    match (evenements, taches) {
        (0, 0) => "aucun événement".to_string(),
        (e, 0) => compte(e, "événement"),
        (0, t) => compte(t, "tâche"),
        (e, t) => format!("{} et {}", compte(e, "événement"), compte(t, "tâche")),
    }
}

/// `GET /widgets/month?w=2&h=2` : le mois en cours de l'espace actif, ou de
/// tous les espaces depuis Perso (mêmes événements que le calendrier), avec les
/// tâches datées pas encore faites. Chaque jour renvoie à l'Agenda ; aujourd'hui est marqué par la forme, pas
/// seulement par la couleur.
pub async fn month_widget(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(size): Query<SizeQuery>,
) -> AppResult<Response> {
    let today = time::paris_date(time::now());
    let first = today.with_day(1).expect("le 1er existe");
    let next = first
        .checked_add_months(chrono::Months::new(1))
        .expect("mois suivant");
    let last = next - chrono::Duration::days(1);
    let events = calendar::events_between(
        &state.db,
        ctx.user.id,
        ctx.active.id,
        calendar::is_overview(&ctx.active),
        first,
        last,
    )
    .await?;

    // Un événement compte pour chaque jour du mois qu'il touche (la fin d'une
    // journée entière est exclusive : on retire une seconde).
    let mut counts = vec![0usize; last.day() as usize];
    for e in &events {
        let from = time::paris_date(e.starts_at).max(first);
        let to = time::paris_date((e.ends_at - 1).max(e.starts_at)).min(last);
        let mut day = from;
        while day <= to {
            counts[day.day0() as usize] += 1;
            day += chrono::Duration::days(1);
        }
    }

    let mut taches = vec![0usize; counts.len()];
    for t in calendar::a_rendre::entre(&state.db, &ctx, first, last).await? {
        taches[t.jour.day0() as usize] += usize::from(!t.faite);
    }

    let days = (first.day()..=last.day())
        .map(|n| {
            let date = first.with_day(n).expect("jour du mois");
            let i = (n - 1) as usize;
            let prevu = count_label(counts[i], taches[i]);
            MonthDay {
                number: n,
                href: format!("/calendar?view=day&date={}", date.format("%Y-%m-%d")),
                label: format!(
                    "{}{}, {}",
                    time::weekday_day_month(date),
                    if date == today { " (aujourd'hui)" } else { "" },
                    prevu
                ),
                prevu,
                dots: (counts[i] + taches[i]).min(3),
                today: date == today,
            }
        })
        .collect::<Vec<_>>();
    Ok(web::html(MonthWidget {
        title: format!("{} {}", time::month_name(first.month0()), first.year()),
        lead: vec![(); first.weekday().num_days_from_monday() as usize],
        compact: size.get().is_some_and(|(w, h)| w < 2 || h < 2),
        today: days.iter().position(|d| d.today),
        days,
    }))
}

// ---------------------------------------------------------------------
// Widget « Prochain événement » (clé `courses`, gardée : elle est rangée en base)
// ---------------------------------------------------------------------

struct CourseItem {
    subject: String,
    details: String,
    location: String,
    /// « Aujourd'hui », « Demain », « ven. 13 nov. »
    day: String,
    /// « 08:00 – 09:55 », « Toute la journée »
    time: String,
    color: u8,
    /// Le cours a commencé et n'est pas fini.
    ongoing: bool,
    /// Depuis Perso, nom et couleur de l'espace d'où vient l'événement ;
    /// vides pour un événement de l'espace actif.
    tag: String,
    tag_color: String,
}

#[derive(Template)]
#[template(path = "dashboard/_courses.html")]
struct CoursesWidget {
    items: Vec<CourseItem>,
    has_sources: bool,
}

/// « Toute la journée », suivi de « jusqu'au ven. 13 nov. » si elle dure
/// plusieurs jours (la fin d'une journée entière est exclusive : minuit suivant).
fn all_day_label(starts_at: i64, ends_at: i64) -> String {
    let last = time::paris_date(ends_at - 1);
    if last > time::paris_date(starts_at) {
        format!("Toute la journée, jusqu'au {}", time::date_short(last))
    } else {
        "Toute la journée".to_string()
    }
}

/// `GET /widgets/courses?w=2&h=2` : les prochains événements de l'espace
/// actif (autant que la taille du widget en montre ; 3 sans taille), ou de
/// tous les espaces depuis Perso. Un événement venu d'un autre espace porte
/// le nom et la couleur de cet espace, comme sur la page Agenda.
pub async fn courses(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(size): Query<SizeQuery>,
) -> AppResult<Response> {
    let now = time::now();
    let today = time::paris_date(now);
    let (user, space) = (ctx.user.id, ctx.active.id);
    let overview = calendar::is_overview(&ctx.active);
    let limit = size.items([1, 4, 7, 10], 3);
    let today_start = time::day_start(today);

    let items = sqlx::query!(
        r#"SELECT e.title AS "title!: String", e.location AS "location!: String",
                  e.starts_at AS "starts_at!: i64", e.ends_at AS "ends_at!: i64",
                  e.all_day AS "all_day!: bool",
                  CASE WHEN e.space_id = ?2 THEN '' ELSE sp.name END AS "tag!: String",
                  CASE WHEN e.space_id = ?2 THEN '' ELSE sp.color END AS "tag_color!: String",
                  e.auteur AS "auteur?: String"
           FROM agenda_items e
           JOIN spaces sp ON sp.id = e.space_id
           WHERE e.user_id = ?1 AND (?3 AND NOT e.doublon AND e.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR e.space_id = ?2) AND (e.all_day = 0 OR e.starts_at >= ?6) AND e.ends_at > ?4
           ORDER BY e.starts_at
           LIMIT ?5"#,
        user,
        space,
        overview,
        now,
        limit,
        today_start
    )
    .fetch_all(&state.db)
    .await?
    .into_iter()
    .map(|e| CourseItem {
        subject: ical::subject(&e.title).to_string(),
        details: ical::details(&e.title),
        location: calendar::events::lieu_et_auteur(e.location, e.auteur.as_deref()),
        day: time::relative_day(time::paris_date(e.starts_at), today),
        time: if e.all_day {
            all_day_label(e.starts_at, e.ends_at)
        } else {
            time::span(e.starts_at, e.ends_at)
        },
        color: ical::subject_color(&e.title),
        ongoing: !e.all_day && e.starts_at <= now,
        tag: e.tag,
        tag_color: e.tag_color,
    })
    .collect();

    let has_sources = sqlx::query_scalar!(
        // Un agenda iCal ou un événement de dashu : il y a quelque chose à montrer.
        r#"SELECT COUNT(*) AS "n!: i64" FROM (
               SELECT space_id FROM agendas_vus WHERE user_id = ?1
               UNION ALL SELECT space_id FROM evenements_vus WHERE user_id = ?1
           )
           WHERE (?3 AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR space_id = ?2)"#,
        user,
        space,
        overview
    )
    .fetch_one(&state.db)
    .await?
        > 0;

    Ok(web::html(CoursesWidget { items, has_sources }))
}

// ---------------------------------------------------------------------
// Widget « Tâches du jour »
// ---------------------------------------------------------------------

struct TaskItem {
    id: i64,
    space_id: i64,
    /// Perso : l'espace d'une tâche venue d'ailleurs.
    space: Option<crate::spaces::SpaceTag>,
    title: String,
    done: bool,
    /// Pour une tâche en retard : sa date d'origine, « lun. 9 nov. ».
    late_since: Option<String>,
    /// À un autre membre : ni supprimée, ni sortie de l'espace par ce compte.
    garde: bool,
}

#[derive(Template)]
#[template(path = "dashboard/_tasks.html")]
struct TasksWidget {
    tasks: Vec<TaskItem>,
    done_count: usize,
    /// Espaces proposés à l'ajout et au déplacement d'une tâche.
    spaces: Vec<Space>,
    /// Espace proposé par défaut à l'ajout : l'espace actif.
    active: Space,
    /// « Tâche ajoutée dans École » : ce qui est parti dans un autre espace
    /// ne se voit plus ici, la phrase le dit.
    notice: Option<String>,
}

/// `GET /widgets/tasks`
pub async fn tasks(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    tasks_widget(&state.db, &ctx, None).await
}

/// Une tâche du jour, telle que la montre le widget.
pub(crate) struct DayTask {
    pub id: i64,
    pub space_id: i64,
    pub title: String,
    pub done: bool,
    pub due_date: Option<String>,
}

/// Tâches du jour : celles d'aujourd'hui, celles en retard pas encore
/// faites, et celles cochées, barrées, selon `done_rule` (réglage du compte,
/// Réglages › Agenda et tâches) : `now`, elles disparaissent tout de suite ;
/// `midnight`, elles restent jusqu'à minuit ; `never`, elles restent. Perso :
/// celles de tous les espaces. Aussi lues par la barre de commandes
/// (`/done`, `/undone`, `/delete task`), qui garde au moins celles du jour
/// (voir [`command_rule`]).
pub(crate) async fn day_tasks(
    db: &SqlitePool,
    ctx: &Ctx,
    done_rule: &str,
) -> AppResult<Vec<DayTask>> {
    let scope = ctx.scope(false);
    let today = time::paris_date(time::now());
    let today_iso = today.format("%Y-%m-%d").to_string();
    let midnight = time::day_start(today);
    // Depuis quand une tâche cochée reste visible ; NULL : jamais.
    let done_since: Option<i64> = match done_rule {
        "now" => None,
        "never" => Some(0),
        _ => Some(midnight),
    };
    Ok(sqlx::query_as!(
        DayTask,
        r#"SELECT id AS "id!", space_id AS "space_id!", title AS "title!", done AS "done!: bool", due_date
           FROM taches_vues
           WHERE lecteur = ?1 AND (?2 IS NULL AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR space_id = ?2)
             AND ((done = 0 AND (due_date IS NULL OR due_date <= ?3))
               OR (done = 1 AND ?4 IS NOT NULL AND COALESCE(done_at, 0) >= ?4))
           ORDER BY done, due_date, created_at"#,
        ctx.user.id,
        scope,
        today_iso,
        done_since
    )
    .fetch_all(db)
    .await?)
}

/// La règle des tâches cochées pour la barre de commandes : au moins celles
/// du jour, même quand le compte les fait disparaître tout de suite, pour
/// qu'un `/undone` retrouve la tâche qu'on vient de cocher.
pub(crate) fn command_rule(ctx: &Ctx) -> &'static str {
    if ctx.user.done_tasks == "never" {
        "never"
    } else {
        "midnight"
    }
}

async fn tasks_widget(db: &SqlitePool, ctx: &Ctx, notice: Option<String>) -> AppResult<Response> {
    let today = time::paris_date(time::now());
    let tasks = day_tasks(db, ctx, &ctx.user.done_tasks).await?;
    let ids: Vec<i64> = tasks.iter().map(|t| t.id).collect();
    let gardes = verrou::aux_autres(db, ctx.user.id, Sorte::Tache, &ids).await?;
    let tasks: Vec<TaskItem> = tasks
        .into_iter()
        .map(|t| {
            let late_since = t
                .due_date
                .as_deref()
                .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
                .filter(|due| !t.done && *due < today)
                .map(time::date_short);
            TaskItem {
                id: t.id,
                space_id: t.space_id,
                space: ctx.tag_of(t.space_id),
                title: t.title,
                done: t.done,
                late_since,
                garde: gardes.contains(&t.id),
            }
        })
        .collect();

    let done_count = tasks.iter().filter(|t| t.done).count();
    Ok(web::html(TasksWidget {
        tasks,
        done_count,
        spaces: ctx.spaces.clone(),
        active: ctx.active.clone(),
        notice,
    }))
}

#[derive(Deserialize)]
pub struct TaskForm {
    title: String,
    /// Espace de la tâche ; l'espace actif sans précision.
    space_id: Option<i64>,
}

/// `POST /tasks` : ajoute une tâche pour aujourd'hui, dans l'espace choisi
/// (l'espace actif par défaut).
pub async fn add_task(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<TaskForm>,
) -> AppResult<Response> {
    // L'espace choisi doit appartenir à l'utilisateur.
    let space = match form.space_id {
        Some(id) => ctx.space_by_id(id).ok_or(AppError::NotFound)?,
        None => &ctx.active,
    };
    let mut notice = None;
    let today = time::paris_date(time::now());
    if insert_task(&state.db, ctx.user.id, space.id, &form.title, today).await?
        && ctx.scope(false).is_some_and(|shown| shown != space.id)
    {
        notice = Some(format!("Tâche ajoutée dans {}", space.name));
    }
    tasks_widget(&state.db, &ctx, notice).await
}

/// Ajoute une tâche pour ce jour dans un espace de l'utilisateur. Rend
/// `false` (sans rien créer) si le titre est vide. Aussi appelée par la barre
/// de commandes (`/add task`).
pub(crate) async fn insert_task(
    db: &SqlitePool,
    user: i64,
    space: i64,
    title: &str,
    due: NaiveDate,
) -> AppResult<bool> {
    let title: String = title.trim().chars().take(TASK_MAX_CHARS).collect();
    if title.is_empty() {
        return Ok(false);
    }
    let due = due.format("%Y-%m-%d").to_string();
    let now = time::now();
    sqlx::query!(
        "INSERT INTO tasks (user_id, space_id, title, due_date, created_at) VALUES (?, ?, ?, ?, ?)",
        user,
        space,
        title,
        due,
        now
    )
    .execute(db)
    .await?;
    Ok(true)
}

#[derive(Deserialize)]
pub struct MoveForm {
    space_id: i64,
}

/// Déplace une tâche vers un espace du compte (déjà vérifié). Une tâche
/// inaccessible répond 404. Aussi pour l'API.
pub(crate) async fn move_task_to(
    db: &sqlx::SqlitePool,
    user_id: i64,
    id: i64,
    target: i64,
) -> AppResult<()> {
    let mut tx = crate::files::quota::begin(db).await?;
    verrou::retirer(&mut *tx, user_id, Sorte::Tache, id, Some(target)).await?;
    if crate::tasks::done_of(&mut *tx, user_id, id)
        .await?
        .is_none()
    {
        return Err(AppError::NotFound);
    }
    crate::tasks::changer_d_espace(&mut tx, user_id, id, target).await?;
    tx.commit().await?;
    Ok(())
}

/// `POST /tasks/{id}/move` : déplace une tâche vers un autre espace.
pub async fn move_task(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<MoveForm>,
) -> AppResult<Response> {
    let target = ctx.space_by_id(form.space_id).ok_or(AppError::NotFound)?;
    move_task_to(&state.db, ctx.user.id, id, target.id).await?;
    let notice = format!("Tâche déplacée vers {}", target.name);
    tasks_widget(&state.db, &ctx, Some(notice)).await
}

#[derive(Deserialize)]
pub struct Vue {
    /// `jour` : la réponse est la section « À faire » du téléphone ; `rail`,
    /// `rail-note`, `rail-agenda` : celle du rail.
    vue: Option<String>,
}

/// `POST /tasks/{id}/toggle` : coche ou décoche.
pub async fn toggle_task(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(Vue { vue }): Query<Vue>,
) -> AppResult<Response> {
    let tache = crate::tasks::task_of(&state.db, ctx.user.id, id).await?;
    basculer(&state.db, ctx.user.id, id).await?;
    let mut reponse = if vue.as_deref() == Some("jour") {
        jour::section_a_rendre(&state.db, &ctx).await?
    } else if let Some(portee) = vue.as_deref().and_then(jour::rail::Portee::lire) {
        jour::rail::section(&state.db, &ctx, portee).await?
    } else {
        tasks_widget(&state.db, &ctx, None).await?
    };
    if !tache.done {
        // app.js en fait un message, avec « Annuler ».
        let texte = crate::tasks::fait_pour_le_groupe(&ctx, &state.db, id, tache.space_id)
            .await?
            .unwrap_or_else(|| "C'est fait.".into());
        let texte: String = form_urlencoded::byte_serialize(texte.as_bytes()).collect();
        if let Ok(valeur) = HeaderValue::from_str(&texte) {
            reponse.headers_mut().insert("x-coche", valeur);
        }
    }
    Ok(reponse)
}

/// Coche ou décoche une tâche du compte (404 sinon). Comme sur le Kanban : une
/// tâche cochée quitte « En cours », et une tâche récurrente crée la suivante.
async fn basculer(db: &SqlitePool, user: i64, id: i64) -> AppResult<()> {
    let done = crate::tasks::done_of(db, user, id)
        .await?
        .ok_or(AppError::NotFound)?;
    let status = if done { "todo" } else { "done" };
    crate::tasks::set_status(db, user, id, status).await?;
    Ok(())
}

/// `DELETE /tasks/{id}`
pub async fn delete_task(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    remove_task(&state.db, ctx.user.id, id).await?;
    tasks_widget(&state.db, &ctx, None).await
}

/// Supprime une tâche, pour de bon. 404 si le compte ne la voit pas ; dans un
/// espace partagé, refus si elle est à un autre. Aussi pour l'API.
pub(crate) async fn remove_task(db: &SqlitePool, user: i64, id: i64) -> AppResult<()> {
    let mut tx = crate::files::quota::begin(db).await?;
    verrou::retirer(&mut *tx, user, Sorte::Tache, id, None).await?;
    sqlx::query!("DELETE FROM tasks WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)", id, user)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Coche (avec l'heure) ou décoche une tâche de l'utilisateur ; `false` si
/// elle n'existe pas ou l'était déjà.
pub(crate) async fn set_task_done(
    db: &SqlitePool,
    user: i64,
    id: i64,
    done: bool,
) -> AppResult<bool> {
    match crate::tasks::done_of(db, user, id).await? {
        Some(was) if was != done => {
            let status = if done { "done" } else { "todo" };
            crate::tasks::set_status(db, user, id, status).await
        }
        _ => Ok(false),
    }
}

// ---------------------------------------------------------------------
// Widget « Tâches, vue d'ensemble »
// ---------------------------------------------------------------------

#[derive(Template)]
#[template(path = "dashboard/_tasks_overview.html")]
struct TasksOverview {
    /// (adresse, nombre, libellé court, suite du libellé lue à voix haute),
    /// dans l'ordre : en retard, aujourd'hui, en cours, faites.
    cells: [(&'static str, i64, &'static str, &'static str); 4],
}

/// `GET /widgets/tasks-overview` : combien de tâches en retard, pour
/// aujourd'hui, en cours (colonne « En cours » du Kanban) et faites depuis
/// lundi. Perso : tous les espaces.
pub async fn tasks_overview(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    let today = time::paris_date(time::now());
    let today_iso = today.format("%Y-%m-%d").to_string();
    let week_start = time::day_start(time::monday_of(today));
    // raccourci : requête sans macro (pas de `.sqlx` à régénérer), à passer à `query!` au prochain `cargo sqlx prepare`.
    let (late, due_today, doing, done): (i64, i64, i64, i64) = sqlx::query_as(
        r#"SELECT
             COALESCE(SUM(done = 0 AND due_date < ?3), 0),
             COALESCE(SUM(done = 0 AND due_date = ?3), 0),
             COALESCE(SUM(done = 0 AND doing = 1), 0),
             COALESCE(SUM(done = 1 AND COALESCE(done_at, 0) >= ?4), 0)
           FROM taches_vues
           WHERE lecteur = ?1 AND (?2 IS NULL AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR space_id = ?2)"#,
    )
    .bind(ctx.user.id)
    .bind(ctx.scope(false))
    .bind(today_iso)
    .bind(week_start)
    .fetch_one(&state.db)
    .await?;
    Ok(web::html(TasksOverview {
        cells: [
            ("/tasks?filtre=retard", late, "En retard", ""),
            ("/tasks?filtre=aujourdhui", due_today, "Aujourd'hui", ""),
            ("/tasks?colonne=doing", doing, "En cours", ""),
            ("/tasks", done, "Faites", " cette semaine"),
        ],
    }))
}

// ---------------------------------------------------------------------
// Widget « Notes récentes »
// ---------------------------------------------------------------------

struct NoteLink {
    id: i64,
    title: String,
    updated: String,
    /// Perso : l'espace d'une note venue d'ailleurs.
    space: Option<crate::spaces::SpaceTag>,
}

#[derive(Template)]
#[template(path = "dashboard/_notes.html")]
struct NotesWidget {
    pinned: Vec<NoteLink>,
    recent: Vec<NoteLink>,
    /// Perso : les notes de tous les espaces (le texte le dit).
    overview: bool,
    /// Notes est affiché dans cet espace : « Écrire la première » y mène.
    tool: bool,
}

/// `GET /widgets/notes?w=2&h=1` : les notes épinglées, puis les dernières
/// modifiées (autant que la taille du widget en montre ; 5 sans taille).
pub async fn recent_notes(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(size): Query<SizeQuery>,
) -> AppResult<Response> {
    let now = time::now();
    let limit = usize::try_from(size.items([2, 6, 10, 14], 5)).unwrap_or(5);
    // Perso : les notes de tous les espaces.
    let scope = ctx.scope(false);
    let rows = sqlx::query!(
        r#"SELECT id AS "id!", space_id, title, pinned AS "pinned!: bool", updated_at
           FROM notes
           WHERE space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1) AND (?2 IS NULL AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR space_id = ?2)
           ORDER BY pinned DESC, updated_at DESC
           LIMIT 40"#,
        ctx.user.id,
        scope
    )
    .fetch_all(&state.db)
    .await?;

    let (mut pinned, mut recent) = (Vec::new(), Vec::new());
    for mut row in rows {
        row.title = crate::notes::cle::cle().titre(row.id, &row.title)?;
        let link = NoteLink {
            id: row.id,
            title: crate::notes::nom_de(&state.db, row.id, row.title).await?,
            updated: time::ago(row.updated_at, now),
            space: ctx.tag_of(row.space_id),
        };
        // Les épinglées d'abord, puis les récentes : toutes comptent dans ce
        // que le widget peut montrer.
        if pinned.len() + recent.len() >= limit {
            break;
        }
        if row.pinned {
            pinned.push(link);
        } else {
            recent.push(link);
        }
    }
    Ok(web::html(NotesWidget {
        pinned,
        recent,
        overview: ctx.active.is_overview(),
        tool: ctx.tools.is_shown("notes"),
    }))
}

// ---------------------------------------------------------------------
// Widget « Fichiers récents »
// ---------------------------------------------------------------------

struct FileLink {
    id: i64,
    name: String,
    /// Perso : l'espace d'un fichier venu d'ailleurs.
    space: Option<crate::spaces::SpaceTag>,
    /// « PDF · 2,4 Mo » : s'efface en premier quand la ligne se resserre.
    kind: String,
    /// « il y a 3 h »
    ago: String,
    thumb: bool,
    icon: &'static str,
}

#[derive(Template)]
#[template(path = "dashboard/_files.html")]
struct FilesWidget {
    /// Faux si les fichiers ne sont pas activés sur ce serveur.
    enabled: bool,
    items: Vec<FileLink>,
    /// Fichiers de l'espace au total, s'il y en a plus que de lignes.
    total: i64,
    /// Perso : les fichiers de tous les espaces (le texte le dit).
    overview: bool,
    /// Fichiers est affiché dans cet espace : « En envoyer un » y mène.
    tool: bool,
}

/// `GET /widgets/files?w=2&h=1` : les derniers fichiers de l'espace actif.
pub async fn recent_files(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(size): Query<SizeQuery>,
) -> AppResult<Response> {
    if state.config.files.is_none() {
        return Ok(web::html(FilesWidget {
            enabled: false,
            items: Vec::new(),
            total: 0,
            overview: false,
            tool: false,
        }));
    }
    let now = time::now();
    // Une rangée large en montre deux par ligne (app.css, `.file-links`) : quatre, sur deux lignes si elles y tiennent.
    let limit = match size.get() {
        Some((3.., 1)) => 4,
        _ => size.items([2, 5, 9, 13], 5),
    };
    // Perso : les fichiers de tous les espaces.
    let scope = ctx.scope(false);
    let items = sqlx::query!(
        r#"SELECT id AS "id!", space_id, name, mime, size, updated_at, thumb
           FROM files WHERE space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1) AND (?2 IS NULL AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR space_id = ?2) AND expires_at IS NULL
           ORDER BY updated_at DESC, id DESC
           LIMIT ?3"#,
        ctx.user.id,
        scope,
        limit
    )
    .fetch_all(&state.db)
    .await?
    .into_iter()
    .map(|row| FileLink {
        id: row.id,
        space: ctx.tag_of(row.space_id),
        kind: format!(
            "{} · {}",
            files::kind_label(&row.mime),
            files::human_size(row.size)
        ),
        ago: time::ago(row.updated_at, now),
        thumb: row.thumb == 1,
        icon: files::icon_for(&row.mime),
        name: row.name,
    })
    .collect();
    let total = sqlx::query_scalar!(
        "SELECT count(*) FROM files WHERE space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1) AND (?2 IS NULL AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR space_id = ?2) AND expires_at IS NULL",
        ctx.user.id,
        scope
    )
    .fetch_one(&state.db)
    .await?;
    Ok(web::html(FilesWidget {
        enabled: true,
        items,
        total,
        overview: ctx.active.is_overview(),
        tool: ctx.tools.is_shown("files"),
    }))
}

// ---------------------------------------------------------------------
// Widget « Partages actifs »
// ---------------------------------------------------------------------

struct ShareItem {
    file_id: i64,
    name: String,
    /// Perso : l'espace d'un fichier venu d'ailleurs.
    space: Option<crate::spaces::SpaceTag>,
    /// « dans 3 h »
    left: String,
    icon: &'static str,
}

#[derive(Template)]
#[template(path = "dashboard/_shares.html")]
struct SharesWidget {
    items: Vec<ShareItem>,
    /// Liens valables au total, s'il y en a plus que de lignes.
    total: i64,
    overview: bool,
}

/// `GET /widgets/shares?w=2&h=1` : les liens de partage encore valables des
/// fichiers du compte (ceux de ses espaces, Perso les réunit), les plus
/// proches de l'échéance d'abord. Mêmes conditions que la liste des fichiers
/// (`files::share::shared_files`) : le créateur du lien a encore accès à
/// l'espace du fichier. Révoquer se fait depuis le fichier.
pub async fn shares(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(size): Query<SizeQuery>,
) -> AppResult<Response> {
    let now = time::now();
    let limit = size.items([1, 4, 8, 12], 4);
    let scope = ctx.scope(false);
    // raccourci : requête sans macro (pas de `.sqlx` à régénérer), à passer à `query!` au prochain `cargo sqlx prepare`.
    let rows: Vec<(i64, i64, String, String, i64)> = sqlx::query_as(
        r#"SELECT f.id, f.space_id, f.name, f.mime, l.expires_at
           FROM share_links l JOIN files f ON f.id = l.file_id
           WHERE f.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
             AND (?2 IS NULL AND f.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR f.space_id = ?2)
             AND f.expires_at IS NULL AND l.revoked_at IS NULL AND l.expires_at > ?3
             AND f.space_id IN (SELECT space_id FROM space_access WHERE user_id = l.user_id)
           ORDER BY l.expires_at, l.id"#,
    )
    .bind(ctx.user.id)
    .bind(scope)
    .bind(now)
    .fetch_all(&state.db)
    .await?;
    let total = i64::try_from(rows.len()).unwrap_or(i64::MAX);
    let items = rows
        .into_iter()
        .take(usize::try_from(limit).unwrap_or(4))
        .map(|(file_id, space_id, name, mime, expires_at)| ShareItem {
            file_id,
            space: ctx.tag_of(space_id),
            left: format!("dans {}", crate::tools::time_left(expires_at, now)),
            icon: files::icon_for(&mime),
            name,
        })
        .collect();
    Ok(web::html(SharesWidget {
        items,
        total,
        overview: ctx.active.is_overview(),
    }))
}

// ---------------------------------------------------------------------
// Widget « Note rapide »
// ---------------------------------------------------------------------

#[derive(Template)]
#[template(path = "dashboard/_quick_note.html")]
struct QuickNoteWidget {
    /// Note qui vient d'être créée : (identifiant, nom de l'espace).
    created: Option<(i64, String)>,
    spaces: Vec<Space>,
    active: Space,
    /// Perso : le choix de l'espace se montre.
    overview: bool,
}

fn quick_note_widget(ctx: &Ctx, created: Option<(i64, String)>) -> Response {
    web::html(QuickNoteWidget {
        created,
        spaces: ctx.spaces.clone(),
        active: ctx.active.clone(),
        overview: ctx.active.is_overview(),
    })
}

/// `GET /widgets/quick-note` : le champ de titre.
pub async fn quick_note(ctx: Ctx) -> AppResult<Response> {
    Ok(quick_note_widget(&ctx, None))
}

#[derive(Deserialize)]
pub struct QuickNoteForm {
    title: String,
    /// Espace de la note ; l'espace actif sans précision.
    space_id: Option<i64>,
}

/// `POST /widgets/quick-note` : crée une note à ce titre (voir
/// `notes::create_note`, aussi celle de la barre de commandes) dans l'espace
/// choisi, et rend le widget avec le lien vers elle. Un titre vide ne crée rien.
pub async fn add_quick_note(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<QuickNoteForm>,
) -> AppResult<Response> {
    let space = match form.space_id {
        Some(id) => ctx.space_by_id(id).ok_or(AppError::NotFound)?,
        None => &ctx.active,
    };
    let title: String = form
        .title
        .trim()
        .chars()
        .take(crate::notes::TITLE_MAX_CHARS)
        .collect();
    if title.is_empty() {
        return Ok(quick_note_widget(&ctx, None));
    }
    let id = crate::notes::create_note(&state.db, ctx.user.id, space.id, &title).await?;
    Ok(quick_note_widget(&ctx, Some((id, space.name.clone()))))
}

// ---------------------------------------------------------------------
// Widget « Réglages rapides »
// ---------------------------------------------------------------------

#[derive(Template)]
#[template(path = "dashboard/_settings.html")]
struct SettingsWidget {
    /// `dark`, `light`, ou vide pour suivre le système.
    theme: String,
    compact: bool,
    /// « 2 agendas · mis à jour il y a 20 min », vide sans agenda.
    calendars: String,
    /// Agendas dont la dernière lecture a échoué.
    calendar_errors: i64,
    /// « 34 fichiers · 1,2 Go », vide si les fichiers ne sont pas activés.
    storage: String,
    /// Fichiers est affiché dans cet espace : la ligne mène à l'onglet.
    files_tool: bool,
}

/// `GET /widgets/settings?w=2&h=1` : thème, état des agendas, place prise
/// par les fichiers (tous espaces confondus : ce sont des réglages du compte).
pub async fn quick_settings(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(size): Query<SizeQuery>,
) -> AppResult<Response> {
    let now = time::now();
    let sources = sqlx::query!(
        r#"SELECT last_fetched_at AS "last_fetched_at?: i64", last_error IS NOT NULL AS "failed!: bool"
           FROM agendas_vus WHERE user_id = ?"#,
        ctx.user.id
    )
    .fetch_all(&state.db)
    .await?;
    let calendars = match sources.len() {
        0 => String::new(),
        n => {
            let count = if n == 1 {
                "1 agenda".to_string()
            } else {
                format!("{n} agendas")
            };
            match sources.iter().filter_map(|s| s.last_fetched_at).min() {
                Some(ts) => format!("{count} · mis à jour {}", time::ago(ts, now)),
                None => format!("{count} · jamais mis à jour"),
            }
        }
    };
    let calendar_errors = sources.iter().filter(|s| s.failed).count();

    let storage = if state.config.files.is_some() {
        let used = sqlx::query!(
            r#"SELECT count(*) AS "n!: i64", coalesce(sum(size), 0) AS "bytes!: i64"
               FROM files
               WHERE (expires_at IS NULL AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1))
                  OR (expires_at IS NOT NULL AND user_id = ?1)"#,
            ctx.user.id
        )
        .fetch_one(&state.db)
        .await?;
        let files = if used.n <= 1 {
            format!("{} fichier", used.n)
        } else {
            format!("{} fichiers", used.n)
        };
        format!("{files} · {}", files::human_size(used.bytes))
    } else {
        String::new()
    };

    Ok(web::html(SettingsWidget {
        theme: ctx.user.theme.clone().unwrap_or_default(),
        compact: size.compact(),
        calendars,
        calendar_errors: i64::try_from(calendar_errors).unwrap_or(0),
        storage,
        files_tool: ctx.tools.is_shown("files"),
    }))
}

// ---------------------------------------------------------------------
// Widget « Conversions »
// ---------------------------------------------------------------------

#[derive(Template)]
#[template(path = "dashboard/_conversions.html")]
struct ConversionsWidget {
    jobs: crate::tools::JobsPanel,
    /// `?w=2&h=1` à redemander tant qu'une tâche tourne (vide sans taille).
    query: String,
    /// Outils est affiché dans cet espace : « Convertir un fichier » y mène.
    tool: bool,
}

/// `GET /widgets/conversions?w=2&h=1` : les conversions et compressions en
/// cours ou finies depuis moins de 10 minutes (même liste que l'indicateur ;
/// Perso : celles de tous les espaces). 404 sans service de conversion.
pub async fn conversions(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(size): Query<SizeQuery>,
) -> AppResult<Response> {
    if state.config.work_dir.is_none() {
        return Err(AppError::NotFound);
    }
    let mut jobs = crate::tools::panel(&state, ctx.user.id, ctx.scope(false)).await?;
    // Celles qui tournent d'abord (tri stable : les plus récentes en tête) ;
    // `fit()` retire ce qui ne tient pas et le dit.
    jobs.items
        .sort_by_key(|job| !matches!(job.state.as_str(), "queued" | "running"));
    jobs.items
        .truncate(usize::try_from(size.items([3, 5, 9, 12], 5)).unwrap_or(5));
    if size.v == Some(jobs.empreinte()) {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    let query = size
        .get()
        .map(|(w, h)| format!("?w={w}&amp;h={h}"))
        .unwrap_or_default();
    Ok(web::html(ConversionsWidget {
        jobs,
        query,
        tool: ctx.tools.is_shown("tools"),
    }))
}
