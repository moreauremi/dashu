//! Rappels sur l'iPhone : notifications web (SPEC, « Réglages en menus »,
//! lot 7), dans Réglages › Notifications.
//!
//! * Un appareil s'abonne depuis la page (frontend/js/app.js) : son
//!   navigateur obtient une adresse auprès du service de notification de son
//!   système (Apple, Google, Mozilla, Microsoft) et nous l'envoie avec ses
//!   clés. Sur iPhone, seulement dans l'app installée sur l'écran d'accueil
//!   (iOS 16.4 et plus).
//! * **Pas de requête vers n'importe où** : seules les adresses `https` de
//!   ces services sont acceptées, à l'abonnement et à chaque envoi
//!   ([`check_endpoint`]), et le client HTTP ne suit aucune redirection. Un
//!   abonnement truqué ne peut pas faire viser à dashu le réseau de la maison.
//! * Le message est chiffré pour l'appareil et l'envoi signé (VAPID), voir
//!   [`crypto`]. Les clés VAPID sont créées au premier besoin et rangées en
//!   base, la privée chiffrée comme le secret Google.
//! * Les rappels ([`remind`], chaque minute) : les tâches du jour à l'heure
//!   choisie, les événements de dashu et les cours des agendas iCal quelques
//!   minutes avant. Chacun ne part qu'une fois (`push_sent`).
//! * Les validations de mise à jour (`crate::validation`) passent par la même
//!   boucle : leurs notifications partent à l'administrateur, une fois.
//! * L'alerte du gardien de quota ([`quota`]) passe aussi par cette
//!   boucle, vers l'administrateur, une fois par seuil et par fenêtre.
//! * Ni l'API, ni le connecteur, ni Hermès ne déclenchent de notification.

pub mod crypto;
pub mod quota;

use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyhow::Context as _;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chrono::Timelike;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::AppState;
use crate::auth::session::Ctx;
use crate::calendar::google::{open_with, seal_with};
use crate::time;
use crate::web::{AppError, AppResult, see_other};

use self::crypto::Vapid;

/// Minutes de rappel possibles avant un événement ou un cours (0 : coupé).
pub const DELAYS: &[i64] = &[0, 5, 10, 15, 30, 60];
/// Celui que propose la page d'un agenda ajouté (`calendar/source.html`).
pub const COURS_AVANT: i64 = 10;
/// Heures possibles du rappel des tâches du jour.
pub const TASK_HOURS: std::ops::RangeInclusive<i64> = 5..=22;
/// Appareils abonnés au plus, par compte.
const MAX_PER_USER: i64 = 10;
const VAPID_PRIVATE: &str = "vapid_private";
const VAPID_PUBLIC: &str = "vapid_public";
const BACK: &str = "/settings/notifications";

/// Services de notification acceptés : l'hôte lui-même ou un sous-domaine.
const SERVICES: &[&str] = &[
    "push.apple.com",
    "fcm.googleapis.com",
    "push.services.mozilla.com",
    "notify.windows.com",
];

/// Ce que les notifications partagent dans l'application.
pub struct Push {
    vapid: tokio::sync::OnceCell<Arc<Vapid>>,
    /// Client des envois : délai court, aucune redirection suivie.
    http: reqwest::Client,
    /// Origines de plus acceptées (`http://127.0.0.1:1234`) : seulement pour
    /// le faux service des tests, aucune variable ni route ne la remplit.
    pub test_origins: RwLock<Vec<String>>,
}

impl Push {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Push {
            vapid: tokio::sync::OnceCell::new(),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .redirect(reqwest::redirect::Policy::none())
                .user_agent(concat!("dashu/", env!("CARGO_PKG_VERSION")))
                .build()?,
            test_origins: RwLock::new(Vec::new()),
        })
    }
}

/// Une adresse d'abonnement acceptable : `https`, sans identifiant ni port
/// autre que 443, chez un service connu. Sinon le motif du refus.
pub fn check_endpoint(raw: &str, test_origins: &[String]) -> Result<url::Url, &'static str> {
    if raw.len() > 2048 {
        return Err("adresse trop longue");
    }
    let url = url::Url::parse(raw).map_err(|_| "adresse illisible")?;
    if test_origins
        .iter()
        .any(|origin| *origin == url.origin().ascii_serialization())
    {
        return Ok(url);
    }
    if url.scheme() != "https" {
        return Err("adresse non https");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("adresse avec identifiant");
    }
    if url.port().is_some_and(|p| p != 443) {
        return Err("port inattendu");
    }
    let Some(url::Host::Domain(host)) = url.host() else {
        return Err("adresse IP refusée");
    };
    let host = host.to_ascii_lowercase();
    if SERVICES
        .iter()
        .any(|service| host == *service || host.ends_with(&format!(".{service}")))
    {
        Ok(url)
    } else {
        Err("service de notification inconnu")
    }
}

