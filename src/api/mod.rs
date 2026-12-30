//! API JSON pour un programme (par exemple un assistant personnel).
//!
//! Toutes les routes sont sous `/api/v1` et exigent l'en-tête
//! `Authorization: Bearer <jeton>`. Deux sortes de jetons :
//!
//! * un jeton personnel (`dashu_…`, Réglages › Connexions, voir
//!   `crate::auth::tokens`), qui agit au nom de son compte ;
//! * `API_TOKEN`, s'il est renseigné, qui agit au nom de `API_USER_EMAIL`
//!   (l'accès d'Hermès, inchangé).
//!
//! Pas de session ni de cookie ici, donc pas de protection CSRF à prévoir : un
//! site tiers peut faire envoyer un cookie par le navigateur, pas un en-tête
//! `Authorization`. À l'inverse, un cookie de session valide n'ouvre pas l'API.
//!
//! Ce que l'API permet (SPEC, « API complète et corbeille ») : les tâches,
//! les notes, les fichiers et leurs liens de partage, les dossiers, la
//! corbeille (lister, restaurer), l'agenda, les conversions, les espaces et
//! leurs membres, les réglages. Une suppression part dans la corbeille. Hors
//! de l'API : ce qui protège le compte (mot de passe, connexions, jetons),
//! l'effacement définitif, l'administration.
//!
//! Les erreurs sont toujours du JSON : `{"error": "message en français"}`.

use std::collections::HashMap;

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{FromRequestParts, Path, Query, Request, State};
use axum::http::request::Parts;
use axum::http::{Method, StatusCode, header};
use axum::middleware::{Next, from_fn};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{Duration, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::SqlitePool;

use crate::AppState;
use crate::appli::Identite;
use crate::auth::{ratelimit, tokens};
use crate::calendar::{ical, sync};
use crate::notes::cle::cle;
use crate::notes::live::Suivi;
use crate::notes::{self, markdown};
use crate::registry;
use crate::spaces::{self, Space};
use crate::time;
use crate::verrou::{self, Element, Sorte};
use crate::web::AppError;

pub(crate) mod agenda;
pub(crate) mod candidatures;
pub(crate) mod contenu;
pub(crate) mod espaces;
pub(crate) mod messagerie;
pub(crate) mod minuteur;
mod outils;
pub(crate) mod revisions;
pub(crate) mod signalements;

pub(crate) use agenda::{
    EventBody, NewSource, event_create, event_delete, event_update, source_add, source_remove,
    sources,
};
pub(crate) use contenu::{
    FileChanges, FolderChanges, NewUpload, fetch_file, file_delete, file_update, files_list,
    folder_create, folder_delete, folder_update, folders_list, link_create, links_list, stored,
    trash_list, trash_restore, upload_place,
};
pub(crate) use espaces::{
    DashboardBody, NewInvitation, NewSpace, SpaceChanges, SpaceRemoval, ToolsBody, dashboard_read,
    dashboard_write, invitation_accept, invitation_cancel, invitations_list, member_invite,
    member_remove, members_list, settings_read, settings_update, space_archive, space_create,
    space_delete, space_leave, space_unarchive, space_update, spaces_out, tools_read, tools_write,
};
pub(crate) use outils::{fetch_job, formats, jobs, replace_original, start};

const TASK_MAX_CHARS: usize = 200;
/// Une note de plus de 200 000 caractères n'a rien à faire dans dashu.
pub(crate) const BODY_MAX_CHARS: usize = 200_000;
const MAX_TAGS_PER_REQUEST: usize = 20;
/// Plus longue période d'agenda renvoyée en une fois.
const CALENDAR_MAX_DAYS: i64 = 62;

/// 600 appels d'un coup par compte, puis 10 par seconde : une limite contre
/// une boucle folle, qu'Hermès et les scripts n'atteignent pas.
pub fn debit() -> governor::DefaultKeyedRateLimiter<i64> {
    governor::DefaultKeyedRateLimiter::keyed(ratelimit::quota(
        600,
        std::time::Duration::from_millis(100),
    ))
}

/// `signalement` : `/reports` et `/blocks` existent (`SIGNALEMENT_ACTIF`).
pub fn router(signalement: bool) -> Router<AppState> {
    let v1 = Router::new()
        .route("/tasks", get(list_tasks).post(create_task))
        .route(
            "/tasks/{id}",
            get(get_task).patch(update_task).delete(delete_task),
        )
        .route("/tasks/{id}/items", post(create_item))
        .route(
            "/tasks/{id}/items/{item}",
            axum::routing::patch(update_item).delete(delete_item),
        )
        .route("/moi", get(moi))
        .route("/notes", get(list_notes).post(create_note))
        .route(
            "/notes/{id}",
            get(get_note).patch(update_note).delete(delete_note),
        )
        .route("/calendar", get(calendar))
        .route("/calendar/refresh", post(refresh_calendar))
        .merge(contenu::routes())
        .merge(outils::routes())
        .merge(revisions::routes())
        .merge(agenda::routes())
        .merge(candidatures::routes())
        .merge(espaces::routes())
        .merge(minuteur::routes())
        .merge(if signalement {
            signalements::routes()
        } else {
            Router::new()
        })
        .fallback(unknown_route)
        .layer(from_fn(json_errors));
    Router::new().nest("/api/v1", v1)
}

// ---------------------------------------------------------------------
// Erreurs
// ---------------------------------------------------------------------

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    message: String,
    /// Secondes à attendre (429), rendues dans `Retry-After`.
    attente: Option<u64>,
    /// Signalement sans accord : ce que l'app montre avant de redemander, rendu
    /// dans `school_reads`.
    accord: Option<crate::signalements::Avertissement>,
}

impl ApiError {
    pub(crate) fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            attente: None,
            accord: None,
        }
    }

    /// 429, avec les secondes à attendre.
    pub(crate) fn trop_d_appels(attente: u64) -> Self {
        Self {
            attente: Some(attente),
            ..Self::new(
                StatusCode::TOO_MANY_REQUESTS,
                format!("trop d'appels : réessaie dans {attente} s"),
            )
        }
    }

    pub(crate) fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }

    pub(crate) fn not_found(what: &str) -> Self {
        Self::new(StatusCode::NOT_FOUND, format!("{what} introuvable"))
    }

    pub(crate) fn internal(error: anyhow::Error) -> Self {
        // Le détail part dans les logs, jamais dans la réponse.
        tracing::error!(error = format!("{error:#}"), "erreur interne (API)");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "erreur interne, réessaie dans un instant",
        )
    }
}

impl ApiError {
    /// Message en français, tel qu'il part dans la réponse.
    pub(crate) fn message(&self) -> &str {
        &self.message
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut corps = json!({ "error": self.message });
        if let Some(accord) = self.accord {
            corps["school_reads"] = json!(accord);
        }
        let mut response = (self.status, Json(corps)).into_response();
        if let Some(attente) = self.attente {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, attente.into());
        }
        if self.status == StatusCode::UNAUTHORIZED {
            response.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                header::HeaderValue::from_static("Bearer"),
            );
        }
        response
    }
}

impl From<crate::signalements::Refus> for ApiError {
    fn from(refus: crate::signalements::Refus) -> Self {
        Self {
            accord: refus.accord,
            ..Self::bad_request(refus.message)
        }
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        Self::internal(error.into())
    }
}

/// Une note illisible (clé des notes) : erreur 500, sans détail pour le client.
impl From<anyhow::Error> for ApiError {
    fn from(error: anyhow::Error) -> Self {
        Self::internal(error)
    }
}

impl From<AppError> for ApiError {
    fn from(error: AppError) -> Self {
        match error {
            AppError::NotFound => Self::new(StatusCode::NOT_FOUND, "introuvable"),
            AppError::Forbidden => Self::new(StatusCode::FORBIDDEN, "action refusée"),
            AppError::LectureSeule => Self::new(StatusCode::FORBIDDEN, crate::essai::MESSAGE),
            AppError::Protege(message) => Self::new(StatusCode::FORBIDDEN, message),
            AppError::BadRequest(message) => Self::bad_request(message),
            AppError::TooLarge(message) => Self::new(StatusCode::PAYLOAD_TOO_LARGE, message),
            AppError::Unavailable(message) => Self::new(StatusCode::SERVICE_UNAVAILABLE, message),
            AppError::Internal(error) => Self::internal(error),
        }
    }
}

impl From<JsonRejection> for ApiError {
    fn from(rejection: JsonRejection) -> Self {
        Self::bad_request(format!(
            "corps JSON invalide (en-tête Content-Type: application/json attendu) : {}",
            rejection.body_text()
        ))
    }
}

impl From<QueryRejection> for ApiError {
    fn from(rejection: QueryRejection) -> Self {
        Self::bad_request(format!("paramètres invalides : {}", rejection.body_text()))
    }
}

pub(crate) type ApiResult<T> = Result<T, ApiError>;

