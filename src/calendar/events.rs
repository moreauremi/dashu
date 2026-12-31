//! Événements créés dans dashu (SPEC, « Événements et Google Agenda ») :
//! formulaire de création et de modification, suppression. Un événement est à
//! son auteur, qui seul le modifie. Dans un espace partagé, il peut le montrer
//! à tout le groupe (`partage`) : les membres le lisent par la vue
//! `evenements_vus`, et le propriétaire de l'espace peut le supprimer.
//!
//! Un événement coché « Aussi dans Google Agenda » est copié chez Google par
//! `calendar::google` ; ici, on note seulement qu'il y a un changement à
//! envoyer (`google_dirty`) et on lance l'envoi.

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::{Duration, NaiveDate, NaiveTime, Timelike};
use serde::Deserialize;

use super::google;
use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::time;
use crate::verrou::a_un_autre;
use crate::web::{self, AppError, AppResult, see_other};

const TITLE_MAX_CHARS: usize = 200;
const LOCATION_MAX_CHARS: usize = 200;

#[derive(Template)]
#[template(path = "calendar/event.html")]
struct EventPage {
    shell: Shell,
    /// `None` : nouvel événement.
    id: Option<i64>,
    title: String,
    date: String,
    start: String,
    end: String,
    all_day: bool,
    location: String,
    space_id: i64,
    /// Les espaces du compte où il n'est pas seul : le choix « Qui le voit ».
    partages: Vec<i64>,
    /// « Tout le groupe ».
    partage: bool,
    /// Adresse du compte Google relié, si Google Agenda est connecté.
    google_email: Option<String>,
    /// Google est configuré sur ce serveur (sinon, rien n'en parle).
    google_available: bool,
    google: bool,
    /// État de la copie dans Google : (`ok`, `pending` ou `error`, texte).
    sync: Option<(&'static str, String)>,
    error: Option<String>,
    /// Le champ refusé, vide sans erreur.
    champ: &'static str,
    back: String,
}

#[derive(Deserialize)]
pub struct NewQuery {
    date: Option<String>,
}

impl EventPage {
    /// « Réseaux, 12 janvier » : le titre d'un tableau créé depuis l'événement.
    fn titre_du_tableau(&self) -> String {
        match NaiveDate::parse_from_str(&self.date, "%Y-%m-%d") {
            Ok(jour) => format!("{}, {}", self.title, time::day_month(jour)),
            Err(_) => self.title.clone(),
        }
    }
}

#[derive(Deserialize)]
pub struct EventForm {
    pub(crate) title: String,
    pub(crate) date: String,
    #[serde(default)]
    pub(crate) start: String,
    #[serde(default)]
    pub(crate) end: String,
    pub(crate) all_day: Option<String>,
    #[serde(default)]
    pub(crate) location: String,
    pub(crate) space_id: String,
    /// `moi` ou `groupe` ; absent : inchangé, et privé pour un nouvel événement.
    pub(crate) visible: Option<String>,
    pub(crate) google: Option<String>,
}

/// Un formulaire valide.
pub(crate) struct Valid {
    pub(crate) title: String,
    location: String,
    starts_at: i64,
    ends_at: i64,
    all_day: bool,
    pub(crate) space_id: i64,
    partage: Option<bool>,
    date: NaiveDate,
}

fn parse_time(text: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(text.trim(), "%H:%M").ok()
}

/// Une saisie refusée : le champ en cause (son `name`), et quoi faire.
pub(crate) struct Refus {
    champ: &'static str,
    pub(crate) message: String,
}

fn refus(champ: &'static str, message: &str) -> Refus {
    Refus {
        champ,
        message: message.into(),
    }
}

/// Vérifie le formulaire.
fn validate(ctx: &Ctx, form: &EventForm) -> Result<Valid, Refus> {
    validate_in(&ctx.all_spaces(), form)
}

/// Vérifie un événement, avec les espaces du compte. Aussi pour l'API.
pub(crate) fn validate_in(
    spaces: &[crate::spaces::Space],
    form: &EventForm,
) -> Result<Valid, Refus> {
    let title = form.title.trim().lines().collect::<Vec<_>>().join(" ");
    let title: String = title.chars().take(TITLE_MAX_CHARS).collect();
    if title.is_empty() {
        return Err(refus("title", "Donne un titre à l'événement."));
    }
    let location: String = form
        .location
        .trim()
        .chars()
        .take(LOCATION_MAX_CHARS)
        .collect();
    let date = NaiveDate::parse_from_str(form.date.trim(), "%Y-%m-%d")
        .map_err(|_| refus("date", "Le jour n'est pas une date valide."))?;
    let space_id: i64 = form
        .space_id
        .trim()
        .parse()
        .map_err(|_| refus("space_id", "Choisis un espace."))?;
    let space = spaces
        .iter()
        .find(|s| s.id == space_id)
        .filter(|s| !s.archived)
        .ok_or_else(|| refus("space_id", "Cet espace n'existe pas ou est archivé."))?;
    let all_day = form.all_day.is_some();
    let (starts_at, ends_at) = if all_day {
        (
            time::day_start(date),
            time::day_start(date + Duration::days(1)),
        )
    } else {
        let start =
            parse_time(&form.start).ok_or_else(|| refus("start", "Donne une heure de début."))?;
        let end = parse_time(&form.end).ok_or_else(|| refus("end", "Donne une heure de fin."))?;
        if end <= start {
            return Err(refus("end", "La fin doit venir après le début."));
        }
        (
            time::local_to_ts(date.and_time(start), time::PARIS),
            time::local_to_ts(date.and_time(end), time::PARIS),
        )
    };
    Ok(Valid {
        title,
        location,
        starts_at,
        ends_at,
        all_day,
        space_id: space.id,
        partage: form.visible.as_deref().map(|v| v == "groupe"),
        date,
    })
}

/// Agenda de l'espace de l'événement, sur sa semaine. Depuis Perso, qui
/// réunit les agendas de tous les espaces, on y reste.
pub(super) fn calendar_url(ctx: &Ctx, space_id: i64, date: NaiveDate) -> String {
    let path = format!("/calendar?view=week&date={}", date.format("%Y-%m-%d"));
    if ctx.active.is_overview() {
        return path;
    }
    match ctx.space_by_id(space_id) {
        Some(space) => crate::spaces::url::prefixed(&space.slug, &path),
        None => path,
    }
}

/// Les espaces du compte où il n'est pas seul.
async fn partages(state: &AppState, user: i64) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT space_id AS "id!: i64" FROM space_access a
           WHERE user_id = ? AND EXISTS (SELECT 1 FROM space_members m WHERE m.space_id = a.space_id)"#,
        user
    )
    .fetch_all(&state.db)
    .await?)
}