fn test_origins(state: &AppState) -> Vec<String> {
    state
        .push
        .test_origins
        .read()
        .map(|origins| origins.clone())
        .unwrap_or_default()
}

/// Les clés VAPID du serveur : celles de la base, ou de nouvelles. Une clé
/// illisible (secret de session changé) est remplacée, et les abonnements,
/// liés à l'ancienne, effacés : les appareils se réabonnent.
pub async fn vapid(state: &AppState) -> anyhow::Result<Arc<Vapid>> {
    state
        .push
        .vapid
        .get_or_try_init(|| async { load_or_create(state).await.map(Arc::new) })
        .await
        .cloned()
}

async fn load_or_create(state: &AppState) -> anyhow::Result<Vapid> {
    let db = &state.db;
    let secret = &state.config.session_secret;
    let sealed = sqlx::query_scalar!(
        "SELECT value FROM instance_settings WHERE key = ?",
        VAPID_PRIVATE
    )
    .fetch_optional(db)
    .await?;
    if let Some(sealed) = sealed {
        let pkcs8 = STANDARD
            .decode(sealed)
            .ok()
            .and_then(|bytes| open_with(secret, &bytes))
            .and_then(|b64| STANDARD.decode(b64).ok());
        if let Some(vapid) = pkcs8.and_then(|p| Vapid::from_pkcs8(&p).ok()) {
            return Ok(vapid);
        }
        tracing::warn!("notifications : clé VAPID illisible, une nouvelle est créée");
        sqlx::query!("DELETE FROM push_subscriptions")
            .execute(db)
            .await?;
    }
    let (vapid, pkcs8) = Vapid::generate().map_err(|e| anyhow::anyhow!(e))?;
    let sealed = STANDARD.encode(seal_with(secret, &STANDARD.encode(pkcs8)));
    crate::instance::set(db, VAPID_PRIVATE, &sealed).await?;
    crate::instance::set(db, VAPID_PUBLIC, &vapid.public).await?;
    Ok(vapid)
}

/// Le contenu d'une notification, lu par le service worker (`/sw.js`).
#[derive(Serialize)]
pub struct Payload {
    pub title: String,
    pub body: String,
    /// Page ouverte au toucher (une adresse de dashu).
    pub url: String,
    /// Une notification de même étiquette remplace la précédente.
    pub tag: String,
}

/// Une réponse d'un service de notification.
enum Sent {
    Ok,
    /// 404 ou 410 : l'appareil s'est désabonné, l'adresse ne sert plus.
    Gone,
    Failed(String),
}

/// Ce qu'un envoi à tous les appareils d'un compte a donné.
#[derive(Default, Debug)]
pub struct Report {
    pub sent: usize,
    pub gone: usize,
    pub failed: usize,
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let cut: String = text.chars().take(max - 1).collect();
        format!("{cut}…")
    }
}

/// Envoie `payload` à tous les appareils abonnés du compte.
pub async fn notify(
    state: &AppState,
    user: i64,
    payload: &Payload,
    urgent: bool,
) -> anyhow::Result<Report> {
    if crate::signalements::suspendu(&state.db, user).await? {
        return Ok(Report::default());
    }
    let subscriptions = sqlx::query!(
        r#"SELECT id AS "id!", endpoint, p256dh, auth FROM push_subscriptions WHERE user_id = ?"#,
        user
    )
    .fetch_all(&state.db)
    .await?;
    let mut report = Report::default();
    if subscriptions.is_empty() {
        return Ok(report);
    }
    let vapid = vapid(state).await?;
    let payload = Payload {
        title: truncate(&payload.title, 120),
        body: truncate(&payload.body, 400),
        url: payload.url.clone(),
        tag: payload.tag.clone(),
    };
    let plaintext = serde_json::to_vec(&payload)?;
    let now = time::now();
    for sub in subscriptions {
        match send_one(
            state,
            &vapid,
            &sub.endpoint,
            &sub.p256dh,
            &sub.auth,
            &plaintext,
            urgent,
            now,
        )
        .await
        {
            Sent::Ok => {
                report.sent += 1;
                sqlx::query!(
                    "UPDATE push_subscriptions SET last_ok_at = ?, last_error = NULL WHERE id = ?",
                    now,
                    sub.id
                )
                .execute(&state.db)
                .await?;
            }
            Sent::Gone => {
                report.gone += 1;
                sqlx::query!("DELETE FROM push_subscriptions WHERE id = ?", sub.id)
                    .execute(&state.db)
                    .await?;
            }
            Sent::Failed(error) => {
                report.failed += 1;
                tracing::warn!("notifications : envoi refusé ({error})");
                sqlx::query!(
                    "UPDATE push_subscriptions SET last_error = ? WHERE id = ?",
                    error,
                    sub.id
                )
                .execute(&state.db)
                .await?;
            }
        }
    }
    Ok(report)
}