pub(crate) async fn unknown_route() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "route d'API inconnue")
}

/// Middleware : les refus produits par axum lui-même (identifiant non
/// numérique dans l'URL…) sont en texte brut ; on les remet en JSON.
pub(crate) async fn json_errors(request: Request, next: Next) -> Response {
    let response = next.run(request).await;
    let is_text = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/plain"));
    if !(response.status().is_client_error() && is_text) {
        return response;
    }
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap_or_default();
    ApiError::new(status, String::from_utf8_lossy(&bytes).into_owned()).into_response()
}

// ---------------------------------------------------------------------
// Authentification
// ---------------------------------------------------------------------

/// Compte au nom duquel agit la requête, et ses espaces.
pub struct ApiUser {
    pub id: i64,
    pub spaces: Vec<Space>,
    /// Par où passe la requête : le nom du jeton (« Claude Code du Mac »),
    /// de l'application autorisée (« Claude »), ou « Hermès » pour
    /// `API_TOKEN`. C'est la trace qu'affiche la corbeille.
    pub via: String,
    /// Modules que le compte a coupés (Réglages › Modules, `registry::cut`).
    cut: Vec<&'static str>,
    /// Essai fini (`essai`) : aucune écriture, par l'API comme par le connecteur.
    pub(crate) lecture_seule: bool,
    /// La demande vient de l'app iPhone (`appli::garde`).
    pub(crate) app: bool,
}

impl ApiUser {
    /// Refuse (404) un module que le compte a coupé : ses données restent,
    /// mais l'API et le connecteur ne les ouvrent plus.
    pub(crate) fn open(&self, module: &str) -> ApiResult<()> {
        if self.cut.contains(&module) {
            return Err(ApiError::new(
                StatusCode::NOT_FOUND,
                "module coupé pour ce compte (Réglages › Modules)",
            ));
        }
        Ok(())
    }

    /// Refuse (403) une écriture d'un compte dont l'essai est fini (`essai`).
    pub(crate) fn ecriture(&self) -> ApiResult<()> {
        if self.lecture_seule {
            return Err(ApiError::new(StatusCode::FORBIDDEN, crate::essai::MESSAGE));
        }
        Ok(())
    }

    /// Espace désigné par son identifiant court : `perso`, `ecole` ou `entreprise`.
    /// « École » (avec accent ou majuscule) est accepté aussi.
    pub(crate) fn space(&self, slug: &str) -> ApiResult<&Space> {
        let wanted = slug.trim().to_lowercase().replace('é', "e");
        self.spaces
            .iter()
            .find(|s| s.slug == wanted)
            .ok_or_else(|| {
                let known: Vec<&str> = self.spaces.iter().map(|s| s.slug.as_str()).collect();
                ApiError::bad_request(format!(
                    "espace inconnu « {slug} » : valeurs possibles {}",
                    known.join(", ")
                ))
            })
    }

    /// Filtre optionnel par espace.
    pub(crate) fn space_filter(&self, slug: Option<&str>) -> ApiResult<Option<i64>> {
        match slug.map(str::trim).filter(|s| !s.is_empty()) {
            Some(slug) => Ok(Some(self.space(slug)?.id)),
            None => Ok(None),
        }
    }

    pub(crate) fn slug_of(&self, space_id: i64) -> String {
        self.spaces
            .iter()
            .find(|s| s.id == space_id)
            .map(|s| s.slug.clone())
            .unwrap_or_default()
    }
}

impl FromRequestParts<AppState> for ApiUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        // Sous `/api/app/v1`, `appli::garde` a déjà lu le jeton de l'app ;
        // ailleurs, personne ne dépose d'identité.
        let app = parts.extensions.get::<Identite>().cloned();
        let par_l_app = app.is_some();

        let (id, via) = if let Some(app) = app {
            (app.compte, app.nom)
        } else {
            Self::du_jeton(parts, state).await?
        };

        ratelimit::passer(&state.debit_api, &id).map_err(ApiError::trop_d_appels)?;

        // La trace : la méthode et la route (en modèle) viennent de la couche
        // HTTP ; ni numéro de compte, ni chemin réel, ni nom du jeton, ni contenu.
        tracing::info!("appel d'API");
        let user = if par_l_app {
            Self {
                app: true,
                ..Self::charger(state, id, via).await?
            }
        } else {
            Self::load(state, id, via).await?
        };
        // En lecture seule, l'app garde ce que garde le site
        // (`essai::ecriture_permise`) : acquitter une annonce, signaler, bloquer,
        // accepter ou refuser Messages ; et le billet d'un tableau, qui ne
        // s'ouvre alors qu'en lecture.
        let chemin = parts.uri.path();
        let chemin = chemin.strip_prefix("/api/app/v1").unwrap_or(chemin);
        let permise = par_l_app
            && (chemin == "/reports"
                || chemin == "/messaging/agreement"
                || chemin.starts_with("/annonces/")
                || chemin.starts_with("/blocks/")
                || (chemin.starts_with("/tableaux/") && chemin.ends_with("/editeur")));
        if !matches!(parts.method, Method::GET | Method::HEAD) && !permise {
            user.ecriture()?;
        }
        // Les routes d'un module coupé n'existent pas (même règle que les pages).
        if let Some(module) = registry::module_of_path(parts.uri.path()) {
            user.open(module)?;
        }
        Ok(user)
    }
}

impl ApiUser {
    /// Le compte d'un jeton personnel, ou de `API_TOKEN`, et son nom.
    async fn du_jeton(parts: &Parts, state: &AppState) -> ApiResult<(i64, String)> {
        let refused = || {
            ApiError::new(
                StatusCode::UNAUTHORIZED,
                "jeton absent ou invalide (en-tête Authorization: Bearer …)",
            )
        };
        let presented = bearer(parts).ok_or_else(refused)?;

        if presented.starts_with(tokens::PREFIX) {
            // Jeton personnel. Ceux d'une autorisation OAuth ne valent que
            // pour /mcp (SPEC, « Connecteur Claude », « Chaque jeton à sa place »).
            match tokens::authenticate(state, presented).await? {
                Some(owner) if owner.grant_id.is_none() => Ok((owner.user_id, owner.name)),
                _ => Err(refused()),
            }
        } else {
            let api = state.config.api.as_ref().ok_or_else(refused)?;
            if !same_secret(presented.as_bytes(), api.token.as_bytes()) {
                return Err(refused());
            }
            sqlx::query_scalar!(
                r#"SELECT id AS "id!" FROM users WHERE email = ?"#,
                api.user_email
            )
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| {
                ApiError::new(
                    StatusCode::CONFLICT,
                    "le compte de API_USER_EMAIL n'existe pas encore : crée-le avec `dashu set-password` ou connecte-toi une fois",
                )
            })
            .map(|id| (id, "Hermès".to_string()))
        }
    }

    /// Le compte et ses espaces, relus à chaque requête.
    pub(crate) async fn load(state: &AppState, id: i64, via: String) -> ApiResult<Self> {
        // Ni API ni connecteur pour un compte d'organisation ou Basic : c'est
        // déjà le refus de `tokens::authenticate`, mais le jeton
        // d'environnement (`API_USER_EMAIL`) passe ailleurs.
        if !crate::abonnement::api_permise(state, id).await?
            || crate::signalements::suspendu(&state.db, id).await?
        {
            return Err(ApiError::new(
                StatusCode::UNAUTHORIZED,
                "jeton absent ou invalide (en-tête Authorization: Bearer …)",
            ));
        }
        Self::charger(state, id, via).await
    }

    /// Sans le refus des écoles et des comptes Basic : seulement pour un compte
    /// que `appli::garde` ou une session du site a vérifié.
    pub(crate) async fn charger(state: &AppState, id: i64, via: String) -> ApiResult<Self> {
        let mut spaces = spaces::list(&state.db, id).await?;
        if spaces.is_empty() {
            // Compte créé en ligne de commande et jamais ouvert dans le navigateur.
            spaces::ensure_defaults(&state.db, id).await?;
            spaces = spaces::list(&state.db, id).await?;
        }
        let cut = registry::cut(&state.db, id).await?;
        let lecture_seule = crate::essai::termine(
            state.config.stripe.is_some(),
            crate::essai::fin(&state.db, id).await?,
            crate::time::now(),
        );
        Ok(Self {
            id,
            spaces,
            via,
            cut,
            lecture_seule,
            app: false,
        })
    }

    /// Qui agit, et par où : pour la corbeille.
    pub(crate) fn who(&self) -> crate::trash::Who<'_> {
        crate::trash::Who {
            user: self.id,
            via: &self.via,
        }
    }
}

