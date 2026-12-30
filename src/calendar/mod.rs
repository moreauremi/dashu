//! Emploi du temps : vues jour, semaine et mois des événements importés par iCal.

pub mod a_rendre;
pub mod ajout;
pub mod changements;
pub mod courbe;
pub mod events;
pub mod google;
pub mod groupe;
pub mod ical;
pub mod liens;
pub mod mois;
pub mod rrule;
pub mod sync;
pub mod view;

use askama::Template;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use chrono::{Datelike, Duration, NaiveDate};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::AppState;
use crate::auth::ratelimit;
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
    /// `week` (par défaut), `day` ou `month` (téléphone : la semaine y retombe sur le Jour).
    view: Option<String>,
    /// Jour affiché, `AAAA-MM-JJ` (par défaut : aujourd'hui).
    date: Option<String>,
}

/// État de synchro d'une source, affiché quand la dernière tentative a échoué.
struct SourceIssue {
    name: String,
    /// Voir [`lecture_ratee`].
    message: String,
}

/// Plusieurs agendas pas lus : une seule phrase, vraie aussi pour un agenda jamais lu.
pub(crate) const LECTURES_RATEES: &str = "Survol n'a pas pu relire tous tes agendas\u{a0}: les dates déjà lues restent affichées. Réessaie plus tard\u{a0}; le détail est dans Réglages › Agenda et tâches.";

/// Ce que dit un agenda dont la dernière lecture a échoué, partout.
pub(crate) fn lecture_ratee(erreur: &str, lu: Option<i64>, now: i64) -> String {
    match lu {
        Some(lu) => format!(
            "Survol n'a pas pu relire cet agenda ({erreur}). Tu vois les dates de la dernière lecture, {}.",
            time::ago(lu, now)
        ),
        None => format!(
            "Survol n'a pas pu lire cet agenda ({erreur}). Aucune date n'a encore été lue\u{a0}: vérifie le lien."
        ),
    }
}

/// « Mis à jour il y a 12 min », partout où un agenda va bien.
pub(crate) fn lecture(lu: Option<i64>, now: i64) -> String {
    match lu {
        Some(lu) => format!("Mis à jour {}", time::ago(lu, now)),
        None => "Jamais mis à jour".into(),
    }
}

#[derive(Template)]
#[template(path = "calendar/page.html")]
struct CalendarPage {
    shell: Shell,
    title: String,
    is_week: bool,
    is_month: bool,
    /// Téléphone : titre en deux lignes (« 21 décembre » / « lundi · semaine 52 »).
    title_main: String,
    title_sub: String,
    /// La semaine du jour affiché : téléphone, vue Jour ; ordinateur, vue Semaine.
    courbe: Option<courbe::Courbe>,
    /// Téléphone, vue Mois : les mois affichés, et de quoi en voir d'autres.
    months: Vec<MonthBlock>,
    earlier_href: String,
    later_href: String,
    /// Ordinateur, vue Mois : le mois demandé, en semaines entières.
    cases: Vec<mois::Case>,
    mois_vide: bool,
    /// Bascule Jour ↔ Mois de l'en-tête du téléphone.
    toggle_href: String,
    grid: Grid,
    prev_href: String,
    next_href: String,
    today_href: String,
    /// La période affichée n'est pas celle d'aujourd'hui : le téléphone propose d'y revenir.
    ailleurs: bool,
    week_href: String,
    day_href: String,
    month_href: String,
    /// URL de la page courante, pour y revenir après « Relire ».
    self_href: String,
    has_sources: bool,
    /// L'agenda du groupe, sur sa page Membres ; vide si l'espace n'est partagé avec personne.
    groupe_href: String,
    /// Un agenda iCal ou au moins un événement de dashu dans l'espace, ou une tâche datée dans la période.
    has_items: bool,
    /// Rien ici, mais un agenda ailleurs : cette page dans Perso.
    perso: Option<String>,
    /// « Nouvel événement », sur le jour affiché.
    new_href: String,
    /// « Ta semaine · le plus chargé : jeudi, 8 h · Mis à jour il y a 12 min »
    sous_titre: String,
    issues: Vec<SourceIssue>,
}

/// Barre fine sous un jour du Mois : un événement, dans la couleur de son espace (Perso : de son
/// agenda), ou une tâche à rendre, après eux.
pub struct MonthBar {
    pub color: u8,
    pub space: String,
}