#[allow(clippy::too_many_arguments)]
async fn send_one(
    state: &AppState,
    vapid: &Vapid,
    endpoint: &str,
    p256dh: &str,
    auth: &str,
    plaintext: &[u8],
    urgent: bool,
    now: i64,
) -> Sent {
    // Revérifiée à chaque envoi : la liste des services a pu changer.
    let url = match check_endpoint(endpoint, &test_origins(state)) {
        Ok(url) => url,
        Err(why) => return Sent::Failed(why.into()),
    };
    let (Some(p256dh), Some(auth)) = (crypto::b64url(p256dh), crypto::b64url(auth)) else {
        return Sent::Failed("clés illisibles".into());
    };
    let body = match crypto::encrypt(&p256dh, &auth, plaintext) {
        Ok(body) => body,
        Err(why) => return Sent::Failed(why.into()),
    };
    let subject = if state.config.base_url.starts_with("https://") {
        state.config.base_url.clone()
    } else {
        "mailto:dashu@localhost".into()
    };
    let authorization = match vapid.authorization(
        &url.origin().ascii_serialization(),
        &subject,
        now,
        12 * 3600,
    ) {
        Ok(value) => value,
        Err(why) => return Sent::Failed(why.into()),
    };
    let response = state
        .push
        .http
        .post(url)
        .header(header::AUTHORIZATION, authorization)
        .header(header::CONTENT_ENCODING, "aes128gcm")
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header("TTL", if urgent { "3600" } else { "43200" })
        .header("Urgency", if urgent { "high" } else { "normal" })
        .body(body)
        .send()
        .await;
    match response {
        Ok(r) if r.status().is_success() => Sent::Ok,
        Ok(r) if matches!(r.status().as_u16(), 404 | 410) => Sent::Gone,
        Ok(r) => Sent::Failed(format!("réponse {}", r.status().as_u16())),
        Err(e) => Sent::Failed(if e.is_timeout() {
            "délai dépassé".into()
        } else {
            "service injoignable".into()
        }),
    }
}

// ------------------------------------------------------------------ Rappels

/// Réserve un rappel : vrai s'il n'était pas déjà parti (et ne repartira
/// pas, même si deux passes se croisent).
async fn claim(db: &SqlitePool, user: i64, key: &str, now: i64) -> sqlx::Result<bool> {
    Ok(sqlx::query!(
        "INSERT OR IGNORE INTO push_sent (user_id, key, sent_at) VALUES (?, ?, ?)",
        user,
        key,
        now
    )
    .execute(db)
    .await?
    .rows_affected()
        == 1)
}

/// Titre du récapitulatif du matin : « 3 tâches aujourd'hui, 1 en retard ».
/// Rien (`None`) quand il n'y a ni tâche du jour ni tâche en retard.
fn tasks_title(today: usize, late: i64) -> Option<String> {
    let plural = |n: i64| if n > 1 { "tâches" } else { "tâche" };
    match (today as i64, late) {
        (0, 0) => None,
        (0, late) => Some(format!("{late} {} en retard", plural(late))),
        (today, 0) => Some(format!("{today} {} aujourd'hui", plural(today))),
        (today, late) => Some(format!(
            "{today} {} aujourd'hui, {late} en retard",
            plural(today)
        )),
    }
}

fn hhmm(ts: i64) -> String {
    time::paris(ts).format("%H:%M").to_string()
}

/// « à 14:00 · dans 15 min · Salle B »
fn when(starts_at: i64, now: i64, location: &str) -> String {
    let minutes = ((starts_at - now) + 59) / 60;
    let mut text = format!("à {} · dans {minutes} min", hhmm(starts_at));
    if !location.trim().is_empty() {
        text.push_str(" · ");
        text.push_str(location.trim());
    }
    text
}

fn day_href(ts: i64) -> String {
    format!(
        "/calendar?view=day&date={}",
        time::paris_date(ts).format("%Y-%m-%d")
    )
}