/// Jeton de l'en-tête `Authorization: Bearer …`, s'il y en a un.
pub(crate) fn bearer(parts: &Parts) -> Option<&str> {
    parts
        .headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

/// Compare deux secrets en temps constant (pour une longueur donnée) : le
/// temps de réponse ne dit pas combien de caractères étaient justes.
fn same_secret(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

// ---------------------------------------------------------------------
// Outils
// ---------------------------------------------------------------------

/// Instant Unix en date-heure ISO 8601 à l'heure de Paris : `2026-11-16T08:00:00+01:00`.
pub(crate) fn iso(ts: i64) -> String {
    time::paris(ts).to_rfc3339()
}

fn parse_date(input: &str, field: &str) -> ApiResult<NaiveDate> {
    NaiveDate::parse_from_str(input.trim(), "%Y-%m-%d")
        .map_err(|_| ApiError::bad_request(format!("{field} : date attendue au format AAAA-MM-JJ")))
}

fn clean_title(input: &str, max: usize, field: &str) -> ApiResult<String> {
    let title = input.trim();
    if title.chars().count() > max {
        return Err(ApiError::bad_request(format!(
            "{field} trop long ({max} caractères au plus)"
        )));
    }
    Ok(title.to_string())
}

fn check_body(body: &str) -> ApiResult<()> {
    if body.chars().count() > BODY_MAX_CHARS {
        return Err(ApiError::bad_request(format!(
            "texte trop long ({BODY_MAX_CHARS} caractères au plus)"
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------------
// Tâches
// ---------------------------------------------------------------------

#[derive(Serialize)]
pub(crate) struct TaskOut {
    id: i64,
    title: String,
    done: bool,
    /// Colonne du Kanban : `todo`, `doing` ou `done`.
    status: &'static str,
    /// Jour prévu, `AAAA-MM-JJ`, ou `null`.
    due_date: Option<String>,
    /// Heure prévue, `HH:MM` à l'heure de Paris, ou `null`.
    due_time: Option<String>,
    /// `low`, `normal` ou `high`.
    priority: String,
    note: String,
    /// Sous-tâches, dans l'ordre.
    items: Vec<TaskItemOut>,
    /// Répétition : `daily`, `weekdays`, `weekly:1,3,5`, `monthly:31`, ou `null`.
    repeat: Option<String>,
    space: String,
    /// Instant où la tâche a été cochée, ou `null` si elle ne l'est pas.
    done_at: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct TaskItemOut {
    id: i64,
    title: String,
    done: bool,
}

/// Une ligne de `tasks`, avant d'y joindre les sous-tâches.
struct TaskRow {
    id: i64,
    title: String,
    done: bool,
    doing: bool,
    due_date: Option<String>,
    due_time: Option<String>,
    priority: String,
    note: String,
    repeat: Option<String>,
    space_id: i64,
    done_at: Option<i64>,
}

impl TaskRow {
    fn out(self, user: &ApiUser, items: Vec<TaskItemOut>) -> TaskOut {
        TaskOut {
            id: self.id,
            title: self.title,
            done: self.done,
            status: crate::tasks::status_of(self.done, self.doing),
            due_date: self.due_date,
            due_time: self.due_time,
            priority: self.priority,
            note: self.note,
            items,
            repeat: self.repeat,
            space: user.slug_of(self.space_id),
            done_at: self.done_at.map(iso),
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct TaskListQuery {
    space: Option<String>,
    /// `open` (par défaut : à faire et en cours), `todo`, `doing`, `done` ou `all`.
    status: Option<String>,
}

/// `GET /api/v1/tasks?space=ecole&status=open`
pub(crate) async fn list_tasks(
    user: ApiUser,
    State(state): State<AppState>,
    query: Result<Query<TaskListQuery>, QueryRejection>,
) -> ApiResult<Json<Vec<TaskOut>>> {
    let Query(query) = query?;
    Ok(Json(tasks_list(&state, &user, query).await?))
}

pub(crate) async fn tasks_list(
    state: &AppState,
    user: &ApiUser,
    query: TaskListQuery,
) -> ApiResult<Vec<TaskOut>> {
    let space = user.space_filter(query.space.as_deref())?;
    // (fait, en cours) : `None` pour ne pas filtrer.
    let (done, doing): (Option<bool>, Option<bool>) =
        match query.status.as_deref().unwrap_or("open") {
            "open" => (Some(false), None),
            "todo" => (Some(false), Some(false)),
            "doing" => (Some(false), Some(true)),
            "done" => (Some(true), None),
            "all" => (None, None),
            other => {
                return Err(ApiError::bad_request(format!(
                    "status inconnu « {other} » : open, todo, doing, done ou all"
                )));
            }
        };

    let rows = sqlx::query_as!(
        TaskRow,
        r#"SELECT t.id AS "id!", t.title AS "title!", t.done AS "done!: bool", t.doing AS "doing!: bool",
                  t.due_date, t.due_time, t.priority AS "priority!", t.note AS "note!", t.repeat,
                  t.space_id AS "space_id!", t.done_at AS "done_at?: i64"
           FROM taches_vues t
           WHERE t.lecteur = ?1 AND (?2 IS NULL OR t.space_id = ?2)
             AND (?3 IS NULL OR t.done = ?3) AND (?4 IS NULL OR t.doing = ?4)
           ORDER BY t.done, t.due_date IS NULL, t.due_date, t.due_time IS NULL, t.due_time, t.created_at
           LIMIT 500"#,
        user.id,
        space,
        done,
        doing
    )
    .fetch_all(&state.db)
    .await?;
    // Les sous-tâches de toutes ces tâches, en une requête.
    let mut items: HashMap<i64, Vec<TaskItemOut>> = HashMap::new();
    let wanted: std::collections::HashSet<i64> = rows.iter().map(|t| t.id).collect();
    for item in sqlx::query!(
        r#"SELECT i.task_id AS "task_id!", i.id AS "id!", i.title AS "title!", i.done AS "done!: bool"
           FROM etapes_vues i JOIN tasks t ON t.id = i.task_id
           WHERE i.lecteur = ?1 AND (?2 IS NULL OR t.space_id = ?2)
           ORDER BY i.task_id, i.position, i.id"#,
        user.id,
        space
    )
    .fetch_all(&state.db)
    .await?
    {
        if wanted.contains(&item.task_id) {
            items.entry(item.task_id).or_default().push(TaskItemOut {
                id: item.id,
                title: item.title,
                done: item.done,
            });
        }
    }
    Ok(rows
        .into_iter()
        .map(|t| {
            let list = items.remove(&t.id).unwrap_or_default();
            t.out(user, list)
        })
        .collect())
}

async fn fetch_task(db: &SqlitePool, user: &ApiUser, id: i64) -> ApiResult<TaskOut> {
    let task = sqlx::query_as!(
        TaskRow,
        r#"SELECT t.id AS "id!", t.title AS "title!", t.done AS "done!: bool", t.doing AS "doing!: bool",
                  t.due_date, t.due_time, t.priority AS "priority!", t.note AS "note!", t.repeat,
                  t.space_id AS "space_id!", t.done_at AS "done_at?: i64"
           FROM taches_vues t
           WHERE t.id = ? AND t.lecteur = ?"#,
        id,
        user.id
    )
    .fetch_optional(db)
    .await?
    .ok_or_else(|| ApiError::not_found("tâche"))?;
    let items = crate::tasks::items_of(db, user.id, id)
        .await?
        .into_iter()
        .map(|i| TaskItemOut {
            id: i.id,
            title: i.title,
            done: i.done,
        })
        .collect();
    Ok(task.out(user, items))
}

/// `GET /api/v1/tasks/{id}`
pub(crate) async fn get_task(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<TaskOut>> {
    Ok(Json(fetch_task(&state.db, &user, id).await?))
}

#[derive(Deserialize)]
pub(crate) struct NewTask {
    title: String,
    space: String,
    /// `AAAA-MM-JJ`. Absent : aujourd'hui, comme depuis le dashboard.
    due_date: Option<String>,
    /// `HH:MM`, heure de Paris.
    due_time: Option<String>,
    /// `low`, `normal` (par défaut) ou `high`.
    priority: Option<String>,
    note: Option<String>,
    /// `daily`, `weekdays`, `weekly` (ou `weekly:1,3,5`), `monthly` (ou `monthly:15`).
    repeat: Option<String>,
    /// Clé d'envoi, tirée au hasard par l'appareil : le même envoi rejoué rend
    /// la tâche déjà créée (table `task_envois`).
    key: Option<String>,
}

/// Une répétition saisie, rangée sous sa forme courte ; `None` : aucune.
fn api_repeat(raw: &str, anchor: Option<&str>) -> ApiResult<Option<String>> {
    let anchor = anchor
        .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
        .unwrap_or_else(|| time::paris_date(time::now()));
    crate::tasks::repeat::from_input(raw, &[], anchor)
        .map(|rule| rule.map(|r| r.store()))
        .map_err(|message| ApiError::bad_request(format!("repeat : {message}")))
}

fn api_time(raw: &str) -> ApiResult<Option<String>> {
    crate::tasks::parse_time(raw)
        .map_err(|_| ApiError::bad_request("due_time : heure attendue au format HH:MM"))
}

fn api_priority(raw: &str) -> ApiResult<&'static str> {
    crate::tasks::parse_priority(raw)
        .map_err(|_| ApiError::bad_request("priority : low, normal ou high"))
}

fn api_note(raw: &str) -> ApiResult<String> {
    let note = raw.trim();
    if note.chars().count() > crate::tasks::NOTE_MAX {
        return Err(ApiError::bad_request(format!(
            "note trop longue ({} caractères au plus)",
            crate::tasks::NOTE_MAX
        )));
    }
    Ok(note.to_string())
}

/// `POST /api/v1/tasks` `{"title": "…", "space": "ecole", "due_date": "2026-11-20"}`
pub(crate) async fn create_task(
    user: ApiUser,
    State(state): State<AppState>,
    payload: Result<Json<NewTask>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<TaskOut>)> {
    let Json(task) = payload?;
    Ok((
        StatusCode::CREATED,
        Json(task_create(&state, &user, task).await?),
    ))
}

pub(crate) async fn task_create(
    state: &AppState,
    user: &ApiUser,
    task: NewTask,
) -> ApiResult<TaskOut> {
    let mut tx = state.db.begin().await?;
    if let Some(cle) = task.key.as_deref()
        && let Some(deja) = prendre_cle(&mut tx, "task", user.id, cle).await?
    {
        tx.rollback().await?;
        return encore_la(fetch_task(&state.db, user, deja).await, "tâche");
    }
    let title = clean_title(&task.title, TASK_MAX_CHARS, "title")?;
    if title.is_empty() {
        return Err(ApiError::bad_request("title ne peut pas être vide"));
    }
    let space = user.space(&task.space)?.id;
    let now = time::now();
    let due = match task.due_date.as_deref() {
        Some(d) => parse_date(d, "due_date")?,
        None => time::paris_date(now),
    }
    .format("%Y-%m-%d")
    .to_string();
    let at = match task.due_time.as_deref() {
        Some(t) => api_time(t)?,
        None => None,
    };
    let priority = api_priority(task.priority.as_deref().unwrap_or("normal"))?;
    let note = api_note(task.note.as_deref().unwrap_or(""))?;
    let repeat = api_repeat(task.repeat.as_deref().unwrap_or(""), Some(&due))?;

    let id = sqlx::query!(
        "INSERT INTO tasks (user_id, space_id, title, due_date, due_time, priority, note, repeat, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        user.id,
        space,
        title,
        due,
        at,
        priority,
        note,
        repeat,
        now
    )
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    if let Some(cle) = task.key.as_deref() {
        noter_cle(&mut tx, "task", user.id, cle, id).await?;
    }
    tx.commit().await?;
    fetch_task(&state.db, user, id).await
}

/// Prend la clé d'envoi d'une création (`quoi` : `task` ou `note`, le préfixe de
/// la table `…_envois`). `Some` : clé déjà passée, avec le numéro de ce qu'elle
/// a créé (0, qui n'existe jamais, si c'est effacé depuis).
///
/// À appeler avant tout le reste : le premier envoi gagne, quel que soit le
/// corps du second. Un refus plus bas annule la transaction et rend la clé.
async fn prendre_cle(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    quoi: &'static str,
    user: i64,
    cle: &str,
) -> ApiResult<Option<i64>> {
    if !crate::messagerie::cle_valide(cle) {
        return Err(ApiError::bad_request(
            "key : 8 à 64 lettres, chiffres ou tirets",
        ));
    }
    let neuve = sqlx::query(&format!(
        "INSERT INTO {quoi}_envois (user_id, cle) VALUES (?, ?) ON CONFLICT DO NOTHING"
    ))
    .bind(user)
    .bind(cle)
    .execute(&mut **tx)
    .await?
    .rows_affected()
        == 1;
    if neuve {
        return Ok(None);
    }
    Ok(Some(
        sqlx::query_scalar(&format!(
            "SELECT coalesce({quoi}_id, 0) FROM {quoi}_envois WHERE user_id = ? AND cle = ?"
        ))
        .bind(user)
        .bind(cle)
        .fetch_one(&mut **tx)
        .await?,
    ))
}

/// Range ce que l'envoi a créé, dans la même transaction que [`prendre_cle`].
async fn noter_cle(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    quoi: &'static str,
    user: i64,
    cle: &str,
    id: i64,
) -> ApiResult<()> {
    sqlx::query(&format!(
        "UPDATE {quoi}_envois SET {quoi}_id = ? WHERE user_id = ? AND cle = ?"
    ))
    .bind(id)
    .bind(user)
    .bind(cle)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Ce qu'un envoi rejoué rend : la chose telle qu'elle est maintenant, ou 410 si
/// elle est supprimée ou dans un espace qui n'est plus accessible. Jamais
/// recréée.
fn encore_la<T>(lue: ApiResult<T>, quoi: &str) -> ApiResult<T> {
    match lue {
        Err(error) if error.status == StatusCode::NOT_FOUND => Err(ApiError::new(
            StatusCode::GONE,
            format!(
                "Cette {quoi} a déjà été créée ; elle est supprimée, ou son espace ne t'est plus accessible."
            ),
        )),
        lue => lue,
    }
}

#[derive(Deserialize, Default)]
pub(crate) struct TaskChanges {
    pub(crate) title: Option<String>,
    pub(crate) done: Option<bool>,
    /// `todo`, `doing` ou `done` : la colonne du Kanban. Pas avec `done`.
    pub(crate) status: Option<String>,
    pub(crate) due_date: Option<String>,
    /// `HH:MM` ; chaîne vide : plus d'heure.
    pub(crate) due_time: Option<String>,
    pub(crate) priority: Option<String>,
    pub(crate) note: Option<String>,
    /// Règle de répétition ; chaîne vide : ne plus répéter (rien n'est supprimé).
    pub(crate) repeat: Option<String>,
    /// Déplace la tâche vers cet espace.
    pub(crate) space: Option<String>,
}

/// Le corps d'un `PATCH` de tâche : `TaskChanges`, mais `due_date: null`
/// (retirer le jour) se distingue d'un `due_date` absent (ne rien changer).
/// `TaskChanges` garde `Option<String>` : le connecteur la construit tel quel.
#[derive(Deserialize)]
pub(crate) struct TaskPatch {
    #[serde(default, deserialize_with = "contenu::some")]
    due_date: Option<Option<String>>,
    #[serde(flatten)]
    changes: TaskChanges,
}

/// `PATCH /api/v1/tasks/{id}` `{"done": true}` (champs facultatifs : title,
/// done ou status, due_date, due_time, priority, note, repeat, space).
/// `"due_date": null` retire le jour et l'heure.
pub(crate) async fn update_task(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    payload: Result<Json<TaskPatch>, JsonRejection>,
) -> ApiResult<Json<TaskOut>> {
    let Json(TaskPatch {
        due_date,
        mut changes,
    }) = payload?;
    let clear_day = matches!(due_date, Some(None));
    changes.due_date = due_date.flatten();
    Ok(Json(
        task_update_with(&state, &user, id, changes, clear_day).await?,
    ))
}

pub(crate) async fn task_update(
    state: &AppState,
    user: &ApiUser,
    id: i64,
    changes: TaskChanges,
) -> ApiResult<TaskOut> {
    task_update_with(state, user, id, changes, false).await
}

/// `clear_day` : retirer le jour (et donc l'heure) de la tâche.
async fn task_update_with(
    state: &AppState,
    user: &ApiUser,
    id: i64,
    changes: TaskChanges,
    clear_day: bool,
) -> ApiResult<TaskOut> {
    let title = match changes.title.as_deref() {
        Some(t) => {
            let t = clean_title(t, TASK_MAX_CHARS, "title")?;
            if t.is_empty() {
                return Err(ApiError::bad_request("title ne peut pas être vide"));
            }
            Some(t)
        }
        None => None,
    };
    let due = match changes.due_date.as_deref() {
        Some(d) => Some(parse_date(d, "due_date")?.format("%Y-%m-%d").to_string()),
        None => None,
    };
    if changes.done.is_some() && changes.status.is_some() {
        return Err(ApiError::bad_request("done ou status, pas les deux"));
    }
    let status = match changes.status.as_deref() {
        Some(s) => Some(
            crate::tasks::parse_status(s)
                .map_err(|_| ApiError::bad_request("status : todo, doing ou done"))?,
        ),
        None => None,
    };
    // `Some(None)` : retirer l'heure.
    let at: Option<Option<String>> = match changes.due_time.as_deref() {
        Some(t) => Some(api_time(t)?),
        None => None,
    };
    let priority = match changes.priority.as_deref() {
        Some(p) => Some(api_priority(p)?),
        None => None,
    };
    let note = match changes.note.as_deref() {
        Some(n) => Some(api_note(n)?),
        None => None,
    };
    // L'espace cible est vérifié avant toute écriture.
    let target = match changes.space.as_deref() {
        Some(slug) => Some(user.space(slug)?.id),
        None => None,
    };
    let current = fetch_task(&state.db, user, id).await?;
    if target.is_some() {
        verrou::retirer(&state.db, user.id, Sorte::Tache, id, target).await?;
    }
    // `done` est une autre façon de dire la colonne : cocher, ou décocher une
    // tâche faite (une tâche en cours le reste).
    let status = match (status, changes.done) {
        (Some(status), _) => Some(status),
        (None, Some(true)) => Some("done"),
        (None, Some(false)) if current.done => Some("todo"),
        _ => None,
    };
    // `Some(None)` : ne plus répéter.
    let repeat: Option<Option<String>> = match changes.repeat.as_deref() {
        Some(raw) => Some(api_repeat(
            raw,
            due.as_deref()
                .or(current.due_date.as_deref().filter(|_| !clear_day)),
        )?),
        None => None,
    };
    // Une heure demande un jour.
    let day_after = due.clone().or(current.due_date.filter(|_| !clear_day));
    let time_after = match &at {
        Some(t) => t.clone(),
        None => current.due_time.filter(|_| !clear_day),
    };
    if time_after.is_some() && day_after.is_none() {
        return Err(ApiError::bad_request("due_time demande un due_date"));
    }
    let set_time = at.is_some();
    let at = at.flatten();
    let set_repeat = repeat.is_some();
    let repeat = repeat.flatten();

    // La colonne (et donc la coche) change après, par `set_status` : une
    // tâche récurrente qu'on coche crée la suivante avec ces valeurs.
    let changed = sqlx::query!(
        "UPDATE tasks SET
           title = COALESCE(?1, title),
           due_date = CASE WHEN ?11 THEN NULL ELSE COALESCE(?2, due_date) END,
           due_time = CASE WHEN ?3 THEN ?4 WHEN ?11 THEN NULL ELSE due_time END,
           priority = COALESCE(?5, priority),
           note = COALESCE(?6, note),
           repeat = CASE WHEN ?7 THEN ?8 ELSE repeat END
         WHERE id = ?9 AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?10)",
        title,
        due,
        set_time,
        at,
        priority,
        note,
        set_repeat,
        repeat,
        id,
        user.id,
        clear_day
    )
    .execute(&state.db)
    .await?
    .rows_affected();
    if changed == 0 {
        return Err(ApiError::not_found("tâche"));
    }
    if let Some(status) = status {
        crate::tasks::set_status(&state.db, user.id, id, status).await?;
    }
    if let Some(space) = target {
        crate::dashboard::move_task_to(&state.db, user.id, id, space).await?;
    }
    fetch_task(&state.db, user, id).await
}

#[derive(Deserialize)]
pub(crate) struct NewItem {
    title: String,
}

#[derive(Deserialize)]
pub(crate) struct ItemChanges {
    title: Option<String>,
    done: Option<bool>,
}

/// Une sous-tâche : 200 caractères au plus, jamais vide (comme sur le site).
fn item_title(raw: &str) -> ApiResult<String> {
    let title = clean_title(raw, crate::tasks::ITEM_MAX, "title")?;
    if title.is_empty() {
        return Err(ApiError::bad_request("title ne peut pas être vide"));
    }
    Ok(title)
}

/// `POST /api/v1/tasks/{id}/items` `{"title": "…"}` : la tâche entière.
pub(crate) async fn create_item(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    payload: Result<Json<NewItem>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<TaskOut>)> {
    let Json(new) = payload?;
    let title = item_title(&new.title)?;
    fetch_task(&state.db, &user, id).await?;
    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!: i64" FROM task_items WHERE task_id = ?"#,
        id
    )
    .fetch_one(&state.db)
    .await?;
    if count >= crate::tasks::ITEMS_MAX {
        return Err(ApiError::bad_request(format!(
            "{} sous-tâches au plus.",
            crate::tasks::ITEMS_MAX
        )));
    }
    sqlx::query!(
        "INSERT INTO task_items (task_id, title, position) VALUES (?, ?, ?)",
        id,
        title,
        count
    )
    .execute(&state.db)
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(fetch_task(&state.db, &user, id).await?),
    ))
}

/// `PATCH /api/v1/tasks/{id}/items/{item}` `{"title"?, "done"?}` : la tâche entière.
pub(crate) async fn update_item(
    user: ApiUser,
    State(state): State<AppState>,
    Path((id, item)): Path<(i64, i64)>,
    payload: Result<Json<ItemChanges>, JsonRejection>,
) -> ApiResult<Json<TaskOut>> {
    let Json(changes) = payload?;
    let title = changes.title.as_deref().map(item_title).transpose()?;
    fetch_task(&state.db, &user, id).await?;
    let changed = sqlx::query!(
        "UPDATE task_items SET title = COALESCE(?1, title) WHERE id = ?2 AND task_id = ?3",
        title,
        item,
        id
    )
    .execute(&state.db)
    .await?
    .rows_affected();
    if changed == 0 {
        return Err(ApiError::not_found("sous-tâche"));
    }
    if changes.done.is_some() {
        crate::tasks::cocher_etape(&state.db, user.id, id, item, changes.done).await?;
    }
    Ok(Json(fetch_task(&state.db, &user, id).await?))
}

/// `DELETE /api/v1/tasks/{id}/items/{item}` : la tâche entière.
pub(crate) async fn delete_item(
    user: ApiUser,
    State(state): State<AppState>,
    Path((id, item)): Path<(i64, i64)>,
) -> ApiResult<Json<TaskOut>> {
    fetch_task(&state.db, &user, id).await?;
    let deleted = sqlx::query!(
        "DELETE FROM task_items WHERE id = ? AND task_id = ?",
        item,
        id
    )
    .execute(&state.db)
    .await?
    .rows_affected();
    if deleted == 0 {
        return Err(ApiError::not_found("sous-tâche"));
    }
    Ok(Json(fetch_task(&state.db, &user, id).await?))
}

/// `DELETE /api/v1/tasks/{id}`
pub(crate) async fn delete_task(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    task_delete(&state, &user, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn task_delete(state: &AppState, user: &ApiUser, id: i64) -> ApiResult<()> {
    crate::dashboard::remove_task(&state.db, user.id, id)
        .await
        .map_err(|e| match e {
            AppError::NotFound => ApiError::not_found("tâche"),
            other => other.into(),
        })
}

// ---------------------------------------------------------------------
// Notes
// ---------------------------------------------------------------------

#[derive(Serialize)]
pub(crate) struct NoteSummary {
    id: i64,
    title: String,
    space: String,
    pinned: bool,
    tags: Vec<String>,
    /// Début du texte, sans Markdown, ou passage trouvé par la recherche.
    excerpt: String,
    updated_at: String,
}

#[derive(Serialize)]
pub(crate) struct NoteOut {
    id: i64,
    title: String,
    body_md: String,
    space: String,
    pinned: bool,
    tags: Vec<String>,
    /// Dossier de la note dans son espace ; `null` à la racine.
    folder: Option<i64>,
    /// Compteur de modifications : à renvoyer dans `PATCH` pour détecter une
    /// modification faite ailleurs entre-temps (409).
    revision: i64,
    created_at: String,
    updated_at: String,
}

#[derive(Deserialize)]
pub(crate) struct NoteListQuery {
    /// Recherche plein texte (titre et contenu, accents ignorés).
    q: Option<String>,
    space: Option<String>,
    tag: Option<String>,
    limit: Option<i64>,
}

/// `GET /api/v1/notes?q=vlan&space=ecole&tag=reseau&limit=20`
pub(crate) async fn list_notes(
    user: ApiUser,
    State(state): State<AppState>,
    query: Result<Query<NoteListQuery>, QueryRejection>,
) -> ApiResult<Json<Vec<NoteSummary>>> {
    let Query(query) = query?;
    Ok(Json(notes_list(&state, &user, query).await?))
}

pub(crate) async fn notes_list(
    state: &AppState,
    user: &ApiUser,
    query: NoteListQuery,
) -> ApiResult<Vec<NoteSummary>> {
    let space = user.space_filter(query.space.as_deref())?;
    let tag = query
        .tag
        .as_deref()
        .map(notes::normalize_tag)
        .filter(|t| !t.is_empty());
    let limit = query.limit.unwrap_or(20).clamp(1, 100);
    let q = query.q.unwrap_or_default();

    // Tri sur les petites colonnes, puis chaque note lue seule
    // (`cle::lire_note`) : SQLite garderait sinon les textes entiers en triant.
    let mut items: Vec<NoteSummary> = Vec::new();
    match notes::fts_query(&q) {
        Some(fts) => {
            let mots = notes::mots_cherches(&fts);
            let rows = sqlx::query!(
            r#"SELECT n.id AS "id!", n.space_id AS "space_id!: i64",
                      n.pinned AS "pinned!: bool", n.updated_at AS "updated_at!: i64"
               FROM notes_fts
               JOIN notes n ON n.id = notes_fts.rowid
               WHERE notes_fts MATCH ?1 AND n.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?2) AND (?3 IS NULL OR n.space_id = ?3)
                 AND (?4 IS NULL OR EXISTS (
                       SELECT 1 FROM note_tags nt JOIN tags t ON t.id = nt.tag_id
                       WHERE nt.note_id = n.id AND t.name = ?4))
               ORDER BY bm25(notes_fts, 5.0, 1.0)
               LIMIT ?5"#,
            fts,
            user.id,
            space,
            tag,
            limit
        )
        .fetch_all(&state.db)
        .await;
            let rows = match rows {
                Err(e) if notes::requete_refusee(&e) => {
                    return Err(ApiError::bad_request(
                        "recherche non comprise : essaie d'autres mots",
                    ));
                }
                rows => rows?,
            };
            for n in rows {
                let Some((title, body)) = notes::cle::lire_note(&state.db, n.id).await? else {
                    continue;
                };
                items.push(NoteSummary {
                    id: n.id,
                    title,
                    space: user.slug_of(n.space_id),
                    pinned: n.pinned,
                    tags: Vec::new(),
                    excerpt: notes::extrait_note(&body, &mots, "", "", 24),
                    updated_at: iso(n.updated_at),
                });
            }
        }
        None => {
            let rows = sqlx::query!(
            r#"SELECT n.id AS "id!", n.space_id AS "space_id!: i64",
                      n.pinned AS "pinned!: bool", n.updated_at AS "updated_at!: i64"
               FROM notes n
               WHERE n.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1) AND (?2 IS NULL OR n.space_id = ?2)
                 AND (?3 IS NULL OR EXISTS (
                       SELECT 1 FROM note_tags nt JOIN tags t ON t.id = nt.tag_id
                       WHERE nt.note_id = n.id AND t.name = ?3))
               ORDER BY n.pinned DESC, n.updated_at DESC
               LIMIT ?4"#,
            user.id,
            space,
            tag,
            limit
        )
        .fetch_all(&state.db)
        .await?;
            for n in rows {
                let Some((title, body)) = notes::cle::lire_note(&state.db, n.id).await? else {
                    continue;
                };
                let head: String = body.chars().take(600).collect();
                items.push(NoteSummary {
                    id: n.id,
                    title,
                    space: user.slug_of(n.space_id),
                    pinned: n.pinned,
                    tags: Vec::new(),
                    excerpt: markdown::excerpt(&head, 200),
                    updated_at: iso(n.updated_at),
                });
            }
        }
    }

    // Tags de toutes les notes de l'utilisateur, en une requête.
    let mut tags: HashMap<i64, Vec<String>> = HashMap::new();
    for row in sqlx::query!(
        r#"SELECT nt.note_id AS "note_id!", t.name AS "name!"
           FROM note_tags nt
           JOIN tags t ON t.id = nt.tag_id
           JOIN notes n ON n.id = nt.note_id
           WHERE n.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)
           ORDER BY t.name"#,
        user.id
    )
    .fetch_all(&state.db)
    .await?
    {
        tags.entry(row.note_id).or_default().push(row.name);
    }
    for item in &mut items {
        item.tags = tags.remove(&item.id).unwrap_or_default();
    }
    Ok(items)
}

pub(crate) async fn fetch_note(db: &SqlitePool, user: &ApiUser, id: i64) -> ApiResult<NoteOut> {
    let note = sqlx::query!(
        r#"SELECT id AS "id!", title, body_md, space_id, pinned AS "pinned!: bool", created_at, updated_at,
                  folder_id, revision AS "revision!: i64"
           FROM notes WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)"#,
        id,
        user.id
    )
    .fetch_optional(db)
    .await?
    .ok_or_else(|| ApiError::not_found("note"))?;
    let tags = notes::tags_of(db, user.id, id)
        .await?
        .into_iter()
        .map(|t| t.name)
        .collect();
    Ok(NoteOut {
        id: note.id,
        title: cle().titre(note.id, &note.title)?,
        body_md: cle().texte(note.id, &note.body_md)?,
        space: user.slug_of(note.space_id),
        pinned: note.pinned,
        tags,
        folder: note.folder_id,
        revision: note.revision,
        created_at: iso(note.created_at),
        updated_at: iso(note.updated_at),
    })
}

/// `GET /api/v1/notes/{id}` : la note complète, avec son texte Markdown.
pub(crate) async fn get_note(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<NoteOut>> {
    Ok(Json(note_lue(&state, &user, id).await?))
}

/// La note complète, telle que l'appelant la lit : s'il en renvoie le texte
/// modifié, seules ses modifications s'appliquent ([`note_ecrire`]).
pub(crate) async fn note_lue(state: &AppState, user: &ApiUser, id: i64) -> ApiResult<NoteOut> {
    state.live.doute(id);
    let note = fetch_note(&state.db, user, id).await?;
    let suivi = suivi(user, id, note.created_at.clone());
    state
        .live
        .lue(suivi, note.revision, &note.title, &note.body_md, false);
    Ok(note)
}

fn suivi(user: &ApiUser, note: i64, creee: String) -> Suivi {
    Suivi {
        note,
        creee,
        user: user.id,
        app: user.app,
    }
}

#[derive(Deserialize)]
pub(crate) struct NewNote {
    title: String,
    #[serde(default)]
    body_md: String,
    space: String,
    #[serde(default)]
    tags: Vec<String>,
    /// Clé d'envoi, comme celle d'une tâche (table `note_envois`).
    key: Option<String>,
}

/// `POST /api/v1/notes` `{"title": "…", "body_md": "…", "space": "ecole", "tags": ["reseau"]}`
pub(crate) async fn create_note(
    user: ApiUser,
    State(state): State<AppState>,
    payload: Result<Json<NewNote>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<NoteOut>)> {
    let Json(note) = payload?;
    Ok((
        StatusCode::CREATED,
        Json(note_create(&state, &user, note).await?),
    ))
}

pub(crate) async fn note_create(
    state: &AppState,
    user: &ApiUser,
    note: NewNote,
) -> ApiResult<NoteOut> {
    let mut tx = state.db.begin().await?;
    if let Some(cle) = note.key.as_deref()
        && let Some(deja) = prendre_cle(&mut tx, "note", user.id, cle).await?
    {
        tx.rollback().await?;
        return encore_la(fetch_note(&state.db, user, deja).await, "note");
    }
    let title = clean_title(&note.title, notes::TITLE_MAX_CHARS, "title")?;
    let body = notes::normalize_newlines(&note.body_md);
    check_body(&body)?;
    if title.is_empty() && body.trim().is_empty() {
        return Err(ApiError::bad_request(
            "une note a besoin d'un titre ou d'un texte",
        ));
    }
    if note.tags.len() > MAX_TAGS_PER_REQUEST {
        return Err(ApiError::bad_request(format!(
            "{MAX_TAGS_PER_REQUEST} tags au plus par requête"
        )));
    }
    let space = user.space(&note.space)?.id;
    let now = time::now();

    let id = sqlx::query!(
        "INSERT INTO notes (user_id, space_id, created_at, updated_at) VALUES (?, ?, ?, ?)",
        user.id,
        space,
        now,
        now
    )
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    crate::notes::cle::ecrire(&mut tx, id, &title, &body).await?;
    if let Some(cle) = note.key.as_deref() {
        noter_cle(&mut tx, "note", user.id, cle, id).await?;
    }
    tx.commit().await?;
    for tag in &note.tags {
        notes::attach_tag(&state.db, user.id, id, tag).await?;
    }
    note_lue(state, user, id).await
}

#[derive(Deserialize, Default)]
pub(crate) struct NoteChanges {
    pub(crate) title: Option<String>,
    /// Remplace tout le texte. Ce que d'autres y ont écrit depuis que l'appelant l'a
    /// lu reste.
    pub(crate) body_md: Option<String>,
    /// Ajoute ce texte à la fin, après une ligne vide.
    pub(crate) append: Option<String>,
    pub(crate) pinned: Option<bool>,
    /// Déplace la note vers cet espace.
    pub(crate) space: Option<String>,
    /// Range la note dans ce dossier de son espace ; `null` : sa racine.
    #[serde(default, deserialize_with = "contenu::some")]
    pub(crate) folder: Option<Option<i64>>,
    #[serde(default)]
    pub(crate) add_tags: Vec<String>,
    #[serde(default)]
    pub(crate) remove_tags: Vec<String>,
    /// `revision` lue avec la note : si elle a changé depuis, rien n'est écrit
    /// (409). Absente : la modification passe, comme avant.
    pub(crate) revision: Option<i64>,
    /// Le connecteur : la `revision` que Claude dit avoir lue, d'où part son texte. Si
    /// le serveur l'a oubliée et que la note a changé, rien n'est écrit. Jamais lu d'une
    /// requête.
    #[serde(skip)]
    pub(crate) lue: Option<i64>,
    /// Une version de l'historique, remise telle quelle ([`notes::historique::remettre`]) :
    /// ni réunion avec une lecture, ni limite de longueur. Jamais lu d'une requête.
    #[serde(skip)]
    pub(crate) remise: bool,
}

/// `PATCH /api/v1/notes/{id}` (champs facultatifs : title, body_md ou append,
/// pinned, space, add_tags)
pub(crate) async fn update_note(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    payload: Result<Json<NoteChanges>, JsonRejection>,
) -> ApiResult<Json<NoteOut>> {
    let Json(changes) = payload?;
    Ok(Json(note_update(&state, &user, id, changes).await?))
}

impl NoteChanges {
    /// Le texte, le titre ou les étiquettes : ce que montre la page de la note.
    fn touche_la_page(&self) -> bool {
        self.title.is_some()
            || self.body_md.is_some()
            || self.append.is_some()
            || !self.add_tags.is_empty()
            || !self.remove_tags.is_empty()
    }
}

fn note_conflict() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "Modifiée ailleurs entre-temps : copie tes changements, puis recharge la note",
    )
}

pub(crate) async fn note_update(
    state: &AppState,
    user: &ApiUser,
    id: i64,
    changes: NoteChanges,
) -> ApiResult<NoteOut> {
    if changes.body_md.is_some() && changes.append.is_some() {
        return Err(ApiError::bad_request(
            "body_md et append ne vont pas ensemble : l'un remplace, l'autre ajoute",
        ));
    }
    if changes.add_tags.len() + changes.remove_tags.len() > MAX_TAGS_PER_REQUEST {
        return Err(ApiError::bad_request(format!(
            "{MAX_TAGS_PER_REQUEST} tags au plus par requête"
        )));
    }
    // L'espace cible est vérifié avant toute écriture.
    let target_space = match changes.space.as_deref() {
        Some(slug) => Some(user.space(slug)?.clone()),
        None => None,
    };

    let current = sqlx::query!(
        r#"SELECT title, body_md, space_id, revision AS "revision!: i64" FROM notes WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)"#,
        id,
        user.id
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("note"))?;
    verrou::verifier(&state.db, user.id, Element::Note(id)).await?;
    if let Some(space) = &target_space {
        verrou::retirer(&state.db, user.id, Sorte::Note, id, Some(space.id)).await?;
    }
    // Avant toute écriture : une note modifiée ailleurs ne reçoit rien (même
    // règle et même message que l'enregistrement du site).
    if changes.revision.is_some_and(|r| r != current.revision) {
        return Err(note_conflict());
    }
    note_ecrire(state, user, id, &changes, target_space.as_ref()).await?;
    if let Some(space) = target_space {
        state.live.lecture_seule(&state.db, id).await;
        // Ses images la suivent, comme sur le site.
        notes::carry_images(state, user.id, id, current.space_id, space.id, None).await?;
    }
    if let Some(pinned) = changes.pinned {
        let mut tx = verrou::ecrire(&state.db, user.id, Element::Note(id)).await?;
        sqlx::query!(
            "UPDATE notes SET pinned = ? WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
            pinned,
            id,
            user.id
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
    }
    if let Some(folder) = changes.folder {
        notes::file_in_folder(&state.db, user.id, id, folder).await?;
    }
    for tag in &changes.add_tags {
        notes::attach_tag(&state.db, user.id, id, tag).await?;
    }
    for tag in &changes.remove_tags {
        let name = notes::normalize_tag(tag);
        let found = sqlx::query_scalar!(
            r#"SELECT t.id AS "id!" FROM note_tags nt JOIN tags t ON t.id = nt.tag_id
               WHERE nt.note_id = ? AND t.name = ?"#,
            id,
            name
        )
        .fetch_optional(&state.db)
        .await?;
        if let Some(tag_id) = found {
            notes::detach_tag(&state.db, user.id, id, tag_id).await?;
        }
    }
    if changes.touche_la_page() {
        // Ouverte quelque part, la note y change sans recharger. Le nom affiché n'est
        // jamais celui d'un jeton, que son propriétaire a choisi pour lui.
        let nom = user.via.starts_with("Claude").then_some("Claude");
        state
            .live
            .ecrite_ailleurs(&state.db, user.id, id, nom)
            .await;
    }
    if changes.remise {
        // La personne remet une version : son Claude, lui, ne l'a pas lue.
        return fetch_note(&state.db, user, id).await;
    }
    note_lue(state, user, id).await
}

/// Le titre et le texte de `changes`, lus et écrits sous le même verrou, après le
/// passage dans l'espace `vers`.
async fn note_ecrire(
    state: &AppState,
    user: &ApiUser,
    id: i64,
    changes: &NoteChanges,
    vers: Option<&Space>,
) -> ApiResult<()> {
    let mut tx = verrou::ecrire(&state.db, user.id, Element::Note(id)).await?;
    let current = notes::live::load(&mut *tx, user.id, id)
        .await?
        .ok_or_else(|| ApiError::not_found("note"))?;
    if changes.revision.is_some_and(|r| r != current.revision) {
        return Err(note_conflict());
    }
    let suivi = suivi(user, id, iso(current.created_at));
    let mut title = match changes.title.as_deref() {
        Some(t) => clean_title(t, notes::TITLE_MAX_CHARS, "title")?,
        None => current.title.clone(),
    };
    // Le texte envoyé, s'il n'est pas écrit tel quel : à retenir une fois écrit.
    let mut complete = None;
    let body = match (changes.body_md.as_deref(), changes.append.as_deref()) {
        (Some(body), _) if changes.remise => notes::normalize_newlines(body),
        (Some(body), _) => {
            let body = notes::normalize_newlines(body);
            check_body(&body)?;
            match state.live.partie_de(&suivi, &body, changes.lue) {
                // Écrit d'après une lecture dépassée : ce que d'autres ont changé
                // depuis reste, dans le texte comme dans le titre.
                Some(partie) if changes.revision.is_none() => {
                    if title == partie.titre_lu && partie.titre != current.title {
                        title.clone_from(&current.title);
                    }
                    let reuni = notes::fusion::fusion(&partie.texte, &current.body_md, &body);
                    if reuni != body {
                        complete = Some((title.clone(), body));
                    }
                    reuni
                }
                None if changes.lue.is_some_and(|r| r != current.revision) => {
                    return Err(ApiError::new(
                        StatusCode::CONFLICT,
                        "la note a changé depuis ta lecture, rien n'a été écrit : relis-la avec lire_note, puis recommence",
                    ));
                }
                _ => body,
            }
        }
        (None, Some(extra)) => {
            let extra = notes::normalize_newlines(extra.trim_end());
            let kept = current.body_md.trim_end();
            if kept.is_empty() {
                extra
            } else {
                format!("{kept}\n\n{extra}")
            }
        }
        (None, None) => current.body_md.clone(),
    };
    if !changes.remise {
        check_body(&body)?;
    }
    // Avant d'écrire : l'historique s'efface en changeant d'espace, et garde ensuite
    // le texte remplacé ici. Sauf si l'espace a d'autres lecteurs : ils ne voient
    // jamais un texte d'avant (SPEC, « Historique d'une note »).
    let mut garder = true;
    if let Some(space) = vers {
        garder = sqlx::query_scalar(
            "SELECT NOT EXISTS (
               SELECT 1 FROM space_access n WHERE n.space_id = ?1 AND n.user_id NOT IN (
                 SELECT a.user_id FROM space_access a JOIN notes ON notes.space_id = a.space_id
                  WHERE notes.id = ?2))",
        )
        .bind(space.id)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        // Un dossier appartient à un espace : une note qui change d'espace va
        // à la racine du nouveau (SPEC, « Dossiers »).
        verrou::retirer(&mut *tx, user.id, Sorte::Note, id, Some(space.id)).await?;
        crate::folders::target(&mut *tx, user.id, space.id, None).await?;
        sqlx::query!(
            "UPDATE notes SET folder_id = CASE WHEN space_id = ?1 THEN folder_id END, space_id = ?1
             WHERE id = ?2 AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?3)",
            space.id,
            id,
            user.id
        )
        .execute(&mut *tx)
        .await?;
    }
    let retenir = |suivi| {
        if let Some((titre, envoi)) = &complete {
            state.live.lue(suivi, current.revision, titre, envoi, true);
        }
    };
    if title == current.title && body == current.body_md {
        tx.commit().await?;
        retenir(suivi);
        return Ok(());
    }
    // Ici, et nulle part ailleurs pour l'API et le connecteur, `current` est encore le
    // texte d'avant, et `tx` tient le verrou d'écriture.
    let now = time::now();
    let touched = sqlx::query!(
        "UPDATE notes SET updated_at = ?1, revision = revision + 1
             WHERE id = ?2 AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?3)
               AND (?4 IS NULL OR revision = ?4)",
        now,
        id,
        user.id,
        changes.revision
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    // Supprimée ou sortie de ses espaces : rien à écrire.
    if touched == 0 {
        return Err(ApiError::not_found("note"));
    }
    // L'app iPhone écrit pour la personne qui la tient ; un jeton, une
    // application ou une remise laissent toujours une version.
    let via = (!user.app).then_some(user.via.as_str());
    if garder {
        notes::historique::garder(&mut tx, id, user.id, via, now).await?;
    }
    crate::notes::cle::ecrire(&mut tx, id, &title, &body).await?;
    // Une version remise l'est par une personne, sur le site.
    let apres = (title.as_str(), body.as_str());
    if !changes.remise {
        let avant = (current.title.as_str(), current.body_md.as_str());
        state.live.ecrite(suivi.clone(), avant, apres);
    }
    if let Err(error) = tx.commit().await {
        state.live.annulee(&suivi, apres);
        return Err(error.into());
    }
    if !garder {
        state.live.repartir(id);
    }
    retenir(suivi);
    Ok(())
}

/// `DELETE /api/v1/notes/{id}` : dans la corbeille (30 jours pour la
/// restaurer, depuis le site ou par `POST /api/v1/trash/note/{id}/restore`).
pub(crate) async fn delete_note(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    note_delete(&state, &user, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn note_delete(state: &AppState, user: &ApiUser, id: i64) -> ApiResult<()> {
    crate::trash::note(&state.db, user.who(), id)
        .await
        .map_err(|e| match e {
            AppError::NotFound => ApiError::not_found("note"),
            other => other.into(),
        })
}

// ---------------------------------------------------------------------
// Moi
// ---------------------------------------------------------------------

/// Version la plus ancienne de l'app iPhone que le serveur accepte. L'app la
/// compare à la sienne et demande une mise à jour si elle est plus vieille.
const APP_VERSION_MIN: &str = "1.0";

#[derive(Serialize)]
pub(crate) struct MoiOut {
    id: i64,
    email: String,
    /// « Prénom Nom », ou l'email tant que le profil est vide.
    nom: String,
    /// Faux pour un compte Google ou Microsoft sans mot de passe : la
    /// suppression du compte demande alors une connexion récente.
    a_mot_de_passe: bool,
    /// Nom de l'école d'un compte d'organisation, sinon `null`.
    ecole: Option<String>,
    /// Essai fini : toute écriture est refusée (403).
    lecture_seule: bool,
    /// À afficher en bandeau : pour l'instant, la raison de la lecture seule.
    message: Option<String>,
    /// Modules que le compte a coupés : leurs routes rendent 404.
    modules_coupes: Vec<&'static str>,
    version_min: &'static str,
    /// `POST /tasks` connaît `key` : un serveur plus ancien l'ignore en silence.
    task_keys: bool,
    /// De même pour `POST /notes`.
    note_keys: bool,
}

/// `GET /api/v1/moi` : qui est connecté, et ce que l'app doit savoir avant d'afficher.
pub(crate) async fn moi(user: ApiUser, State(state): State<AppState>) -> ApiResult<Json<MoiOut>> {
    let row = sqlx::query!(
        r#"SELECT u.email, u.first_name, u.last_name, o.nom AS "ecole?",
                  u.password_hash IS NOT NULL AS "a_mot_de_passe!: bool"
           FROM users u LEFT JOIN organisations o ON o.id = u.organisation_id
           WHERE u.id = ?"#,
        user.id
    )
    .fetch_one(&state.db)
    .await?;
    let name = format!("{} {}", row.first_name, row.last_name);
    Ok(Json(MoiOut {
        id: user.id,
        nom: match name.trim() {
            "" => row.email.clone(),
            name => name.to_string(),
        },
        email: row.email,
        a_mot_de_passe: row.a_mot_de_passe,
        ecole: row.ecole,
        lecture_seule: user.lecture_seule,
        message: user
            .lecture_seule
            .then(|| crate::essai::MESSAGE.to_string()),
        modules_coupes: user.cut.clone(),
        version_min: APP_VERSION_MIN,
        task_keys: true,
        note_keys: true,
    }))
}

// ---------------------------------------------------------------------
// Agenda
// ---------------------------------------------------------------------

#[derive(Serialize)]
pub(crate) struct EventOut {
    /// Titre complet, tel que dans le flux iCal.
    title: String,
    /// Matière (début du titre Pronote, avant le premier « - »).
    subject: String,
    /// Reste du titre : professeur, groupe…
    details: String,
    location: String,
    start: String,
    end: String,
    all_day: bool,
    space: String,
    /// Identifiant d'un événement créé dans dashu (modifiable par
    /// `/api/v1/events/{id}`) ; `null` pour un cours d'un flux iCal.
    event: Option<i64>,
}

#[derive(Deserialize)]
pub(crate) struct CalendarQuery {
    /// Premier jour, `AAAA-MM-JJ` (par défaut : aujourd'hui).
    from: Option<String>,
    /// Dernier jour inclus (par défaut : `from` + 6 jours).
    to: Option<String>,
    space: Option<String>,
}

/// `GET /api/v1/calendar?from=2026-11-16&to=2026-11-20&space=ecole`
///
/// `space=perso` donne, comme dans l'application, les agendas de tous les
/// espaces ; chaque événement garde le slug de son espace. L'événement qu'un
/// autre membre montre au groupe n'y est pas : rien ici ne dirait qu'il est à
/// un autre, et l'app proposerait de le modifier.
pub(crate) async fn calendar(
    user: ApiUser,
    State(state): State<AppState>,
    query: Result<Query<CalendarQuery>, QueryRejection>,
) -> ApiResult<Json<Vec<EventOut>>> {
    let Query(query) = query?;
    Ok(Json(calendar_events(&state, &user, query).await?))
}

pub(crate) async fn calendar_events(
    state: &AppState,
    user: &ApiUser,
    query: CalendarQuery,
) -> ApiResult<Vec<EventOut>> {
    let space = match query.space.as_deref() {
        Some(slug) if user.space(slug)?.is_overview() => None,
        other => user.space_filter(other)?,
    };
    let first = match query.from.as_deref() {
        Some(d) => parse_date(d, "from")?,
        None => time::paris_date(time::now()),
    };
    let last = match query.to.as_deref() {
        Some(d) => parse_date(d, "to")?,
        None => first + Duration::days(6),
    };
    if last < first {
        return Err(ApiError::bad_request("to doit être après from"));
    }
    if (last - first).num_days() >= CALENDAR_MAX_DAYS {
        return Err(ApiError::bad_request(format!(
            "période trop longue ({CALENDAR_MAX_DAYS} jours au plus)"
        )));
    }
    let from = time::day_start(first);
    let to = time::day_start(last + Duration::days(1));

    let events = sqlx::query!(
        r#"SELECT e.title AS "title!: String", e.location AS "location!: String",
                  e.starts_at AS "starts_at!: i64", e.ends_at AS "ends_at!: i64",
                  e.all_day AS "all_day!: bool", e.space_id AS "space_id!: i64",
                  e.event_id AS "event_id?: i64"
           FROM agenda_items e
           WHERE e.user_id = ?1 AND (?2 IS NULL AND NOT e.doublon OR e.space_id = ?2) AND e.auteur IS NULL
             AND e.ends_at > ?3 AND e.starts_at < ?4
           ORDER BY e.starts_at, e.ends_at
           LIMIT 1000"#,
        user.id,
        space,
        from,
        to
    )
    .fetch_all(&state.db)
    .await?
    .into_iter()
    .map(|e| EventOut {
        subject: ical::subject(&e.title).to_string(),
        details: ical::details(&e.title),
        title: e.title,
        location: e.location,
        start: iso(e.starts_at),
        end: iso(e.ends_at),
        all_day: e.all_day,
        space: user.slug_of(e.space_id),
        event: e.event_id,
    })
    .collect();
    Ok(events)
}

#[derive(Serialize)]
pub(crate) struct RefreshOut {
    sources: usize,
    failures: usize,
}

/// `POST /api/v1/calendar/refresh` : resynchronise tout de suite les flux iCal.
pub(crate) async fn refresh_calendar(
    user: ApiUser,
    State(state): State<AppState>,
) -> ApiResult<Json<RefreshOut>> {
    Ok(Json(calendar_refresh(&state, &user).await?))
}

pub(crate) async fn calendar_refresh(state: &AppState, user: &ApiUser) -> ApiResult<RefreshOut> {
    let sources = sync::a_relire(&state.db, user.id, None, false).await?;
    if !sources.is_empty() {
        ratelimit::passer(&state.debit_flux, &user.id).map_err(ApiError::trop_d_appels)?;
    }
    Ok(RefreshOut {
        sources: sources.len(),
        failures: sync::relire(state, &sources).await,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparaison_de_secrets() {
        assert!(same_secret(b"abcdef", b"abcdef"));
        assert!(!same_secret(b"abcdef", b"abcdeg"));
        assert!(!same_secret(b"abc", b"abcdef"));
        assert!(!same_secret(b"", b"x"));
    }
}