pub struct MonthDay {
    pub iso: String,
    pub day: u32,
    pub label: String,
    pub is_today: bool,
    pub is_weekend: bool,
    /// Colonne (1 = lundi) du premier jour du mois, 0 pour les autres : place le jour dans la grille.
    pub first_col: u32,
    pub bars: Vec<MonthBar>,
    /// Ce que disent les barres : « événements prévus », « tâches à faire », ou rien.
    pub prevu: &'static str,
}

pub struct MonthBlock {
    pub label: String,
    /// Le mois du jour demandé : la page s'y place.
    pub current: bool,
    pub days: Vec<MonthDay>,
}

/// Au plus quatre barres par jour : au-delà, le Jour dit le reste.
const MONTH_BARS: usize = 4;
/// Mois montrés avant et après le mois demandé.
const MONTHS_BEFORE: i32 = 1;
const MONTHS_AFTER: i32 = 6;

const STRIP_LETTERS: [&str; 7] = ["L", "M", "M", "J", "V", "S", "D"];

/// Le premier jour du mois `delta` mois après celui de `date`.
fn month_start(date: NaiveDate, delta: i32) -> NaiveDate {
    let index = date.year() * 12 + date.month0() as i32 + delta;
    NaiveDate::from_ymd_opt(index.div_euclid(12), index.rem_euclid(12) as u32 + 1, 1)
        .unwrap_or(date)
}

/// Les mois du Mois du téléphone, du premier au dernier : chaque jour avec ses barres (un événement, une
/// barre, pour chaque jour qu'il touche ; journée entière et événements sur plusieurs jours compris),
/// puis celles de ses tâches pas encore faites.
pub(crate) fn month_blocks(
    events: &[EventRow],
    taches: &[a_rendre::Tache],
    around: NaiveDate,
    today: NaiveDate,
) -> Vec<MonthBlock> {
    (-MONTHS_BEFORE..=MONTHS_AFTER)
        .map(|delta| {
            let first = month_start(around, delta);
            let next = month_start(around, delta + 1);
            let days = (0..(next - first).num_days())
                .map(|offset| {
                    let day = first + Duration::days(offset);
                    let (from, to) = (
                        time::day_start(day),
                        time::day_start(day + Duration::days(1)),
                    );
                    let mut bars: Vec<MonthBar> = events
                        .iter()
                        .filter(|e| e.ends_at > from && e.starts_at < to)
                        .take(MONTH_BARS)
                        .map(|e| MonthBar {
                            color: ical::subject_color(&e.title),
                            space: e.tag_color.clone(),
                        })
                        .collect();
                    let mut marques = taches
                        .iter()
                        .filter(|t| t.jour == day && !t.faite)
                        .map(|t| MonthBar {
                            color: 0,
                            space: t.couleur.clone(),
                        })
                        .peekable();
                    let prevu = match (bars.is_empty(), marques.peek().is_none()) {
                        (true, true) => "",
                        (false, true) => "événements prévus",
                        (true, false) => "tâches à faire",
                        (false, false) => "événements prévus et tâches à faire",
                    };
                    let place = MONTH_BARS - bars.len();
                    bars.extend(marques.take(place));
                    MonthDay {
                        iso: day.format("%Y-%m-%d").to_string(),
                        day: day.day(),
                        label: capitalize(&time::date_long(day)),
                        is_today: day == today,
                        is_weekend: day.weekday().number_from_monday() > 5,
                        first_col: if offset == 0 {
                            day.weekday().number_from_monday()
                        } else {
                            0
                        },
                        bars,
                        prevu,
                    }
                })
                .collect();
            MonthBlock {
                label: format!(
                    "{} {}",
                    capitalize(time::month_name(first.month0())),
                    first.year()
                ),
                current: delta == 0,
                days,
            }
        })
        .collect()
}

/// Affichage de l'agenda réglé sur le compte (Réglages › Agenda et tâches).
pub struct Prefs {
    /// Heures montrées au moins par la grille ; `None` : automatique.
    pub hours: (Option<u32>, Option<u32>),
    /// `auto`, `5` ou `7`.
    pub week: String,
}

impl Prefs {
    pub fn of(user: &crate::auth::session::User) -> Self {
        let hour = |h: Option<i64>| h.and_then(|h| u32::try_from(h).ok());
        Prefs {
            hours: (hour(user.cal_start_hour), hour(user.cal_end_hour)),
            week: user.cal_week.clone(),
        }
    }
}

