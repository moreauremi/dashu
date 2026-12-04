//! Page Tâches (SPEC, « Tâches avancées et rappels », lot 2) : un Kanban à
//! trois colonnes (À faire, En cours, Fait) et le détail d'une tâche (heure,
//! priorité, note, sous-tâches).
//!
//! Les tâches restent celles du widget du dashboard et de la barre de
//! commandes : cocher ici vaut cocher là-bas. Une tâche cochée quitte « En
//! cours » ; la colonne Fait montre les sept derniers jours. Toutes les
//! écritures passent par `space_access` : une tâche d'un espace qu'on ne
//! voit pas répond 404.

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::Response;
use chrono::NaiveDate;
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::spaces::{Space, SpaceTag};
use crate::time;
use crate::web::{self, AppError, AppResult, local_path, see_other};

/// Priorités, de la plus basse à la plus haute.
pub const PRIORITIES: &[&str] = &["low", "normal", "high"];
/// Colonnes du Kanban (statuts d'une tâche).
pub const STATUSES: &[&str] = &["todo", "doing", "done"];
const TITLE_MAX: usize = 200;
/// Longueur d'une note de tâche, en caractères.
pub const NOTE_MAX: usize = 4000;
const ITEM_MAX: usize = 200;
/// Sous-tâches au plus, par tâche.
const ITEMS_MAX: i64 = 50;
/// La colonne Fait montre les tâches cochées depuis ce nombre de jours.
const DONE_DAYS: i64 = 7;

pub fn parse_priority(raw: &str) -> Result<&'static str, String> {
    PRIORITIES
        .iter()
        .find(|p| **p == raw)
        .copied()
        .ok_or_else(|| format!("Priorité inconnue : {}.", PRIORITIES.join(", ")))
}

pub fn parse_status(raw: &str) -> Result<&'static str, String> {
    STATUSES
        .iter()
        .find(|s| **s == raw)
        .copied()
        .ok_or_else(|| format!("Statut inconnu : {}.", STATUSES.join(", ")))
}

/// Une heure « HH:MM » (00:00 à 23:59) ; vide : pas d'heure.
pub fn parse_time(raw: &str) -> Result<Option<String>, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    chrono::NaiveTime::parse_from_str(raw, "%H:%M")
        .map(|t| Some(t.format("%H:%M").to_string()))
        .map_err(|_| "Heure invalide (HH:MM).".to_string())
}

/// Un jour « AAAA-MM-JJ » ; vide : sans date.
pub fn parse_day(raw: &str) -> Result<Option<NaiveDate>, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    NaiveDate::parse_from_str(raw, "%Y-%m-%d")
        .map(Some)
        .map_err(|_| "Date invalide.".to_string())
}

pub fn status_of(done: bool, doing: bool) -> &'static str {
    match (done, doing) {
        (true, _) => "done",
        (false, true) => "doing",
        (false, false) => "todo",
    }
}

/// Change la colonne d'une tâche. Cochée, elle garde son heure de fin si
/// elle l'était déjà ; décochée, elle la perd. Rend `false` si la tâche
/// n'est pas accessible. Aussi pour l'API.
pub async fn set_status(db: &SqlitePool, user: i64, id: i64, status: &str) -> AppResult<bool> {
    let (done, doing) = match status {
        "todo" => (false, false),
        "doing" => (false, true),
        "done" => (true, false),
        _ => return Err(AppError::BadRequest("Statut inconnu.".into())),
    };
    let now = time::now();
    // Dans le SET, les colonnes désignent encore les anciennes valeurs.
    let changed = sqlx::query!(
        "UPDATE tasks SET
             done_at = CASE WHEN ?1 THEN (CASE WHEN done THEN done_at ELSE ?2 END) ELSE NULL END,
             done = ?1, doing = ?3
         WHERE id = ?4 AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?5)",
        done,
        now,
        doing,
        id,
        user
    )
    .execute(db)
    .await?
    .rows_affected();
    Ok(changed > 0)
}

// ------------------------------------------------------------------ Kanban

/// Une carte du Kanban.
pub struct Card {
    pub id: i64,
    pub title: String,
    /// Perso : l'espace de la tâche.
    pub tag: Option<SpaceTag>,
    /// « aujourd'hui · 14:00 », « mar. 9 déc. », vide sans date.
    pub due: String,
    pub late: bool,
    pub priority: String,
    /// « 2/5 » : sous-tâches faites sur le total ; vide sans sous-tâche.
    pub items: String,
    pub status: &'static str,
}

