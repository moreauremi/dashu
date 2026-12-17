//! Emploi du temps : vues jour et semaine des événements importés par iCal.

pub mod events;
pub mod google;
pub mod ical;
pub mod sync;
pub mod view;

use askama::Template;
use axum::extract::{Query, State};
use axum::response::Response;
use chrono::{Datelike, Duration, NaiveDate};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::spaces::Space;
use crate::time;
use crate::web::{self, AppResult, local_path, see_other};
use view::{EventRow, Grid};

/// Perso sert de vue d'ensemble : son agenda réunit les agendas de tous les
/// espaces (cours d'École, planning d'Entreprise, ceux des espaces créés, et ses
/// propres sources). Les autres espaces n'affichent que leurs propres sources.
/// Même règle pour le widget « Prochain événement » et l'API.
pub fn is_overview(space: &Space) -> bool {
    space.is_overview()
}

#[derive(Deserialize)]
pub struct PageQuery {
    /// `week` (par défaut) ou `day`.
    view: Option<String>,
    /// Jour affiché, `AAAA-MM-JJ` (par défaut : aujourd'hui).
    date: Option<String>,
}

/// État de synchro d'une source, affiché quand la dernière tentative a échoué.
struct SourceIssue {
    name: String,
    error: String,
    /// « dernière synchro réussie il y a 3 h », ou « jamais synchronisé ».
    last_ok: String,
}

#[derive(Template)]
#[template(path = "calendar/page.html")]
struct CalendarPage {
    shell: Shell,
    title: String,
    is_week: bool,
    grid: Grid,
    prev_href: String,
    next_href: String,
    today_href: String,
    week_href: String,
    day_href: String,
    /// URL de la page courante, pour y revenir après « Rafraîchir ».
    self_href: String,
    has_sources: bool,
    /// Un agenda iCal ou au moins un événement de dashu dans l'espace.
    has_items: bool,
    /// « Nouvel événement », sur le jour affiché.
    new_href: String,
    /// « Synchronisé il y a 12 min »
    sync_label: String,
    issues: Vec<SourceIssue>,
}

/// Affichage de l'agenda réglé sur le compte (Réglages › Agenda et tâches).
pub struct Prefs {
    /// Heures montrées au moins par la grille.
    pub hours: (u32, u32),
    /// `auto`, `5` ou `7`.
    pub week: String,
}

impl Prefs {
    pub fn of(user: &crate::auth::session::User) -> Self {
        let hour =
            |h: Option<i64>, default: u32| h.and_then(|h| u32::try_from(h).ok()).unwrap_or(default);
        Prefs {
            hours: (
                hour(user.cal_start_hour, view::DEFAULT_FIRST_HOUR),
                hour(user.cal_end_hour, view::DEFAULT_LAST_HOUR),
            ),
            week: user.cal_week.clone(),
        }
    }
}

/// Les jours d'une semaine à afficher, selon le réglage : le week-end
/// toujours (`7`), jamais (`5`), ou s'il s'y passe quelque chose (`auto`).
/// Rend aussi le nombre d'événements du week-end laissés hors de la grille.
pub(crate) fn week_days(
    monday: NaiveDate,
    events: &[EventRow],
    week: &str,
) -> (Vec<NaiveDate>, usize) {
    let saturday = time::day_start(monday + Duration::days(5));
    let next_monday = time::day_start(monday + Duration::days(7));
    let on_weekend = events
        .iter()
        .filter(|e| e.ends_at > saturday && e.starts_at < next_monday)
        .count();
    let (count, hidden) = match week {
        "7" => (7, 0),
        "5" => (5, on_weekend),
        _ if on_weekend > 0 => (7, 0),
        _ => (5, 0),
    };
    (
        (0..count).map(|i| monday + Duration::days(i)).collect(),
        hidden,
    )
}

/// La grille d'une semaine ou de quelques jours, aux heures du compte, avec
/// la mention du week-end laissé de côté.
fn grid_for(
    dates: &[NaiveDate],
    events: &[EventRow],
    now: i64,
    prefs: &Prefs,
    hidden: usize,
) -> view::Grid {
    let mut grid = view::build_with(dates, events, now, prefs.hours);
    if hidden > 0
        && let Some(friday) = dates.last()
    {
        grid.weekend_hidden = hidden;
        grid.weekend_href = format!(
            "/calendar?view=day&date={}",
            (*friday + Duration::days(1)).format("%Y-%m-%d")
        );
    }
    grid
}