/// Le lieu, puis qui a créé l'événement s'il est à un autre membre du groupe :
/// « Salle 3 · par Inès Robert ».
pub(crate) fn lieu_et_auteur(lieu: String, auteur: Option<&str>) -> String {
    match auteur {
        None => lieu,
        Some(qui) if lieu.is_empty() => format!("par {qui}"),
        Some(qui) => format!("{lieu} · par {qui}"),
    }
}

/// « 09:00 » de l'heure ronde qui suit maintenant, et une heure après.
fn default_times(date: NaiveDate, now: i64) -> (String, String) {
    let local = time::paris(now);
    let hour = if date == time::paris_date(now) {
        (local.hour() + 1).min(22)
    } else {
        9
    };
    (format!("{hour:02}:00"), format!("{:02}:00", hour + 1))
}

/// `GET /calendar/events/new?date=2026-11-18`
pub async fn new_page(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(query): Query<NewQuery>,
) -> AppResult<Response> {
    let now = time::now();
    let date = query
        .date
        .as_deref()
        .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
        .unwrap_or_else(|| time::paris_date(now));
    let (start, end) = default_times(date, now);
    let linked = google::linked(&state, ctx.user.id).await?;
    let page = EventPage {
        id: None,
        title: String::new(),
        date: date.format("%Y-%m-%d").to_string(),
        start,
        end,
        all_day: false,
        location: String::new(),
        space_id: ctx.active.id,
        partages: partages(&state, ctx.user.id).await?,
        partage: false,
        google: linked.is_some(),
        google_email: linked.map(|l| l.email),
        google_available: state.config.google.is_some(),
        sync: None,
        error: None,
        champ: "",
        back: calendar_url(&ctx, ctx.active.id, date),
        shell: ctx.shell("calendar").await?,
    };
    Ok(web::html(page))
}