pub struct Column {
    pub key: &'static str,
    pub label: &'static str,
    pub cards: Vec<Card>,
}

pub struct FilterLink {
    pub label: &'static str,
    pub href: String,
    pub active: bool,
}

/// Onglet d'une colonne, sur téléphone.
pub struct Tab {
    pub key: &'static str,
    pub label: &'static str,
    pub count: usize,
    pub href: String,
    pub active: bool,
}

#[derive(Template)]
#[template(path = "tasks/board.html")]
struct BoardPage {
    shell: Shell,
    columns: Vec<Column>,
    filters: Vec<FilterLink>,
    tabs: Vec<Tab>,
    /// Colonne montrée sur téléphone.
    column: &'static str,
    /// Toutes les tâches faites, pas seulement celles des 7 derniers jours.
    all_done: bool,
    all_done_href: String,
    /// Cette page, filtres compris : on y revient après une action.
    here: String,
    /// Espaces où ajouter une tâche ; l'espace actif choisi.
    spaces: Vec<Space>,
    space_id: i64,
}

#[derive(Deserialize)]
pub struct BoardQuery {
    filtre: Option<String>,
    colonne: Option<String>,
    fait: Option<String>,
}

const FILTERS: &[(&str, &str)] = &[
    ("toutes", "Toutes"),
    ("aujourdhui", "Aujourd'hui"),
    ("retard", "En retard"),
    ("avenir", "À venir"),
    ("sansdate", "Sans date"),
];

const COLUMNS: &[(&str, &str)] = &[("todo", "À faire"), ("doing", "En cours"), ("done", "Fait")];

/// « aujourd'hui · 14:00 », et si la date est passée.
fn due_label(due: Option<&str>, at: Option<&str>, today: NaiveDate) -> (String, bool) {
    let Some(day) = due.and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()) else {
        return (String::new(), false);
    };
    let label = match (day - today).num_days() {
        0 => "aujourd'hui".to_string(),
        1 => "demain".to_string(),
        -1 => "hier".to_string(),
        _ => time::date_short(day),
    };
    let label = match at {
        Some(at) => format!("{label} · {at}"),
        None => label,
    };
    (label, day < today)
}

/// `GET /tasks` : le Kanban de l'espace (Perso : tous les espaces).
pub async fn board(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(query): Query<BoardQuery>,
) -> AppResult<Response> {
    if let Some(back) = crate::registry::guard(&ctx, "tasks").await? {
        return Ok(back);
    }
    let filter = FILTERS
        .iter()
        .map(|(k, _)| *k)
        .find(|k| query.filtre.as_deref() == Some(*k))
        .unwrap_or("toutes");
    let column = COLUMNS
        .iter()
        .map(|(k, _)| *k)
        .find(|k| query.colonne.as_deref() == Some(*k))
        .unwrap_or("todo");
    let all_done = query.fait.as_deref() == Some("tout");
    let now = time::now();
    let today = time::paris_date(now);
    let today_iso = today.format("%Y-%m-%d").to_string();
    let done_since = if all_done {
        0
    } else {
        now - DONE_DAYS * 24 * 3600
    };
    let scope = ctx.scope(false);

    let rows = sqlx::query!(
        r#"SELECT t.id AS "id!", t.title, t.space_id, t.done AS "done!: bool", t.doing AS "doing!: bool",
                  t.due_date, t.due_time, t.priority, t.done_at,
                  (SELECT count(*) FROM task_items i WHERE i.task_id = t.id) AS "items!: i64",
                  (SELECT count(*) FROM task_items i WHERE i.task_id = t.id AND i.done = 1) AS "items_done!: i64"
           FROM tasks t
           WHERE t.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
             AND (?2 IS NULL AND t.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR t.space_id = ?2)
             AND (t.done = 0 OR COALESCE(t.done_at, 0) >= ?3)
             AND (?4 = 'toutes'
                  OR (?4 = 'aujourdhui' AND t.due_date = ?5)
                  OR (?4 = 'retard' AND t.due_date < ?5)
                  OR (?4 = 'avenir' AND t.due_date > ?5)
                  OR (?4 = 'sansdate' AND t.due_date IS NULL))
           ORDER BY CASE t.priority WHEN 'high' THEN 0 WHEN 'normal' THEN 1 ELSE 2 END,
                    t.due_date IS NULL, t.due_date, t.due_time IS NULL, t.due_time, t.created_at"#,
        ctx.user.id,
        scope,
        done_since,
        filter,
        today_iso
    )
    .fetch_all(&state.db)
    .await?;

    let mut columns: Vec<Column> = COLUMNS
        .iter()
        .map(|(key, label)| Column {
            key,
            label,
            cards: Vec::new(),
        })
        .collect();
    let mut done_at: Vec<(i64, Card)> = Vec::new();
    for row in rows {
        let status = status_of(row.done, row.doing);
        let (due, past) = due_label(row.due_date.as_deref(), row.due_time.as_deref(), today);
        let card = Card {
            id: row.id,
            title: row.title,
            tag: ctx.tag_of(row.space_id),
            due,
            late: past && !row.done,
            priority: row.priority,
            items: if row.items > 0 {
                format!("{}/{}", row.items_done, row.items)
            } else {
                String::new()
            },
            status,
        };
        match status {
            "done" => done_at.push((row.done_at.unwrap_or(0), card)),
            "doing" => columns[1].cards.push(card),
            _ => columns[0].cards.push(card),
        }
    }
    // Fait : les plus récentes d'abord.
    done_at.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    columns[2].cards = done_at.into_iter().map(|(_, card)| card).collect();

    let base = format!("/e/{}/tasks", ctx.active.slug);
    let link = |filter: &str, column: &str| {
        let mut href = format!("{base}?filtre={filter}&colonne={column}");
        if all_done {
            href.push_str("&fait=tout");
        }
        href
    };
    let filters = FILTERS
        .iter()
        .map(|(key, label)| FilterLink {
            label,
            href: link(key, column),
            active: *key == filter,
        })
        .collect();
    let tabs = columns
        .iter()
        .map(|c| Tab {
            key: c.key,
            label: c.label,
            count: c.cards.len(),
            href: link(filter, c.key),
            active: c.key == column,
        })
        .collect();
    let all_done_href = format!("{base}?filtre={filter}&colonne=done&fait=tout");
    let shell = ctx.shell("tasks").await?;
    let here = shell.path.clone();
    Ok(web::html(BoardPage {
        shell,
        columns,
        filters,
        tabs,
        column,
        all_done,
        all_done_href,
        here,
        spaces: ctx.spaces.clone(),
        space_id: ctx.active.id,
    }))
}