/// Les jours d'une semaine à afficher, selon le réglage : le week-end
/// toujours (`7`), jamais (`5`), ou s'il s'y passe quelque chose (`auto`).
/// Rend aussi le nombre d'événements du week-end laissés hors de la grille.
/// `taches` : les tâches datées de ce week-end, qui comptent comme eux.
pub(crate) fn week_days(
    monday: NaiveDate,
    events: &[EventRow],
    taches: usize,
    week: &str,
) -> (Vec<NaiveDate>, usize) {
    let saturday = time::day_start(monday + Duration::days(5));
    let next_monday = time::day_start(monday + Duration::days(7));
    let on_weekend = events
        .iter()
        .filter(|e| e.ends_at > saturday && e.starts_at < next_monday)
        .count()
        + taches;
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
    let hours = (
        prefs.hours.0.unwrap_or(view::DEFAULT_FIRST_HOUR),
        prefs.hours.1.unwrap_or(view::DEFAULT_LAST_HOUR),
    );
    let mut grid = view::build_with(dates, events, now, hours);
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
    headers: HeaderMap,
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
        // chrono lit des années à six chiffres : au bord de son calendrier, ajouter des jours panique.
        .filter(|d| (1..=9998).contains(&d.year()))
        .unwrap_or(today);
    let view_name = match query.view.as_deref() {
        Some("day") => "day",
        Some("month") => "month",
        _ => "week",
    };
    let (is_week, is_month) = (view_name == "week", view_name == "month");
    let (user, space) = (ctx.user.id, ctx.active.id);
    let overview = is_overview(&ctx.active);

    // Jours demandés à la base : la semaine entière (lundi -> dimanche) ou un seul jour.
    let monday = time::monday_of(date);
    let (first, last) = if is_week {
        (monday, monday + Duration::days(6))
    } else if is_month {
        (
            month_start(date, -MONTHS_BEFORE),
            month_start(date, MONTHS_AFTER + 1) - Duration::days(1),
        )
    } else {
        (date, date)
    };
    let events = events_between(&state.db, user, space, overview, first, last).await?;
    let taches = a_rendre::entre(&state.db, &ctx, first, last).await?;
    let has_taches = !taches.is_empty();
    // La case qu'on vient de toucher : htmx nomme son formulaire (`_a_rendre.html`), redirection comprise.
    let garde: Option<i64> = headers
        .get("hx-trigger")
        .and_then(|v| v.to_str().ok()?.strip_prefix("tache-")?.parse().ok());

    let prefs = Prefs::of(&ctx.user);
    let (dates, hidden) = if is_week {
        let samedi = monday + Duration::days(5);
        let ce_week_end = taches
            .iter()
            .filter(|t| t.jour >= samedi && (!t.faite || Some(t.id) == garde))
            .count();
        week_days(monday, &events, ce_week_end, &prefs.week)
    } else {
        (vec![date], 0)
    };
    // Le Mois n'a pas de grille horaire : un jour vide suffit à la page.
    let mut grid = if is_month {
        grid_for(&dates, &[], now, &prefs, 0)
    } else if is_week {
        grid_for(&dates, &events, now, &prefs, hidden)
    } else {
        view::build_day(date, &events, now, prefs.hours)
    };

    let href = |view: &str, day: NaiveDate| {
        format!("/calendar?view={view}&date={}", day.format("%Y-%m-%d"))
    };

    let title = if is_week {
        format!("Semaine du {} {}", time::day_month(monday), monday.year())
    } else if is_month {
        format!(
            "{} {}",
            capitalize(time::month_name(date.month0())),
            date.year()
        )
    } else {
        capitalize(&time::date_long(date))
    };
    let (title_main, title_sub) = if is_month {
        (
            capitalize(time::month_name(date.month0())),
            date.year().to_string(),
        )
    } else {
        (
            time::day_month(date),
            format!(
                "{} · semaine {}",
                time::weekday(date.weekday()),
                date.iso_week().week()
            ),
        )
    };
    // Précédent, suivant : un jour, une semaine, ou le premier du mois voisin.
    let voisin = |sens: i32| {
        if is_month {
            month_start(date, sens)
        } else {
            date + Duration::days(i64::from(sens) * if is_week { 7 } else { 1 })
        }
    };
    // La semaine en courbe, au-dessus de la grille : téléphone, vue Jour ; ordinateur, vue Semaine.
    let courbe = if is_month {
        None
    } else {
        Some(courbe::semaine(&state.db, &ctx, date, now, !is_week).await?)
    };
    let (months, cases) = if is_month {
        (
            month_blocks(&events, &taches, date, today),
            mois::cases(&events, &taches, date, today),
        )
    } else {
        (Vec::new(), Vec::new())
    };
    if !is_month {
        let au_plus = if is_week {
            a_rendre::PAR_JOUR
        } else {
            usize::MAX
        };
        grid.a_rendre = a_rendre::bande(
            &dates,
            taches,
            au_plus,
            garde,
            href(view_name, date),
            ctx.csrf.clone(),
        );
        grid.is_empty &= grid.a_rendre.is_none();
    }
    // Mois : le premier mois affiché (bouton « précédents ») et celui d'après le dernier.
    let earlier = month_start(date, -(MONTHS_BEFORE + MONTHS_AFTER));
    let later = month_start(date, MONTHS_AFTER + MONTHS_BEFORE);
    // Quitter le mois en cours mène à aujourd'hui, pas au jour de l'adresse.
    let vise = if is_month && month_start(today, 0) == month_start(date, 0) {
        today
    } else {
        date
    };
    let toggle_href = href(if is_month { "day" } else { "month" }, vise);

    let sources = sqlx::query!(
        r#"SELECT name AS "name!: String", last_fetched_at AS "last_fetched_at?: i64",
                  last_error AS "last_error?: String" FROM agendas_vus
           WHERE user_id = ?1 AND (?3 AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR space_id = ?2) ORDER BY name"#,
        user,
        space,
        overview
    )
    .fetch_all(&state.db)
    .await?;

    let has_events = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!: i64" FROM evenements_vus
           WHERE user_id = ?1 AND (?3 AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR space_id = ?2)"#,
        user,
        space,
        overview
    )
    .fetch_one(&state.db)
    .await?
        > 0;

    let last_sync = sources.iter().filter_map(|s| s.last_fetched_at).min();
    let sync_label = if sources.is_empty() {
        String::new()
    } else {
        lecture(last_sync, now)
    };
    let sync_label = match (overview, sync_label.is_empty()) {
        (true, true) => "Vue d'ensemble de tous les espaces".to_string(),
        (true, false) => format!("Vue d'ensemble de tous les espaces · {sync_label}"),
        (false, _) => sync_label,
    };
    let has_items = has_events || !sources.is_empty() || has_taches;
    let semaine = courbe
        .as_ref()
        .filter(|_| is_week && has_items)
        .map(|c| c.phrase());
    let sous_titre: Vec<String> = semaine
        .into_iter()
        .chain((!sync_label.is_empty()).then_some(sync_label))
        .collect();
    let issues = sources
        .iter()
        .filter_map(|s| {
            s.last_error.as_ref().map(|error| SourceIssue {
                name: s.name.clone(),
                message: lecture_ratee(error, s.last_fetched_at, now),
            })
        })
        .collect();

    let page = CalendarPage {
        title,
        is_week,
        is_month,
        title_main,
        title_sub,
        courbe,
        months,
        mois_vide: cases.iter().all(|c| c.hors_mois || c.lignes.is_empty()),
        cases,
        earlier_href: href("month", earlier),
        later_href: href("month", later),
        toggle_href,
        grid,
        prev_href: href(view_name, voisin(-1)),
        next_href: href(view_name, voisin(1)),
        today_href: href(view_name, today),
        ailleurs: if is_month {
            month_start(date, 0) != month_start(today, 0)
        } else {
            date != today
        },
        week_href: href("week", vise),
        day_href: href("day", vise),
        month_href: href("month", date),
        self_href: href(view_name, date),
        has_sources: !sources.is_empty(),
        groupe_href: if groupe::ouvert(&ctx, space).is_ok()
            && groupe::personnes(&state.db, space).await? > 1
        {
            format!("/settings/spaces/{space}/members#agenda-groupe")
        } else {
            String::new()
        },
        has_items,
        perso: if has_items {
            None
        } else {
            crate::dashboard::jour::journee_dans_perso(&state.db, &ctx, "/calendar").await?
        },
        new_href: format!("/calendar/events/new?date={}", date.format("%Y-%m-%d")),
        sous_titre: sous_titre.join(" · "),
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
    type Lu = (
        String,
        String,
        i64,
        i64,
        bool,
        Option<i64>,
        i64,
        String,
        String,
        Option<String>,
    );
    let rows: Vec<Lu> =
        sqlx::query_as(
            r#"SELECT e.title, e.location, e.starts_at, e.ends_at, e.all_day, e.event_id, e.space_id,
                      CASE WHEN e.space_id = ?2 THEN '' ELSE sp.name END,
                      CASE WHEN e.space_id = ?2 THEN '' ELSE sp.color END, e.auteur
               FROM agenda_items e
               JOIN spaces sp ON sp.id = e.space_id
               WHERE e.user_id = ?1 AND (?3 AND NOT e.doublon AND e.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR e.space_id = ?2) AND e.ends_at > ?4 AND e.starts_at < ?5
               ORDER BY e.starts_at, e.ends_at"#,
        )
        .bind(user)
        .bind(space)
        .bind(overview)
        .bind(from)
        .bind(to)
        .fetch_all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(
            |(
                title,
                location,
                starts_at,
                ends_at,
                all_day,
                event_id,
                espace,
                tag,
                tag_color,
                auteur,
            )| {
                EventRow {
                    href: crate::dashboard::jour::moment::adresse(
                        espace,
                        starts_at,
                        &title,
                        event_id.filter(|_| auteur.is_some()),
                    ),
                    title,
                    location: events::lieu_et_auteur(location, auteur.as_deref()),
                    starts_at,
                    ends_at,
                    all_day,
                    tag,
                    tag_color,
                    event_id,
                    auteur: auteur.unwrap_or_default(),
                }
            },
        )
        .collect())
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
        _ => week_days(monday, &events, 0, &prefs.week),
    };
    let has_sources = sqlx::query_scalar!(
        // Un agenda iCal ou un événement de dashu : il y a quelque chose à montrer.
        r#"SELECT count(*) AS "n!: i64" FROM (
               SELECT space_id FROM agendas_vus WHERE user_id = ?1
               UNION ALL SELECT space_id FROM evenements_vus WHERE user_id = ?1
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
    let sources = sync::a_relire(&state.db, ctx.user.id, Some(ctx.active.id), overview).await?;

    // De l'Accueil (« Relire l'agenda ») on y revient ; sinon, à l'Agenda.
    let next = local_path(form.next.as_deref().or(Some("/calendar")));
    let retour = see_other(if next == "/" || next.starts_with("/calendar") {
        next
    } else {
        "/calendar"
    });
    if !sources.is_empty()
        && let Err(attente) = ratelimit::passer(&state.debit_flux, &ctx.user.id)
    {
        ctx.flash_error(format!(
            "Trop de demandes d'affilée. Réessaie dans {attente}\u{a0}s."
        ))
        .await?;
        return Ok(retour);
    }

    match (sources.len(), sync::relire(&state, &sources).await) {
        (0, _) => {}
        (_, 0) => ctx.flash_ok("Agenda à jour").await?,
        _ => ctx.flash_error(LECTURES_RATEES).await?,
    }
    Ok(retour)
}