/// Une passe des rappels, à l'heure `now` : pour chaque compte qui a au
/// moins un appareil abonné, ce qui doit partir maintenant et n'est pas
/// encore parti.
pub async fn remind(state: &AppState, now: i64) -> anyhow::Result<()> {
    let db = &state.db;
    // Les validations de mise à jour (src/validation) : leur échec ne bloque
    // pas les rappels.
    if let Err(error) = crate::validation::remind(state, now).await {
        tracing::warn!("validation : notifications en échec ({error:#})");
    }
    // L'alerte du gardien de quota (quota.rs), de même.
    if let Err(error) = quota::remind(state, now).await {
        tracing::warn!("quota : alerte en échec ({error:#})");
    }
    // Les fins de séance du minuteur (src/minuteur), de même.
    if let Err(error) = crate::minuteur::remind(state, now).await {
        tracing::warn!("minuteur : notification en échec ({error:#})");
    }
    let users = sqlx::query!(
        r#"SELECT DISTINCT u.id AS "id!", u.remind_tasks_hour, u.remind_events, u.remind_courses
           FROM users u JOIN push_subscriptions p ON p.user_id = u.id"#
    )
    .fetch_all(db)
    .await?;
    let local = time::paris(now);
    let today = local.date_naive();
    let today_iso = today.format("%Y-%m-%d").to_string();
    for user in users {
        // Un module coupé (Réglages › Modules) ne rappelle plus rien.
        let cut = crate::registry::cut(db, user.id).await?;
        // Les tâches du jour, une fois, à partir de l'heure choisie.
        if let Some(hour) = user.remind_tasks_hour
            && !cut.contains(&"tasks")
            && i64::from(local.hour()) >= hour
            && claim(db, user.id, &format!("taches:{today_iso}"), now).await?
        {
            let titles = sqlx::query_scalar!(
                r#"SELECT title FROM tasks
                   WHERE space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
                     AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL)
                     AND done = 0 AND due_date = ?2
                   ORDER BY created_at"#,
                user.id,
                today_iso
            )
            .fetch_all(db)
            .await?;
            let late = sqlx::query_scalar!(
                r#"SELECT COUNT(*) AS "n!: i64" FROM tasks
                   WHERE space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
                     AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL)
                     AND done = 0 AND due_date < ?2"#,
                user.id,
                today_iso
            )
            .fetch_one(db)
            .await?;
            if let Some(title) = tasks_title(titles.len(), late) {
                let payload = Payload {
                    title,
                    body: titles.join(" · "),
                    url: "/".into(),
                    tag: format!("taches-{today_iso}"),
                };
                notify(state, user.id, &payload, false).await?;
            }
        }

        // Les événements de dashu, quelques minutes avant : les siens, et ceux
        // que les autres montrent au groupe, selon son propre réglage.
        if user.remind_events > 0 && !cut.contains(&"calendar") {
            let events = sqlx::query!(
                r#"SELECT id AS "id!: i64", title AS "title!: String", location AS "location!: String",
                          starts_at AS "starts_at!: i64", auteur AS "auteur?: String"
                   FROM evenements_vus
                   WHERE user_id = ?1
                     AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL)
                     AND all_day = 0 AND starts_at > ?2 AND starts_at <= ?2 + ?3 * 60
                   ORDER BY starts_at"#,
                user.id,
                now,
                user.remind_events
            )
            .fetch_all(db)
            .await?;
            for event in events {
                let key = format!("evenement:{}:{}", event.id, event.starts_at);
                if claim(db, user.id, &key, now).await? {
                    let lieu = crate::calendar::events::lieu_et_auteur(
                        event.location,
                        event.auteur.as_deref(),
                    );
                    let payload = Payload {
                        title: event.title,
                        body: when(event.starts_at, now, &lieu),
                        url: day_href(event.starts_at),
                        tag: format!("evenement-{}", event.id),
                    };
                    notify(state, user.id, &payload, true).await?;
                }
            }
        }

        // Les cours des agendas iCal du compte et de ses groupes, de même : une
        // date qui est dans les deux n'est rappelée qu'une fois.
        if user.remind_courses > 0 && !cut.contains(&"calendar") {
            let courses: Vec<(i64, String, String, String, i64)> = sqlx::query_as(
                "SELECT source_id, uid, title, location, starts_at FROM agenda_items
                  WHERE user_id = ?1 AND event_id IS NULL AND NOT doublon AND all_day = 0
                    AND space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL)
                    AND starts_at > ?2 AND starts_at <= ?2 + ?3 * 60
                  ORDER BY starts_at",
            )
            .bind(user.id)
            .bind(now)
            .bind(user.remind_courses)
            .fetch_all(db)
            .await?;
            for (source, uid, title, location, starts_at) in courses {
                let key = format!("cours:{source}:{uid}:{starts_at}");
                if claim(db, user.id, &key, now).await? {
                    let payload = Payload {
                        title,
                        body: when(starts_at, now, &location),
                        url: day_href(starts_at),
                        tag: format!("cours-{source}-{starts_at}"),
                    };
                    notify(state, user.id, &payload, true).await?;
                }
            }
        }
    }
    let old = now - 3 * 24 * 3600;
    sqlx::query!("DELETE FROM push_sent WHERE sent_at < ?", old)
        .execute(db)
        .await?;
    Ok(())
}