#[derive(Deserialize)]
pub struct StatusForm {
    status: String,
    next: Option<String>,
}

/// `POST /tasks/{id}/status` : change la colonne (le glisser, le menu
/// « Déplacer vers… »).
pub async fn move_to(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<StatusForm>,
) -> AppResult<Response> {
    let status = parse_status(&form.status).map_err(AppError::BadRequest)?;
    if !set_status(&state.db, ctx.user.id, id, status).await? {
        return Err(AppError::NotFound);
    }
    Ok(see_other(local_path(form.next.as_deref())))
}

#[derive(Deserialize)]
pub struct QuickForm {
    title: String,
    space_id: i64,
    #[serde(default)]
    due_date: String,
    next: Option<String>,
}

/// `POST /tasks/quick` : ajout rapide en haut d'À faire.
pub async fn quick_add(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<QuickForm>,
) -> AppResult<Response> {
    let space = ctx.space_by_id(form.space_id).ok_or(AppError::NotFound)?;
    let title: String = form.title.trim().chars().take(TITLE_MAX).collect();
    let due = parse_day(&form.due_date).map_err(AppError::BadRequest)?;
    if !title.is_empty() {
        let due = due.map(|d| d.format("%Y-%m-%d").to_string());
        let now = time::now();
        sqlx::query!(
            "INSERT INTO tasks (user_id, space_id, title, due_date, created_at) VALUES (?, ?, ?, ?, ?)",
            ctx.user.id,
            space.id,
            title,
            due,
            now
        )
        .execute(&state.db)
        .await?;
    }
    Ok(see_other(local_path(form.next.as_deref())))
}

// ------------------------------------------------------------------ Détail

pub struct Item {
    pub id: i64,
    pub title: String,
    pub done: bool,
}

#[derive(Template)]
#[template(path = "tasks/detail.html")]
struct DetailPage {
    shell: Shell,
    id: i64,
    /// Saisie refusée : le message, au-dessus du formulaire.
    error: Option<String>,
    title: String,
    space_id: i64,
    due_date: String,
    due_time: String,
    priority: String,
    note: String,
    status: String,
    items: Vec<Item>,
    items_done: usize,
    items_max: usize,
    spaces: Vec<Space>,
    /// Le Kanban de l'espace de l'onglet.
    back: String,
    created: String,
}