/// Le formulaire à nouveau, avec ce qui a été tapé et le message d'erreur.
async fn invalid(
    ctx: Ctx,
    state: &AppState,
    id: Option<i64>,
    form: EventForm,
    refus: Refus,
) -> AppResult<Response> {
    let linked = google::linked(state, ctx.user.id).await?;
    let date = NaiveDate::parse_from_str(form.date.trim(), "%Y-%m-%d")
        .unwrap_or_else(|_| time::paris_date(time::now()));
    let page = EventPage {
        id,
        title: form.title,
        date: form.date,
        start: form.start,
        end: form.end,
        all_day: form.all_day.is_some(),
        location: form.location,
        space_id: form.space_id.parse().unwrap_or(ctx.active.id),
        partages: partages(state, ctx.user.id).await?,
        partage: form.visible.as_deref() == Some("groupe"),
        google: form.google.is_some(),
        google_email: linked.map(|l| l.email),
        google_available: state.config.google.is_some(),
        sync: None,
        error: Some(refus.message),
        champ: refus.champ,
        back: calendar_url(&ctx, ctx.active.id, date),
        shell: ctx.shell("calendar").await?,
    };
    Ok((StatusCode::UNPROCESSABLE_ENTITY, web::html(page)).into_response())
}

/// `POST /calendar/events`
pub async fn create(
    ctx: Ctx,
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Form(form): axum::Form<EventForm>,
) -> AppResult<Response> {
    let valid = match validate(&ctx, &form) {
        Ok(valid) => valid,
        Err(refus) => return invalid(ctx, &state, None, form, refus).await,
    };
    insert(&state, ctx.user.id, &valid, form.google.is_some()).await?;
    // L'écran de Messages dit lui-même « ajouté » : le message gardé en session ressortirait en double à la page suivante.
    if !headers.contains_key("x-message-local") {
        ctx.flash_ok(format!("Événement « {} » ajouté", valid.title))
            .await?;
    }
    Ok(see_other(&calendar_url(&ctx, valid.space_id, valid.date)))
}

/// Enregistre un événement valide ; il part vers Google Agenda si c'est
/// demandé et qu'un agenda est relié. Rend son identifiant. Aussi pour l'API.
pub(crate) async fn insert(
    state: &AppState,
    user: i64,
    valid: &Valid,
    google_wanted: bool,
) -> AppResult<i64> {
    let linked = google::linked(state, user).await?.is_some();
    let to_google = linked && google_wanted;
    let now = time::now();
    let partage = valid.partage == Some(true);
    let id = sqlx::query!(
        "INSERT INTO events (user_id, space_id, title, location, starts_at, ends_at, all_day,
                             google, google_dirty, created_at, updated_at, partage)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11,
                 ?12 AND EXISTS (SELECT 1 FROM space_members WHERE space_id = ?2))",
        user,
        valid.space_id,
        valid.title,
        valid.location,
        valid.starts_at,
        valid.ends_at,
        valid.all_day,
        to_google,
        to_google,
        now,
        now,
        partage
    )
    .execute(&state.db)
    .await?
    .last_insert_rowid();
    if to_google {
        google::push_soon(state, user);
    }
    Ok(id)
}