/// `GET /calendar?view=week&date=2026-11-10`
pub async fn page(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(query): Query<PageQuery>,
) -> AppResult<Response> {
    // Outil masqué dans cet espace : retour à l'accueil (SPEC, « Outils par espace »).
    if let Some(back) = crate::registry::guard(&ctx, "calendar").await? {
        return Ok(back);
    }
    let now = time::now();
    let today = time::paris_date(now);
    let date = query
        .date
        .as_deref()
        .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
        .unwrap_or(today);
    let is_week = query.view.as_deref() != Some("day");
    let (user, space) = (ctx.user.id, ctx.active.id);
    let overview = is_overview(&ctx.active);

    // Jours demandés à la base : la semaine entière (lundi -> dimanche) ou un seul jour.
    let monday = time::monday_of(date);
    let (first, last) = if is_week {
        (monday, monday + Duration::days(6))
    } else {
        (date, date)
    };
    let events = events_between(&state.db, user, space, overview, first, last).await?;

    let prefs = Prefs::of(&ctx.user);
    let (dates, hidden) = if is_week {
        week_days(monday, &events, &prefs.week)
    } else {
        (vec![date], 0)
    };
    let grid = grid_for(&dates, &events, now, &prefs, hidden);

    let step = if is_week { 7 } else { 1 };
    let view_name = if is_week { "week" } else { "day" };
    let href = |view: &str, day: NaiveDate| {
        format!("/calendar?view={view}&date={}", day.format("%Y-%m-%d"))
    };

    let title = if is_week {
        format!("Semaine du {} {}", time::day_month(monday), monday.year())
    } else {
        capitalize(&time::date_long(date))
    };

    let sources = sqlx::query!(
        r#"SELECT name, last_fetched_at, last_error FROM calendar_sources
           WHERE user_id = ?1 AND (?3 AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR space_id = ?2) ORDER BY name"#,
        user,
        space,
        overview
    )
    .fetch_all(&state.db)
    .await?;

    let has_events = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!: i64" FROM events
           WHERE user_id = ?1 AND (?3 AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR space_id = ?2)"#,
        user,
        space,
        overview
    )
    .fetch_one(&state.db)
    .await?
        > 0;

    let last_sync = sources.iter().filter_map(|s| s.last_fetched_at).min();
    let sync_label = match last_sync {
        Some(ts) => format!("Synchronisé {}", time::ago(ts, now)),
        None if sources.is_empty() => String::new(),
        None => "Jamais synchronisé".into(),
    };
    let sync_label = match (overview, sync_label.is_empty()) {
        (true, true) => "Vue d'ensemble de tous les espaces".to_string(),
        (true, false) => format!("Vue d'ensemble de tous les espaces · {sync_label}"),
        (false, _) => sync_label,
    };
    let issues = sources
        .iter()
        .filter_map(|s| {
            s.last_error.as_ref().map(|error| SourceIssue {
                name: s.name.clone(),
                error: error.clone(),
                last_ok: match s.last_fetched_at {
                    Some(ts) => format!("dernière synchro réussie {}", time::ago(ts, now)),
                    None => "jamais synchronisé".into(),
                },
            })
        })
        .collect();

    let page = CalendarPage {
        title,
        is_week,
        grid,
        prev_href: href(view_name, date - Duration::days(step)),
        next_href: href(view_name, date + Duration::days(step)),
        today_href: href(view_name, today),
        week_href: href("week", date),
        day_href: href("day", date),
        self_href: href(view_name, date),
        has_sources: !sources.is_empty(),
        has_items: has_events || !sources.is_empty(),
        new_href: format!("/calendar/events/new?date={}", date.format("%Y-%m-%d")),
        sync_label,
        issues,
        shell: ctx.shell("calendar").await?,
    };
    Ok(web::html(page))
}