/// Les rappels, chaque minute.
pub fn spawn_reminders(state: AppState) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        loop {
            tick.tick().await;
            if let Err(error) = remind(&state, time::now()).await {
                tracing::warn!("notifications : rappels en échec ({error:#})");
            }
        }
    });
}

// ------------------------------------------------- Invitations et outils

/// Un type de notification qu'on coupe à part (Réglages › Notifications).
#[derive(Clone, Copy)]
pub enum Kind {
    /// Invitation reçue, invitation acceptée.
    Invitations,
    /// Compression, conversion, téléchargement terminé ou en échec.
    Jobs,
    /// Message reçu, invitation à un groupe (`messagerie`).
    Messages,
}

/// Le compte veut-il ce type de notification ?
async fn wants(db: &SqlitePool, user: i64, kind: Kind) -> sqlx::Result<bool> {
    if matches!(kind, Kind::Messages) {
        return messages_voulus(db, user).await;
    }
    let row = sqlx::query!(
        r#"SELECT notify_invitations AS "invitations!: bool", notify_jobs AS "jobs!: bool"
           FROM users WHERE id = ?"#,
        user
    )
    .fetch_optional(db)
    .await?;
    Ok(row.is_some_and(|r| match kind {
        Kind::Invitations => r.invitations,
        Kind::Jobs => r.jobs,
        Kind::Messages => false,
    }))
}

async fn messages_voulus(db: &SqlitePool, user: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id = ? AND notify_messages = 1)")
        .bind(user)
        .fetch_one(db)
        .await
}

/// Envoie en tâche de fond, si le compte veut ce type : la page qui l'a
/// déclenché n'attend pas les services de notification.
pub fn send_later(state: &AppState, user: i64, kind: Kind, payload: Payload) {
    let state = state.clone();
    tokio::spawn(async move {
        let result = async {
            if wants(&state.db, user, kind).await? {
                notify(&state, user, &payload, false).await?;
            }
            anyhow::Ok(())
        }
        .await;
        if let Err(error) = result {
            tracing::warn!("notifications : envoi impossible ({error:#})");
        }
    });
}

/// Durée en dessous de laquelle un outil n'est pas notifié : une photo
/// convertie en 7 s n'en mérite pas.
pub const JOB_MIN_SECONDS: i64 = 20;

/// Un outil vient de finir (`tools::collect`) : la notification de son
/// compte, s'il a duré assez longtemps et si le compte la veut. Les vignettes
/// (travail interne) ne sont jamais notifiées.
pub async fn job_finished(state: &AppState, id: i64, now: i64) -> anyhow::Result<()> {
    let db = &state.db;
    let Some(job) = sqlx::query!(
        r#"SELECT user_id, kind, source_name, status, error, result_file_id, created_at
           FROM jobs WHERE id = ?"#,
        id
    )
    .fetch_optional(db)
    .await?
    else {
        return Ok(());
    };
    if job.kind == "thumbnail"
        || !matches!(job.status.as_str(), "done" | "failed")
        || now - job.created_at < JOB_MIN_SECONDS
        || !wants(db, job.user_id, Kind::Jobs).await?
    {
        return Ok(());
    }
    let (what, done) = match job.kind.as_str() {
        "compress" => ("Compression", "terminée"),
        "download" => ("Téléchargement", "terminé"),
        _ => ("Conversion", "terminée"),
    };
    let payload = if job.status == "done" {
        let result = match job.result_file_id {
            Some(file) => {
                sqlx::query_scalar!("SELECT name FROM files WHERE id = ?", file)
                    .fetch_optional(db)
                    .await?
            }
            None => None,
        };
        Payload {
            title: format!("{what} {done}"),
            body: result.unwrap_or_else(|| job.source_name.clone()),
            url: job
                .result_file_id
                .map_or_else(|| "/tools".to_string(), |file| format!("/files/{file}")),
            tag: format!("outil-{id}"),
        }
    } else {
        Payload {
            title: format!("{what} en échec"),
            body: format!(
                "{} : {}",
                job.source_name,
                job.error.as_deref().unwrap_or("erreur inconnue")
            ),
            url: "/tools".into(),
            tag: format!("outil-{id}"),
        }
    };
    notify(state, job.user_id, &payload, false).await?;
    Ok(())
}