/// La tâche si le compte y a accès.
async fn task_of(db: &SqlitePool, user: i64, id: i64) -> AppResult<TaskRow> {
    sqlx::query_as!(
        TaskRow,
        r#"SELECT id AS "id!", title, space_id, due_date, due_time, priority, note,
                  done AS "done!: bool", doing AS "doing!: bool", created_at
           FROM tasks
           WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)"#,
        id,
        user
    )
    .fetch_optional(db)
    .await?
    .ok_or(AppError::NotFound)
}

struct TaskRow {
    id: i64,
    title: String,
    space_id: i64,
    due_date: Option<String>,
    due_time: Option<String>,
    priority: String,
    note: String,
    done: bool,
    doing: bool,
    created_at: i64,
}

pub async fn items_of(db: &SqlitePool, task: i64) -> sqlx::Result<Vec<Item>> {
    Ok(sqlx::query!(
        r#"SELECT id AS "id!", title, done AS "done!: bool" FROM task_items
           WHERE task_id = ? ORDER BY position, id"#,
        task
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|i| Item {
        id: i.id,
        title: i.title,
        done: i.done,
    })
    .collect())
}

fn detail_url(id: i64) -> String {
    format!("/tasks/{id}")
}

/// Ce que montre le formulaire du détail : la tâche enregistrée, ou la
/// saisie refusée.
struct Values {
    title: String,
    space_id: i64,
    due_date: String,
    due_time: String,
    priority: String,
    note: String,
    status: String,
}

async fn render_detail(
    ctx: &Ctx,
    db: &SqlitePool,
    task: &TaskRow,
    values: Values,
    error: Option<String>,
) -> AppResult<Response> {
    let items = items_of(db, task.id).await?;
    Ok(web::html(DetailPage {
        id: task.id,
        error,
        title: values.title,
        space_id: values.space_id,
        due_date: values.due_date,
        due_time: values.due_time,
        priority: values.priority,
        note: values.note,
        status: values.status,
        items_done: items.iter().filter(|i| i.done).count(),
        items,
        items_max: ITEMS_MAX as usize,
        spaces: ctx.spaces.clone(),
        back: format!("/e/{}/tasks", ctx.active.slug),
        created: time::ago(task.created_at, time::now()),
        shell: ctx.shell("tasks").await?,
    }))
}

/// `GET /tasks/{id}`
pub async fn detail(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let task = task_of(&state.db, ctx.user.id, id).await?;
    let values = Values {
        title: task.title.clone(),
        space_id: task.space_id,
        due_date: task.due_date.clone().unwrap_or_default(),
        due_time: task.due_time.clone().unwrap_or_default(),
        priority: task.priority.clone(),
        note: task.note.clone(),
        status: status_of(task.done, task.doing).to_string(),
    };
    render_detail(&ctx, &state.db, &task, values, None).await
}

#[derive(Deserialize)]
pub struct SaveForm {
    title: String,
    space_id: i64,
    #[serde(default)]
    due_date: String,
    #[serde(default)]
    due_time: String,
    priority: String,
    #[serde(default)]
    note: String,
    status: String,
}

/// Une saisie à enregistrer : titre, jour, heure ; sinon le message.
fn check(form: &SaveForm) -> Result<(String, Option<String>, Option<String>), String> {
    let title: String = form.title.trim().chars().take(TITLE_MAX).collect();
    if title.is_empty() {
        return Err("Donne un titre à la tâche.".into());
    }
    let due = parse_day(&form.due_date)?;
    let at = parse_time(&form.due_time)?;
    if at.is_some() && due.is_none() {
        return Err("Une heure demande un jour : choisis le jour, ou retire l'heure.".into());
    }
    Ok((title, due.map(|d| d.format("%Y-%m-%d").to_string()), at))
}

/// `POST /tasks/{id}` : enregistre le détail. Une saisie qui ne va pas : la
/// page revient avec le message et la saisie, rien ne change ; une valeur
/// inconnue (formulaire trafiqué) : 400.
pub async fn save(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<SaveForm>,
) -> AppResult<Response> {
    let task = task_of(&state.db, ctx.user.id, id).await?;
    let priority = parse_priority(&form.priority).map_err(AppError::BadRequest)?;
    let status = parse_status(&form.status).map_err(AppError::BadRequest)?;
    let space = ctx.space_by_id(form.space_id).ok_or(AppError::NotFound)?.id;
    let (title, due, at) = match check(&form) {
        Ok(values) => values,
        Err(message) => {
            let values = Values {
                title: form.title,
                space_id: space,
                due_date: form.due_date,
                due_time: form.due_time,
                priority: priority.into(),
                note: form.note,
                status: status.into(),
            };
            return render_detail(&ctx, &state.db, &task, values, Some(message)).await;
        }
    };
    let note: String = form.note.trim().chars().take(NOTE_MAX).collect();
    sqlx::query!(
        "UPDATE tasks SET title = ?, due_date = ?, due_time = ?, priority = ?, note = ? WHERE id = ?",
        title,
        due,
        at,
        priority,
        note,
        id
    )
    .execute(&state.db)
    .await?;
    set_status(&state.db, ctx.user.id, id, status).await?;
    if space != task.space_id {
        crate::dashboard::move_task_to(&state.db, ctx.user.id, id, space).await?;
    }
    ctx.flash_ok("Tâche enregistrée").await?;
    Ok(see_other(&detail_url(id)))
}