/// Événements qui touchent la période [first, last] (jours inclus) : ceux de
/// l'espace, ou ceux de tous les espaces si `overview` ; cours des flux iCal
/// et événements de dashu (vue `agenda_items`). Un événement venu d'un
/// autre espace porte le nom et la couleur de cet espace.
pub(crate) async fn events_between(
    db: &SqlitePool,
    user: i64,
    space: i64,
    overview: bool,
    first: NaiveDate,
    last: NaiveDate,
) -> AppResult<Vec<EventRow>> {
    let from = time::day_start(first);
    let to = time::day_start(last + Duration::days(1));
    let events = sqlx::query_as!(
        EventRow,
        r#"SELECT e.title AS "title!: String", e.location AS "location!: String",
                  e.starts_at AS "starts_at!: i64", e.ends_at AS "ends_at!: i64",
                  e.all_day AS "all_day!: bool", e.event_id AS "event_id: i64",
                  CASE WHEN e.space_id = ?2 THEN '' ELSE sp.name END AS "tag!: String",
                  CASE WHEN e.space_id = ?2 THEN '' ELSE sp.color END AS "tag_color!: String"
           FROM agenda_items e
           JOIN spaces sp ON sp.id = e.space_id
           WHERE e.user_id = ?1 AND (?3 AND e.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR e.space_id = ?2) AND e.ends_at > ?4 AND e.starts_at < ?5
           ORDER BY e.starts_at, e.ends_at"#,
        user,
        space,
        overview,
        from,
        to
    )
    .fetch_all(db)
    .await?;
    Ok(events)
}

/// Grille du widget « Calendrier » du dashboard, avec les mêmes règles que
/// la page Agenda (Perso réunit tous les espaces) : aujourd'hui pour un
/// widget d'une colonne, trois jours à partir d'aujourd'hui pour deux, la
/// semaine au-delà (le week-end seulement s'il s'y passe quelque chose).
/// Renvoie aussi s'il existe au moins un agenda à montrer.
pub async fn widget_grid(
    db: &SqlitePool,
    user: i64,
    space: &Space,
    columns: u8,
    now: i64,
    prefs: &Prefs,
) -> AppResult<(Grid, bool)> {
    let overview = is_overview(space);
    let today = time::paris_date(now);
    let monday = time::monday_of(today);
    let (first, last) = match columns {
        1 => (today, today),
        2 => (today, today + Duration::days(2)),
        _ => (monday, monday + Duration::days(6)),
    };
    let events = events_between(db, user, space.id, overview, first, last).await?;
    let (dates, hidden) = match columns {
        1 | 2 => (
            (0..=(last - first).num_days())
                .map(|i| first + Duration::days(i))
                .collect(),
            0,
        ),
        _ => week_days(monday, &events, &prefs.week),
    };
    let has_sources = sqlx::query_scalar!(
        // Un agenda iCal ou un événement de dashu : il y a quelque chose à montrer.
        r#"SELECT count(*) AS "n!: i64" FROM (
               SELECT space_id FROM calendar_sources WHERE user_id = ?1
               UNION ALL SELECT space_id FROM events WHERE user_id = ?1
           )
           WHERE (?3 AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR space_id = ?2)"#,
        user,
        space.id,
        overview
    )
    .fetch_one(db)
    .await?
        > 0;
    Ok((grid_for(&dates, &events, now, prefs, hidden), has_sources))
}

#[derive(Deserialize)]
pub struct RefreshForm {
    pub(crate) next: Option<String>,
}

/// `POST /calendar/refresh` : resynchronise tout de suite les sources de l'espace actif
/// (toutes, depuis Perso).
pub async fn refresh(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<RefreshForm>,
) -> AppResult<Response> {
    // Depuis Perso (vue d'ensemble), on resynchronise toutes les sources.
    let overview = is_overview(&ctx.active);
    let sources = sqlx::query!(
        r#"SELECT id AS "id!", ical_url FROM calendar_sources
           WHERE user_id = ?1 AND (?3 AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR space_id = ?2)"#,
        ctx.user.id,
        ctx.active.id,
        overview
    )
    .fetch_all(&state.db)
    .await?;

    let mut failures = 0;
    for source in &sources {
        if sync::sync_source(&state, source.id, &source.ical_url)
            .await
            .is_err()
        {
            failures += 1;
        }
    }
    match (sources.len(), failures) {
        (0, _) => {}
        (_, 0) => ctx.flash_ok("Agenda à jour").await?,
        _ => {
            ctx.flash_error(
                "La synchro a échoué : la dernière version connue reste affichée. Réessaie plus tard ; le détail est dans Réglages › Agenda.",
            )
            .await?
        }
    }

    let next = local_path(form.next.as_deref());
    Ok(see_other(if next.starts_with("/calendar") {
        next
    } else {
        "/calendar"
    }))
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}