/// Comme [`job_finished`], en tâche de fond : le relevé des outils ne
/// l'attend pas.
pub fn job_finished_later(state: &AppState, id: i64) {
    let state = state.clone();
    tokio::spawn(async move {
        if let Err(error) = job_finished(&state, id, time::now()).await {
            tracing::warn!("notifications : outil non notifié ({error:#})");
        }
    });
}

// ------------------------------------------------------------------ Réglages

/// Ce qui est rappelé, pour la page.
pub struct Prefs {
    pub tasks_hour: Option<i64>,
    pub events: i64,
    pub courses: i64,
    pub invitations: bool,
    pub jobs: bool,
    pub messages: bool,
}

pub async fn prefs(db: &SqlitePool, user: i64) -> AppResult<Prefs> {
    let row = sqlx::query!(
        r#"SELECT remind_tasks_hour, remind_events, remind_courses,
                  notify_invitations AS "invitations!: bool", notify_jobs AS "jobs!: bool"
           FROM users WHERE id = ?"#,
        user
    )
    .fetch_one(db)
    .await?;
    Ok(Prefs {
        tasks_hour: row.remind_tasks_hour,
        events: row.remind_events,
        courses: row.remind_courses,
        invitations: row.invitations,
        jobs: row.jobs,
        messages: messages_voulus(db, user).await?,
    })
}

/// Un appareil abonné, pour la page.
pub struct SubscriptionRow {
    pub id: i64,
    pub label: String,
    pub since: String,
    /// « dernier envoi il y a 2 h », ou l'erreur du dernier envoi.
    pub status: String,
    pub failing: bool,
}

pub async fn subscriptions(db: &SqlitePool, user: i64) -> AppResult<Vec<SubscriptionRow>> {
    let now = time::now();
    let rows = sqlx::query!(
        r#"SELECT id AS "id!", user_agent, created_at, last_ok_at, last_error
           FROM push_subscriptions WHERE user_id = ? ORDER BY created_at"#,
        user
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| SubscriptionRow {
            id: row.id,
            label: crate::settings::appareils::device_label(&row.user_agent),
            since: time::ago(row.created_at, now),
            status: match (&row.last_error, row.last_ok_at) {
                (Some(error), _) => format!("dernier envoi en échec : {error}"),
                (None, Some(ok)) => format!("dernier envoi {}", time::ago(ok, now)),
                (None, None) => "aucun envoi pour l'instant".into(),
            },
            failing: row.last_error.is_some(),
        })
        .collect())
}

#[derive(Deserialize)]
pub struct Keys {
    p256dh: String,
    auth: String,
}

/// Ce que `PushSubscription.toJSON()` donne.
#[derive(Deserialize)]
pub struct SubscriptionIn {
    endpoint: String,
    keys: Keys,
}

fn refused(message: &str) -> Response {
    (StatusCode::BAD_REQUEST, message.to_string()).into_response()
}