/// `POST /tasks/{id}/delete` : depuis la page de la tâche, retour au Kanban.
pub async fn delete(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    if !crate::dashboard::remove_task(&state.db, ctx.user.id, id).await? {
        return Err(AppError::NotFound);
    }
    ctx.flash_ok("Tâche supprimée").await?;
    Ok(see_other("/tasks"))
}

#[derive(Deserialize)]
pub struct ItemForm {
    title: String,
}

/// `POST /tasks/{id}/items` : ajoute une sous-tâche.
pub async fn add_item(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<ItemForm>,
) -> AppResult<Response> {
    task_of(&state.db, ctx.user.id, id).await?;
    let title: String = form.title.trim().chars().take(ITEM_MAX).collect();
    if !title.is_empty() {
        let count = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!: i64" FROM task_items WHERE task_id = ?"#,
            id
        )
        .fetch_one(&state.db)
        .await?;
        if count >= ITEMS_MAX {
            ctx.flash_error(format!("{ITEMS_MAX} sous-tâches au plus."))
                .await?;
        } else {
            sqlx::query!(
                "INSERT INTO task_items (task_id, title, position) VALUES (?, ?, ?)",
                id,
                title,
                count
            )
            .execute(&state.db)
            .await?;
        }
    }
    Ok(see_other(&detail_url(id)))
}

/// `POST /tasks/{id}/items/{item}/toggle`
pub async fn toggle_item(
    ctx: Ctx,
    State(state): State<AppState>,
    Path((id, item)): Path<(i64, i64)>,
) -> AppResult<Response> {
    task_of(&state.db, ctx.user.id, id).await?;
    let changed = sqlx::query!(
        "UPDATE task_items SET done = NOT done WHERE id = ? AND task_id = ?",
        item,
        id
    )
    .execute(&state.db)
    .await?
    .rows_affected();
    if changed == 0 {
        return Err(AppError::NotFound);
    }
    Ok(see_other(&detail_url(id)))
}

/// `POST /tasks/{id}/items/{item}/delete`
pub async fn delete_item(
    ctx: Ctx,
    State(state): State<AppState>,
    Path((id, item)): Path<(i64, i64)>,
) -> AppResult<Response> {
    task_of(&state.db, ctx.user.id, id).await?;
    let changed = sqlx::query!(
        "DELETE FROM task_items WHERE id = ? AND task_id = ?",
        item,
        id
    )
    .execute(&state.db)
    .await?
    .rows_affected();
    if changed == 0 {
        return Err(AppError::NotFound);
    }
    Ok(see_other(&detail_url(id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saisies() {
        assert_eq!(parse_time(""), Ok(None));
        assert_eq!(parse_time("9:05"), Ok(Some("09:05".into())));
        assert_eq!(parse_time("14:00"), Ok(Some("14:00".into())));
        assert!(parse_time("25:00").is_err());
        assert!(parse_time("midi").is_err());
        assert_eq!(parse_priority("high"), Ok("high"));
        assert!(parse_priority("urgente").is_err());
        assert_eq!(parse_status("doing"), Ok("doing"));
        assert!(parse_status("bloquee").is_err());
        assert_eq!(status_of(true, true), "done");
    }

    #[test]
    fn echeances() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        assert_eq!(due_label(None, None, today), (String::new(), false));
        assert_eq!(
            due_label(Some("2026-12-04"), Some("14:00"), today),
            ("aujourd'hui · 14:00".into(), false)
        );
        assert_eq!(
            due_label(Some("2026-12-05"), None, today),
            ("demain".into(), false)
        );
        assert_eq!(
            due_label(Some("2026-12-03"), None, today),
            ("hier".into(), true)
        );
        let (label, late) = due_label(Some("2026-12-09"), None, today);
        assert_eq!((label.as_str(), late), ("mer. 9 déc.", false));
    }
}