/// Un événement tel qu'il est en base.
#[derive(sqlx::FromRow)]
pub(crate) struct Stored {
    user_id: i64,
    pub(crate) title: String,
    pub(crate) location: String,
    pub(crate) starts_at: i64,
    pub(crate) ends_at: i64,
    pub(crate) all_day: bool,
    pub(crate) space_id: i64,
    partage: bool,
    pub(crate) google: bool,
    pub(crate) google_event_id: Option<String>,
    pub(crate) google_dirty: i64,
    pub(crate) google_error: Option<String>,
}

/// L'événement de l'utilisateur, ou 404.
pub(crate) async fn owned(state: &AppState, user: i64, id: i64) -> AppResult<Stored> {
    sqlx::query_as!(
        Stored,
        r#"SELECT user_id, title, location, starts_at, ends_at, all_day AS "all_day!: bool", space_id,
                  partage AS "partage!: bool", google AS "google!: bool", google_event_id, google_dirty, google_error
           FROM events WHERE id = ? AND user_id = ?"#,
        id,
        user
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or(AppError::NotFound)
}

/// `GET /calendar/events/{id}`
pub async fn edit_page(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let event = owned(&state, ctx.user.id, id).await?;
    // Événement d'un autre espace : il s'ouvre dans le sien, comme une note
    // ou un fichier. Depuis Perso, qui réunit tous les agendas, sur place.
    if event.space_id != ctx.active.id
        && !ctx.active.is_overview()
        && let Some(space) = ctx.space_by_id(event.space_id)
    {
        return Ok(web::see_other(&crate::spaces::url::prefixed(
            &space.slug,
            &format!("/calendar/events/{id}"),
        )));
    }
    let date = time::paris_date(event.starts_at);
    let linked = google::linked(&state, ctx.user.id).await?;
    let sync = match (event.google, linked.is_some()) {
        (false, _) => None,
        (true, false) => Some((
            "pending",
            "Pas dans Google Agenda : Google Agenda n'est pas connecté".to_string(),
        )),
        (true, true) => Some(
            match (
                event.google_error,
                event.google_dirty > 0,
                event.google_event_id.is_some(),
            ) {
                (Some(error), _, _) => {
                    ("error", format!("Pas encore dans Google Agenda : {error}"))
                }
                (None, true, _) | (None, false, false) => {
                    ("pending", "Envoi à Google Agenda en cours".to_string())
                }
                (None, false, true) => ("ok", "Dans Google Agenda".to_string()),
            },
        ),
    };
    let page = EventPage {
        id: Some(id),
        title: event.title,
        date: date.format("%Y-%m-%d").to_string(),
        start: time::hm(event.starts_at),
        end: time::hm(event.ends_at),
        all_day: event.all_day,
        location: event.location,
        space_id: event.space_id,
        partages: partages(&state, ctx.user.id).await?,
        partage: event.partage,
        google: event.google,
        google_email: linked.map(|l| l.email),
        google_available: state.config.google.is_some(),
        sync,
        error: None,
        champ: "",
        back: calendar_url(&ctx, event.space_id, date),
        shell: ctx.shell("calendar").await?,
    };
    Ok(web::html(page))
}

/// `POST /calendar/events/{id}`
pub async fn update(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<EventForm>,
) -> AppResult<Response> {
    let avant = owned(&state, ctx.user.id, id).await?;
    let valid = match validate(&ctx, &form) {
        Ok(valid) => valid,
        Err(refus) => return invalid(ctx, &state, Some(id), form, refus).await,
    };
    save(&state, ctx.user.id, id, &valid, Some(form.google.is_some())).await?;
    // La base l'a rendu privé (0093) : le dire.
    let redevenu_prive =
        avant.space_id != valid.space_id && (avant.partage || valid.partage == Some(true));
    ctx.flash_ok(format!(
        "Événement « {} » enregistré{}",
        valid.title,
        if redevenu_prive {
            ". Il a changé d'espace\u{a0}: il n'est plus visible que par toi"
        } else {
            ""
        }
    ))
    .await?;
    Ok(see_other(&calendar_url(&ctx, valid.space_id, valid.date)))
}

/// Enregistre les changements d'un événement du compte (404 sinon), et les
/// fait suivre chez Google. `google_wanted` : `None` garde le choix d'avant
/// (sans agenda relié, il est toujours gardé). Aussi pour l'API.
pub(crate) async fn save(
    state: &AppState,
    user: i64,
    id: i64,
    valid: &Valid,
    google_wanted: Option<bool>,
) -> AppResult<()> {
    let stored = owned(state, user, id).await?;
    let linked = google::linked(state, user).await?.is_some();
    let to_google = match google_wanted {
        Some(wanted) if linked => wanted,
        _ => stored.google,
    };
    let partage = valid.partage.unwrap_or(stored.partage);
    // Une copie à créer, à modifier ou à retirer chez Google.
    let push = to_google || stored.google_event_id.is_some();
    let now = time::now();
    sqlx::query!(
        "UPDATE events SET space_id = ?1, title = ?2, location = ?3, starts_at = ?4, ends_at = ?5,
                           all_day = ?6, google = ?7, google_dirty = google_dirty + ?8,
                           google_error = NULL, updated_at = ?9,
                           partage = ?12 AND EXISTS (SELECT 1 FROM space_members WHERE space_id = ?1)
         WHERE id = ?10 AND user_id = ?11",
        valid.space_id,
        valid.title,
        valid.location,
        valid.starts_at,
        valid.ends_at,
        valid.all_day,
        to_google,
        push,
        now,
        id,
        user,
        partage
    )
    .execute(&state.db)
    .await?;
    if push && linked {
        google::push_soon(state, user);
    }
    Ok(())
}

/// Supprime un événement du compte (404 sinon), et sa copie chez Google.
/// `groupe` : le propriétaire de l'espace supprime aussi celui qu'un membre
/// montre au groupe ; un événement privé reste introuvable pour lui.
/// Rend l'événement supprimé. Aussi pour l'API.
pub(crate) async fn remove(
    state: &AppState,
    user: i64,
    id: i64,
    groupe: bool,
) -> AppResult<Stored> {
    let mut tx = state.db.begin().await?;
    let event: Stored = sqlx::query_as(concat!(
        "DELETE FROM events WHERE id = ?2 AND (user_id = ?1 OR ?3 AND partage = 1) AND NOT ",
        a_un_autre!("events"),
        " RETURNING user_id, title, location, starts_at, ends_at, all_day, space_id, partage,
                    google, google_event_id, google_dirty, google_error"
    ))
    .bind(user)
    .bind(id)
    .bind(groupe)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(AppError::NotFound)?;
    if let Some(google_id) = &event.google_event_id {
        sqlx::query!(
            "INSERT OR IGNORE INTO google_deletions (user_id, google_event_id) VALUES (?, ?)",
            event.user_id,
            google_id
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    if event.google_event_id.is_some() {
        google::push_soon(state, event.user_id);
    }
    Ok(event)
}

/// `POST /calendar/events/{id}/prive` : ne plus le montrer au groupe. Le
/// formulaire le fait aussi, mais un compte en lecture seule ne l'enregistre pas.
pub async fn prive(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let event = owned(&state, ctx.user.id, id).await?;
    sqlx::query("UPDATE events SET partage = 0 WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(ctx.user.id)
        .execute(&state.db)
        .await?;
    ctx.flash_ok(format!(
        "Événement « {} » : il n'est plus visible que par toi",
        event.title
    ))
    .await?;
    Ok(see_other(&format!("/calendar/events/{id}")))
}

/// `POST /calendar/events/{id}/delete`
pub async fn delete(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    // En lecture seule, il ne supprime que les siens.
    let event = remove(&state, ctx.user.id, id, !ctx.lecture_seule).await?;
    ctx.flash_ok(format!("Événement « {} » supprimé", event.title))
        .await?;
    Ok(see_other(&calendar_url(
        &ctx,
        event.space_id,
        time::paris_date(event.starts_at),
    )))
}