/// `POST /settings/notifications/abonnement` (JSON, depuis app.js) : abonne
/// cet appareil. Une adresse déjà connue (le même navigateur, un autre
/// compte) passe à ce compte.
pub async fn subscribe(
    ctx: Ctx,
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(body): Json<SubscriptionIn>,
) -> AppResult<Response> {
    if crate::auth::partage::est_partagee(&ctx.session).await? {
        return Ok(refused(
            "Pas de notifications sur un ordinateur partagé : les suivants les verraient.",
        ));
    }
    if let Err(why) = check_endpoint(&body.endpoint, &test_origins(&state)) {
        tracing::warn!("notifications : abonnement refusé ({why})");
        return Ok(refused("Ce service de notification n'est pas accepté."));
    }
    let keys_ok = crypto::b64url(&body.keys.p256dh).is_some_and(|k| k.len() == 65 && k[0] == 4)
        && crypto::b64url(&body.keys.auth).is_some_and(|a| a.len() == 16);
    if !keys_ok {
        return Ok(refused("Clés de l'appareil invalides."));
    }
    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!: i64" FROM push_subscriptions WHERE user_id = ? AND endpoint <> ?"#,
        ctx.user.id,
        body.endpoint
    )
    .fetch_one(&state.db)
    .await?;
    if count >= MAX_PER_USER {
        return Ok(refused("Dix appareils au plus : retires-en un d'abord."));
    }
    let user_agent: String = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .chars()
        .take(300)
        .collect();
    let now = time::now();
    // L'abonnement s'effacera avec cette session (clé étrangère, 0080).
    let session_id = crate::settings::appareils::current_id(&ctx.session);
    sqlx::query!(
        "INSERT INTO push_subscriptions
             (user_id, endpoint, p256dh, auth, user_agent, created_at, session_id)
         VALUES (?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (endpoint) DO UPDATE SET
             user_id = excluded.user_id, p256dh = excluded.p256dh, auth = excluded.auth,
             user_agent = excluded.user_agent, last_error = NULL,
             session_id = excluded.session_id",
        ctx.user.id,
        body.endpoint,
        body.keys.p256dh,
        body.keys.auth,
        user_agent,
        now,
        session_id
    )
    .execute(&state.db)
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// Le même compte se reconnecte sans s'être déconnecté : sa session change
/// d'identifiant. Son abonnement s'en détache, sinon il partirait avec
/// l'ancienne ; la page suivante le relie (`pushRelier`, app.js).
pub(crate) async fn detacher(db: &SqlitePool, session: &str, user: i64) -> AppResult<()> {
    sqlx::query!(
        "UPDATE push_subscriptions SET session_id = NULL WHERE session_id = ? AND user_id = ?",
        session,
        user
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Toutes les sessions du compte sont coupées d'un coup : plus aucun navigateur
/// ne reçoit ses notifications, même abonné avant la migration 0080.
pub(crate) async fn oublier(db: impl sqlx::SqliteExecutor<'_>, user: i64) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM push_subscriptions WHERE user_id = ?", user)
        .execute(db)
        .await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct EndpointIn {
    endpoint: String,
}

/// `POST /settings/notifications/desabonnement` (JSON) : cet appareil ne
/// reçoit plus rien.
pub async fn unsubscribe(
    ctx: Ctx,
    State(state): State<AppState>,
    Json(body): Json<EndpointIn>,
) -> AppResult<Response> {
    sqlx::query!(
        "DELETE FROM push_subscriptions WHERE user_id = ? AND endpoint = ?",
        ctx.user.id,
        body.endpoint
    )
    .execute(&state.db)
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST /settings/notifications/{id}/delete` : retire un appareil de la
/// liste. Celui d'un autre compte : 404.
pub async fn remove(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let done = sqlx::query!(
        "DELETE FROM push_subscriptions WHERE id = ? AND user_id = ?",
        id,
        ctx.user.id
    )
    .execute(&state.db)
    .await?
    .rows_affected();
    if done == 0 {
        return Err(AppError::NotFound);
    }
    ctx.flash_ok("Appareil retiré : il ne reçoit plus de notification")
        .await?;
    Ok(see_other(BACK))
}

/// `POST /settings/notifications/essai` : une notification à tous les
/// appareils du compte.
pub async fn test(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    let payload = Payload {
        title: "Notification d'essai".into(),
        body: format!("{} t'enverra tes rappels ici.", crate::assets::APP_NAME),
        url: BACK.into(),
        tag: "essai".into(),
    };
    let report = notify(&state, ctx.user.id, &payload, true)
        .await
        .context("notification d'essai")?;
    if report.sent + report.gone + report.failed == 0 {
        ctx.flash_error("Aucun appareil n'est activé : active d'abord celui-ci.")
            .await?;
    } else if report.failed > 0 || report.gone > 0 {
        ctx.flash_error(format!(
            "Appareils notifiés : {} ; en échec : {} ; retirés de la liste : {}.",
            report.sent, report.failed, report.gone
        ))
        .await?;
    } else {
        ctx.flash_ok(match report.sent {
            1 => "Notification envoyée à 1 appareil".to_string(),
            n => format!("Notification envoyée à {n} appareils"),
        })
        .await?;
    }
    Ok(see_other(BACK))
}

#[derive(Deserialize)]
pub struct RemindersForm {
    #[serde(default)]
    tasks_hour: String,
    events: String,
    courses: String,
    /// Cases : absentes, elles valent « non ».
    invitations: Option<String>,
    jobs: Option<String>,
    messages: Option<String>,
}

/// `POST /settings/notifications/rappels`. Une valeur inconnue : 400.
pub async fn save_reminders(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<RemindersForm>,
) -> AppResult<Response> {
    let bad = || AppError::BadRequest("Réglage de rappel inconnu.".into());
    let tasks_hour = match form.tasks_hour.trim() {
        "" => None,
        raw => Some(
            raw.parse::<i64>()
                .ok()
                .filter(|h| TASK_HOURS.contains(h))
                .ok_or_else(bad)?,
        ),
    };
    let delay = |raw: &str| {
        raw.trim()
            .parse::<i64>()
            .ok()
            .filter(|m| DELAYS.contains(m))
            .ok_or_else(bad)
    };
    let events = delay(&form.events)?;
    let courses = delay(&form.courses)?;
    let invitations = form.invitations.is_some();
    let jobs = form.jobs.is_some();
    sqlx::query!(
        "UPDATE users SET remind_tasks_hour = ?, remind_events = ?, remind_courses = ?,
             notify_invitations = ?, notify_jobs = ?
         WHERE id = ?",
        tasks_hour,
        events,
        courses,
        invitations,
        jobs,
        ctx.user.id
    )
    .execute(&state.db)
    .await?;
    // La case n'est affichée que si la messagerie est ouverte à ce compte.
    if ctx.messages.is_some() {
        sqlx::query("UPDATE users SET notify_messages = ? WHERE id = ?")
            .bind(form.messages.is_some())
            .bind(ctx.user.id)
            .execute(&state.db)
            .await?;
    }
    ctx.flash_ok("Rappels enregistrés").await?;
    Ok(see_other(BACK))
}

#[derive(Deserialize)]
pub struct CoursIn {
    actif: bool,
}

/// `POST /settings/notifications/cours` (JSON, depuis app.js) : l'interrupteur
/// « Me prévenir 10 min avant chaque cours ». Les autres rappels ne changent pas.
pub async fn save_courses(
    ctx: Ctx,
    State(state): State<AppState>,
    Json(body): Json<CoursIn>,
) -> AppResult<Response> {
    sqlx::query("UPDATE users SET remind_courses = ? WHERE id = ?")
        .bind(if body.actif { COURS_AVANT } else { 0 })
        .bind(ctx.user.id)
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `GET /sw.js` : le service worker, à la racine pour couvrir tout le site.
/// Il ne fait que recevoir les notifications et ouvrir la bonne page.
pub async fn service_worker() -> Response {
    let mut response = include_str!("sw.js").into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/javascript; charset=utf-8"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seuls_les_services_connus() {
        let ok = |u: &str| check_endpoint(u, &[]).is_ok();
        assert!(ok("https://web.push.apple.com/QGq7x"));
        assert!(ok("https://fcm.googleapis.com/fcm/send/abc:xyz"));
        assert!(ok(
            "https://updates.push.services.mozilla.com/wpush/v2/gAAA"
        ));
        assert!(ok("https://wns2-par02p.notify.windows.com/w/?token=abc"));
        assert!(ok("https://web.push.apple.com:443/x"));
        for bad in [
            "http://web.push.apple.com/x",
            "https://web.push.apple.com.evil.example/x",
            "https://evilpush.apple.com/x",
            "https://push.apple.com.example/x",
            "https://127.0.0.1/x",
            "https://[::1]/x",
            "https://192.168.1.10/x",
            "https://web.push.apple.com:8443/x",
            "https://user:pass@web.push.apple.com/x",
            "https://dashu.local/x",
            "file:///etc/passwd",
            "pas une adresse",
        ] {
            assert!(!ok(bad), "{bad}");
        }
        // L'origine d'un faux service, seulement si on la donne.
        assert!(
            check_endpoint("http://127.0.0.1:4000/p", &["http://127.0.0.1:4000".into()]).is_ok()
        );
        assert!(
            check_endpoint("http://127.0.0.1:4001/p", &["http://127.0.0.1:4000".into()]).is_err()
        );
    }

    #[test]
    fn titre_du_recapitulatif_des_taches() {
        assert_eq!(tasks_title(0, 0), None);
        assert_eq!(tasks_title(1, 0).unwrap(), "1 tâche aujourd'hui");
        assert_eq!(tasks_title(3, 0).unwrap(), "3 tâches aujourd'hui");
        assert_eq!(tasks_title(0, 2).unwrap(), "2 tâches en retard");
        assert_eq!(tasks_title(0, 1).unwrap(), "1 tâche en retard");
        assert_eq!(
            tasks_title(3, 1).unwrap(),
            "3 tâches aujourd'hui, 1 en retard"
        );
    }

    #[test]
    fn textes_des_rappels() {
        assert_eq!(truncate("abc", 5), "abc");
        assert_eq!(truncate("abcdef", 4), "abc…");
        // 14:00 à Paris le 8 décembre 2025 = 13:00 UTC.
        let start = 1_765_198_800;
        assert_eq!(
            when(start, start - 15 * 60, " Salle B "),
            "à 14:00 · dans 15 min · Salle B"
        );
        assert_eq!(when(start, start - 30, ""), "à 14:00 · dans 1 min");
        assert_eq!(day_href(start), "/calendar?view=day&date=2025-12-08");
    }
}