pub(crate) fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_agenda_jamais_lu_ne_montre_pas_de_derniere_lecture() {
        let jamais = lecture_ratee("serveur injoignable", None, 7200);
        assert!(jamais.ends_with("Aucune date n'a encore été lue\u{a0}: vérifie le lien."));
        let deja = lecture_ratee("serveur injoignable", Some(0), 7200);
        assert!(deja.contains("relire cet agenda (serveur injoignable)"));
        assert!(
            deja.ends_with("de la dernière lecture, il y a 2 h."),
            "{deja}"
        );
    }

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn event(title: &str, from: NaiveDate, to: NaiveDate, all_day: bool) -> EventRow {
        EventRow {
            title: title.into(),
            location: String::new(),
            starts_at: time::day_start(from) + if all_day { 0 } else { 9 * 3600 },
            ends_at: time::day_start(to) + if all_day { 0 } else { 10 * 3600 },
            all_day,
            tag: String::new(),
            tag_color: "teal".into(),
            event_id: None,
            auteur: String::new(),
            href: String::new(),
        }
    }

    #[test]
    fn le_mois_montre_huit_mois_dont_celui_du_jour() {
        let blocks = month_blocks(&[], &[], day(2026, 12, 21), day(2026, 12, 21));
        let labels: Vec<_> = blocks.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(labels.first(), Some(&"Novembre 2026"));
        assert_eq!(labels.last(), Some(&"Juin 2027"));
        assert_eq!(blocks.len(), 8);
        let current = blocks.iter().find(|b| b.current).unwrap();
        assert_eq!(current.label, "Décembre 2026");
        // Décembre 2026 commence un mardi : le premier jour porte sa colonne, les autres 0.
        assert_eq!(current.days.len(), 31);
        assert_eq!(current.days[0].first_col, 2);
        assert!(current.days[1..].iter().all(|d| d.first_col == 0));
        assert!(current.days[20].is_today && !current.days[19].is_today);
        // Le 21 est un lundi : le 19 et le 20 sont le week-end.
        assert!(current.days[18].is_weekend && current.days[19].is_weekend);
        assert!(!current.days[17].is_weekend && !current.days[20].is_weekend);
        // Année qui change : janvier 2027 existe.
        assert!(labels.contains(&"Janvier 2027"));
    }

    #[test]
    fn les_barres_suivent_les_evenements_de_chaque_jour() {
        let events = [
            // sur plusieurs jours : une barre le 22, le 23 et le 24 (fin exclusive)
            event("Séminaire", day(2026, 12, 22), day(2026, 12, 24), true),
            event("Cours", day(2026, 12, 22), day(2026, 12, 22), false),
        ];
        let blocks = month_blocks(&events, &[], day(2026, 12, 21), day(2026, 12, 21));
        let december = blocks.iter().find(|b| b.current).unwrap();
        let bars = |d: usize| december.days[d - 1].bars.len();
        assert_eq!((bars(21), bars(22), bars(23), bars(24)), (0, 2, 1, 0));
        assert_eq!(december.days[21].bars[0].space, "teal");
    }

    #[test]
    fn une_tache_a_rendre_marque_son_jour() {
        use a_rendre::tests::tache;
        let events = [event("Cours", day(2026, 12, 22), day(2026, 12, 22), false)];
        let mut taches: Vec<_> = (0..6).map(|id| tache(id, day(2026, 12, 22))).collect();
        taches.push(tache(6, day(2026, 12, 23)));
        taches.push(a_rendre::Tache {
            faite: true,
            ..tache(7, day(2026, 12, 24))
        });
        let blocks = month_blocks(&events, &taches, day(2026, 12, 21), day(2026, 12, 21));
        let december = blocks.iter().find(|b| b.current).unwrap();
        let jour = |d: usize| {
            let jour = &december.days[d - 1];
            (jour.bars.len(), jour.prevu)
        };
        assert_eq!(
            jour(22),
            (MONTH_BARS, "événements prévus et tâches à faire")
        );
        // L'événement d'abord.
        assert_eq!(december.days[21].bars[0].space, "teal");
        assert_eq!(jour(23), (1, "tâches à faire"));
        // Faite, elle ne le marque plus.
        assert_eq!(jour(24), (0, ""));
    }

    #[test]
    fn le_changement_d_heure_ne_decale_pas_les_jours() {
        // Dimanche 29 mars 2026, 23 heures : une journée entière ne touche ni le 28 ni le 30.
        let events = [event("Férié", day(2026, 3, 29), day(2026, 3, 30), true)];
        let blocks = month_blocks(&events, &[], day(2026, 3, 1), day(2026, 3, 1));
        let march = blocks.iter().find(|b| b.current).unwrap();
        let bars = |d: usize| march.days[d - 1].bars.len();
        assert_eq!((bars(28), bars(29), bars(30)), (0, 1, 0));
    }

    #[test]
    fn au_plus_quatre_barres_par_jour() {
        let events: Vec<_> = (0..7)
            .map(|i| {
                event(
                    &format!("Cours {i}"),
                    day(2026, 12, 21),
                    day(2026, 12, 21),
                    false,
                )
            })
            .collect();
        let blocks = month_blocks(&events, &[], day(2026, 12, 21), day(2026, 12, 21));
        let december = blocks.iter().find(|b| b.current).unwrap();
        assert_eq!(december.days[20].bars.len(), MONTH_BARS);
    }
}
