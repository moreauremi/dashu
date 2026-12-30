//! Page Tâches (SPEC, « Tâches avancées et rappels », lot 2) : un Kanban à
//! trois colonnes (À faire, En cours, Fait) et le détail d'une tâche (heure,
//! priorité, note, sous-tâches, répétition : lot 3, voir `repeat`).
//!
//! Les tâches restent celles du widget du dashboard et de la barre de
//! commandes : cocher ici vaut cocher là-bas. Une tâche cochée quitte « En
//! cours » ; la colonne Fait montre les sept derniers jours. Dans le groupe de
//! la classe, chacun a sa coche (vues `taches_vues`, `etapes_vues`). Toutes les
//! écritures passent par `space_access` : une tâche d'un espace qu'on ne
//! voit pas répond 404.

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::Response;
use chrono::NaiveDate;
use serde::Deserialize;
use sqlx::{SqliteConnection, SqliteExecutor, SqlitePool};

use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::spaces::{Space, SpaceTag};
use crate::time;
use crate::verrou::{self, Sorte};
use crate::web::{self, AppError, AppResult, local_path, see_other};

pub mod repeat;

/// Priorités, de la plus basse à la plus haute.
pub const PRIORITIES: &[&str] = &["low", "normal", "high"];
/// Colonnes du Kanban (statuts d'une tâche).
pub const STATUSES: &[&str] = &["todo", "doing", "done"];
pub(crate) const TITLE_MAX: usize = 200;
/// Longueur d'une note de tâche, en caractères.
pub const NOTE_MAX: usize = 4000;
pub(crate) const ITEM_MAX: usize = 200;
/// Sous-tâches au plus, par tâche.
pub(crate) const ITEMS_MAX: i64 = 50;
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
/// n'est pas accessible.
///
/// Toutes les coches passent par ici (Kanban, détail, widget, barre de
/// commandes, API, connecteur) : une tâche récurrente qu'on coche crée la
/// suivante, et la retire si on la décoche (voir `repeat`).
pub async fn set_status(db: &SqlitePool, user: i64, id: i64, status: &str) -> AppResult<bool> {
    let (done, doing) = match status {
        "todo" => (false, false),
        "doing" => (false, true),
        "done" => (true, false),
        _ => return Err(AppError::BadRequest("Statut inconnu.".into())),
    };
    // Une seule transaction, verrou d'écriture pris d'entrée : deux membres qui
    // cochent et décochent ensemble passent l'un après l'autre.
    let mut tx = crate::files::quota::begin(db).await?;
    let Some(was_done) = done_of(&mut *tx, user, id).await? else {
        return Ok(false);
    };
    let now = time::now();
    if a_chacun(&mut *tx, id).await? {
        sqlx::query!(
            "INSERT INTO coches (task_id, user_id, etat, done_at)
             VALUES (?1, ?2, ?3, CASE WHEN ?3 = 'done' THEN ?4 END)
             ON CONFLICT (task_id, user_id) DO UPDATE SET etat = excluded.etat,
                 done_at = CASE WHEN excluded.etat = 'done' THEN COALESCE(coches.done_at, excluded.done_at) END",
            id,
            user,
            status,
            now
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        return Ok(true);
    }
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
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if changed == 0 {
        return Ok(false);
    }
    if done && !was_done {
        repeat::spawn_next(&mut tx, id).await?;
    } else if !done && was_done {
        repeat::drop_next(&mut tx, id).await?;
    }
    tx.commit().await?;
    Ok(true)
}

/// Si la tâche est cochée ; `None` si le compte n'y a pas accès.
pub async fn done_of(db: impl SqliteExecutor<'_>, user: i64, id: i64) -> AppResult<Option<bool>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT done AS "done!: bool" FROM taches_vues WHERE id = ? AND lecteur = ?"#,
        id,
        user
    )
    .fetch_optional(db)
    .await?)
}

/// Chacun a sa coche sur cette tâche : celle du groupe de la classe, sans
/// répétition (voir la migration 0101).
pub(crate) async fn a_chacun(db: impl SqliteExecutor<'_>, id: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM taches_a_chacun WHERE id = ?) AS "oui!: bool""#,
        id
    )
    .fetch_one(db)
    .await
}

/// Change l'espace d'une tâche (déjà permis) : l'état que voit la personne qui
/// la déplace la suit, quand la tâche entre dans le groupe de la classe ou en sort.
pub(crate) async fn changer_d_espace(
    tx: &mut SqliteConnection,
    user: i64,
    id: i64,
    vers: i64,
) -> sqlx::Result<()> {
    let avant = a_chacun(&mut *tx, id).await?;
    if avant {
        // Elle en sort : son état devient celui de la tâche.
        sqlx::query!(
            "UPDATE tasks SET (done, doing, done_at) =
                 (SELECT v.done, v.doing, v.done_at FROM taches_vues v WHERE v.id = tasks.id AND v.lecteur = ?1)
              WHERE id = ?2",
            user,
            id
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "UPDATE task_items SET done =
                 (SELECT v.done FROM etapes_vues v WHERE v.id = task_items.id AND v.lecteur = ?1)
              WHERE task_id = ?2",
            user,
            id
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!("DELETE FROM coches WHERE task_id = ?", id)
            .execute(&mut *tx)
            .await?;
        sqlx::query!(
            "DELETE FROM coches_etapes WHERE item_id IN (SELECT id FROM task_items WHERE task_id = ?)",
            id
        )
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query!("UPDATE tasks SET space_id = ? WHERE id = ?", vers, id)
        .execute(&mut *tx)
        .await?;
    if a_chacun(&mut *tx, id).await? {
        // Elle y entre : son état devient sa coche, les autres partent de zéro.
        sqlx::query!(
            "INSERT INTO coches (task_id, user_id, etat, done_at)
             SELECT id, ?1, CASE WHEN done THEN 'done' ELSE 'doing' END, done_at
               FROM tasks WHERE id = ?2 AND (done OR doing)",
            user,
            id
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "INSERT INTO coches_etapes (item_id, user_id, done)
             SELECT id, ?1, 1 FROM task_items WHERE task_id = ?2 AND done",
            user,
            id
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "UPDATE tasks SET done = 0, doing = 0, done_at = NULL WHERE id = ?",
            id
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!("UPDATE task_items SET done = 0 WHERE task_id = ?", id)
            .execute(&mut *tx)
            .await?;
    }
    Ok(())
}

/// Coche une sous-tâche, ou l'inverse sans précision (`None`). La tâche a déjà
/// été lue par ce compte. Rend `false` si la sous-tâche n'existe pas.
pub(crate) async fn cocher_etape(
    db: &SqlitePool,
    user: i64,
    id: i64,
    item: i64,
    done: Option<bool>,
) -> sqlx::Result<bool> {
    let changed = if a_chacun(db, id).await? {
        sqlx::query!(
            "INSERT INTO coches_etapes (item_id, user_id, done)
             SELECT id, lecteur, COALESCE(?1, NOT done) FROM etapes_vues
              WHERE id = ?2 AND task_id = ?3 AND lecteur = ?4
             ON CONFLICT (item_id, user_id) DO UPDATE SET done = excluded.done",
            done,
            item,
            id,
            user
        )
        .execute(db)
        .await?
    } else {
        sqlx::query!(
            "UPDATE task_items SET done = COALESCE(?1, NOT done) WHERE id = ?2 AND task_id = ?3",
            done,
            item,
            id
        )
        .execute(db)
        .await?
    };
    Ok(changed.rows_affected() > 0)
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
    pub today: bool,
    pub priority: String,
    /// « 2/5 » : sous-tâches faites sur le total ; vide sans sous-tâche.
    pub items: String,
    pub status: &'static str,
    /// « chaque jour », « lun., jeu. » ; vide si la tâche ne se répète pas.
    pub repeat: String,
    /// Sous-tâches faites et total, pour la mini-barre du téléphone.
    pub items_done: i64,
    pub items_total: i64,
    /// Rang de l'échéance (voir [`section_of`]) des tâches À faire et En cours : le téléphone range les
    /// cartes par section avec `order` (l'ordre du HTML, celui du bureau, ne change pas). `None` : Fait.
    pub section: Option<usize>,
}

/// Sections d'échéance du téléphone : « En retard », « Cette semaine », « Plus tard » (sans date comprise).
const SECTIONS: [&str; 3] = ["En retard", "Cette semaine", "Plus tard"];

/// Rang de la section d'une tâche : en retard (avant aujourd'hui), les 7 jours qui viennent, le reste.
fn section_of(due: Option<NaiveDate>, today: NaiveDate) -> usize {
    match due {
        Some(day) if day < today => 0,
        Some(day) if (day - today).num_days() < 7 => 1,
        _ => 2,
    }
}

pub struct Column {
    pub key: &'static str,
    pub label: &'static str,
    pub cards: Vec<Card>,
    /// Sections qui ont au moins une carte (rang, titre) : les titres du téléphone.
    pub sections: Vec<(usize, &'static str)>,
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
    /// Des tâches faites plus vieilles que la colonne : le lien pour les voir.
    plus_anciennes: bool,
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
pub(crate) fn due_label(due: Option<&str>, at: Option<&str>, today: NaiveDate) -> (String, bool) {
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
        r#"SELECT t.id AS "id!", t.title AS "title!", t.space_id AS "space_id!", t.done AS "done!: bool", t.doing AS "doing!: bool",
                  t.due_date, t.due_time, t.priority AS "priority!", t.done_at AS "done_at?: i64", t.repeat,
                  (SELECT count(*) FROM task_items i WHERE i.task_id = t.id) AS "items!: i64",
                  (SELECT count(*) FROM etapes_vues i WHERE i.task_id = t.id AND i.lecteur = t.lecteur AND i.done = 1) AS "items_done!: i64"
           FROM taches_vues t
           WHERE t.lecteur = ?1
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

    let plus_anciennes: bool = !all_done
        && sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM taches_vues t
                WHERE t.lecteur = ?1 AND t.done = 1 AND COALESCE(t.done_at, 0) < ?3
                  AND (?2 IS NULL AND t.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL) OR t.space_id = ?2)) AS "oui!: bool""#,
            ctx.user.id,
            scope,
            done_since
        )
        .fetch_one(&state.db)
        .await?;

    let mut columns: Vec<Column> = COLUMNS
        .iter()
        .map(|(key, label)| Column {
            key,
            label,
            cards: Vec::new(),
            sections: Vec::new(),
        })
        .collect();
    let mut done_at: Vec<(i64, Card)> = Vec::new();
    for row in rows {
        let due_day = row
            .due_date
            .as_deref()
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
        let status = status_of(row.done, row.doing);
        let (due, past) = due_label(row.due_date.as_deref(), row.due_time.as_deref(), today);
        let card = Card {
            id: row.id,
            title: row.title,
            tag: ctx.tag_of(row.space_id),
            due,
            late: past && !row.done,
            today: due_day == Some(today) && !row.done,
            priority: row.priority,
            items: if row.items > 0 {
                format!("{}/{}", row.items_done, row.items)
            } else {
                String::new()
            },
            status,
            repeat: row
                .repeat
                .as_deref()
                .and_then(repeat::Rule::parse)
                .map(|r| r.label())
                .unwrap_or_default(),
            items_done: row.items_done,
            items_total: row.items,
            section: (status != "done").then(|| section_of(due_day, today)),
        };
        match status {
            "done" => done_at.push((row.done_at.unwrap_or(0), card)),
            "doing" => columns[1].cards.push(card),
            _ => columns[0].cards.push(card),
        }
    }
    // Titres des sections d'échéance du téléphone (À faire, En cours).
    for column in &mut columns[..2] {
        column.sections = SECTIONS
            .iter()
            .enumerate()
            .filter(|(rank, _)| column.cards.iter().any(|c| c.section == Some(*rank)))
            .map(|(rank, title)| (rank, *title))
            .collect();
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
        plus_anciennes,
        here,
        spaces: ctx.spaces.clone(),
        space_id: ctx.active.id,
    }))
}

#[derive(Deserialize)]
pub struct StatusForm {
    status: Option<String>,
    next: Option<String>,
}

/// La colonne dans l'adresse : l'« Annuler » d'un message n'a pas de champ.
#[derive(Deserialize)]
pub struct Vers {
    vers: Option<String>,
}

/// `POST /tasks/{id}/status` : change la colonne (le glisser, le menu
/// « Déplacer vers… »).
pub async fn move_to(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(Vers { vers }): Query<Vers>,
    axum::Form(form): axum::Form<StatusForm>,
) -> AppResult<Response> {
    let demande = form.status.or(vers).unwrap_or_default();
    let status = parse_status(&demande).map_err(AppError::BadRequest)?;
    let avant = task_of(&state.db, ctx.user.id, id).await?;
    if !set_status(&state.db, ctx.user.id, id, status).await? {
        return Err(AppError::NotFound);
    }
    if status == "done"
        && !avant.done
        && let Some(texte) = fait_pour_le_groupe(&ctx, &state.db, id, avant.space_id).await?
    {
        let retour = format!(
            "/tasks/{id}/status?vers={}",
            status_of(avant.done, avant.doing)
        );
        ctx.flash_annuler(texte, retour, local_path(form.next.as_deref()))
            .await?;
    }
    Ok(see_other(local_path(form.next.as_deref())))
}

/// Ce qu'on dit après une coche commune ; `None` si elle ne regarde que soi.
pub(crate) async fn fait_pour_le_groupe(
    ctx: &Ctx,
    db: &SqlitePool,
    id: i64,
    espace: i64,
) -> AppResult<Option<String>> {
    match ctx.space_by_id(espace).filter(|s| s.partage()) {
        Some(space) if !a_chacun(db, id).await? => Ok(Some(format!(
            "Fait pour tout le groupe « {} ».",
            space.name
        ))),
        _ => Ok(None),
    }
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
        // Sans date choisie, celle que dit le titre.
        let due =
            due.or_else(|| crate::commands::jour_final(&title, time::paris_date(time::now())));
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
    /// Faux : la tâche est à un autre membre de l'espace.
    supprimable: bool,
    /// Le Minuteur est allumé et affiché dans cet espace : le lien « Lancer une séance ».
    minuteur: bool,
    /// Saisie refusée : le message, et le champ en cause (vide sans erreur).
    error: Option<String>,
    champ: &'static str,
    title: String,
    space_id: i64,
    due_date: String,
    due_time: String,
    priority: String,
    note: String,
    status: String,
    /// Répétition : vide, `daily`, `weekdays`, `weekly`, `monthly`.
    repeat: String,
    /// Les sept cases de « chaque semaine » : (numéro ISO, nom court, cochée).
    days: Vec<(u32, &'static str, bool)>,
    /// « Chaque mois » : le jour rangé, s'il y en a un.
    month_day: Option<u32>,
    /// Ce que vaut la coche dans un espace partagé ; vide dans un espace à soi.
    coche: &'static str,
    items: Vec<Item>,
    items_done: usize,
    items_max: usize,
    spaces: Vec<Space>,
    /// Le Kanban de l'espace de l'onglet.
    back: String,
    created: String,
}

/// La tâche si le compte y a accès.
pub(crate) async fn task_of(db: &SqlitePool, user: i64, id: i64) -> AppResult<TaskRow> {
    sqlx::query_as!(
        TaskRow,
        r#"SELECT id AS "id!", title AS "title!", space_id AS "space_id!", due_date, due_time,
                  priority AS "priority!", note AS "note!", repeat,
                  done AS "done!: bool", doing AS "doing!: bool", created_at AS "created_at!"
           FROM taches_vues WHERE id = ? AND lecteur = ?"#,
        id,
        user
    )
    .fetch_optional(db)
    .await?
    .ok_or(AppError::NotFound)
}

pub(crate) struct TaskRow {
    id: i64,
    pub(crate) title: String,
    pub(crate) space_id: i64,
    pub(crate) due_date: Option<String>,
    pub(crate) due_time: Option<String>,
    priority: String,
    note: String,
    repeat: Option<String>,
    pub(crate) done: bool,
    doing: bool,
    created_at: i64,
}

pub async fn items_of(db: &SqlitePool, user: i64, task: i64) -> sqlx::Result<Vec<Item>> {
    Ok(sqlx::query!(
        r#"SELECT id AS "id!", title AS "title!", done AS "done!: bool" FROM etapes_vues
           WHERE task_id = ? AND lecteur = ? ORDER BY position, id"#,
        task,
        user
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
    repeat: String,
    repeat_days: Vec<u32>,
}

/// Une règle rangée en ce que montre le formulaire : le choix, les jours de
/// la semaine.
fn repeat_parts(stored: Option<&str>) -> (String, Vec<u32>) {
    match stored.and_then(repeat::Rule::parse) {
        None => (String::new(), Vec::new()),
        Some(repeat::Rule::Daily) => ("daily".into(), Vec::new()),
        Some(repeat::Rule::Weekdays) => ("weekdays".into(), Vec::new()),
        Some(repeat::Rule::Weekly(days)) => ("weekly".into(), days),
        Some(repeat::Rule::Monthly(_)) => ("monthly".into(), Vec::new()),
    }
}

async fn render_detail(
    ctx: &Ctx,
    db: &SqlitePool,
    task: &TaskRow,
    values: Values,
    refus: Option<(&'static str, String)>,
) -> AppResult<Response> {
    let items = items_of(db, ctx.user.id, task.id).await?;
    let gardes = verrou::aux_autres(db, ctx.user.id, Sorte::Tache, &[task.id]).await?;
    let (champ, error) = refus.unzip();
    Ok(web::html(DetailPage {
        id: task.id,
        supprimable: gardes.is_empty(),
        error,
        champ: champ.unwrap_or_default(),
        title: values.title,
        space_id: values.space_id,
        due_date: values.due_date,
        due_time: values.due_time,
        priority: values.priority,
        note: values.note,
        status: values.status,
        repeat: values.repeat,
        days: (1..=7)
            .map(|n| {
                let day = chrono::Weekday::try_from(n as u8 - 1).unwrap_or(chrono::Weekday::Mon);
                (n, time::weekday_short(day), values.repeat_days.contains(&n))
            })
            .collect(),
        month_day: match task.repeat.as_deref().and_then(repeat::Rule::parse) {
            Some(repeat::Rule::Monthly(day)) => Some(day),
            _ => None,
        },
        coche: if a_chacun(db, task.id).await? {
            "Ta coche ne compte que pour toi : chacun a la sienne."
        } else if ctx.space_by_id(task.space_id).is_some_and(|s| s.partage()) {
            "Une seule coche pour tout le groupe."
        } else {
            ""
        },
        items_done: items.iter().filter(|i| i.done).count(),
        items,
        items_max: ITEMS_MAX as usize,
        spaces: ctx.spaces.clone(),
        back: format!("/e/{}/tasks", ctx.active.slug),
        minuteur: ctx.tools.is_shown("minuteur"),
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
        repeat: String::new(),
        repeat_days: Vec::new(),
    };
    let (kind, days) = repeat_parts(task.repeat.as_deref());
    let values = Values {
        repeat: kind,
        repeat_days: days,
        ..values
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
    /// Vide, `daily`, `weekdays`, `weekly` (avec les cases `d1` à `d7`), `monthly`.
    #[serde(default)]
    repeat: String,
    d1: Option<String>,
    d2: Option<String>,
    d3: Option<String>,
    d4: Option<String>,
    d5: Option<String>,
    d6: Option<String>,
    d7: Option<String>,
}

impl SaveForm {
    /// Jours cochés pour « chaque semaine » (1 = lundi).
    fn days(&self) -> Vec<u32> {
        [
            &self.d1, &self.d2, &self.d3, &self.d4, &self.d5, &self.d6, &self.d7,
        ]
        .iter()
        .zip(1..)
        .filter(|(on, _)| on.is_some())
        .map(|(_, n)| n)
        .collect()
    }
}

/// Titre, jour et heure d'une saisie valide.
type Saisie = (String, Option<String>, Option<String>);

/// Une saisie à enregistrer ; sinon le champ en cause et le message.
fn check(form: &SaveForm) -> Result<Saisie, (&'static str, String)> {
    // Un texte collé sur plusieurs lignes : le titre n'en a qu'une.
    let title = form.title.trim().lines().collect::<Vec<_>>().join(" ");
    let title: String = title.chars().take(TITLE_MAX).collect();
    if title.is_empty() {
        return Err(("title", "Donne un titre à la tâche.".into()));
    }
    let due = parse_day(&form.due_date).map_err(|m| ("due_date", m))?;
    let at = parse_time(&form.due_time).map_err(|m| ("due_time", m))?;
    if at.is_some() && due.is_none() {
        return Err((
            "due_date",
            "Une heure demande un jour\u{a0}: choisis le jour, ou retire l'heure.".into(),
        ));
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
    verrou::retirer(&state.db, ctx.user.id, Sorte::Tache, id, Some(space)).await?;
    if !["", "daily", "weekdays", "weekly", "monthly"].contains(&form.repeat.as_str()) {
        return Err(AppError::BadRequest("Répétition inconnue.".into()));
    }
    let days = form.days();
    let (title, due, at) = match check(&form) {
        Ok(values) => values,
        Err(refus) => {
            let values = Values {
                title: form.title,
                space_id: space,
                due_date: form.due_date,
                due_time: form.due_time,
                priority: priority.into(),
                note: form.note,
                status: status.into(),
                repeat: form.repeat,
                repeat_days: days,
            };
            return render_detail(&ctx, &state.db, &task, values, Some(refus)).await;
        }
    };
    let note: String = form.note.trim().chars().take(NOTE_MAX).collect();
    // Chaque mois : le jour de l'échéance ; sans échéance, le jour déjà
    // rangé, sinon aujourd'hui. Chaque semaine sans case : le jour de
    // l'échéance (ou d'aujourd'hui).
    let anchor = due
        .as_deref()
        .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
    let kept = match (
        form.repeat.as_str(),
        anchor,
        task.repeat.as_deref().and_then(repeat::Rule::parse),
    ) {
        ("monthly", None, Some(rule @ repeat::Rule::Monthly(_))) => Some(rule),
        _ => None,
    };
    let rule = match kept {
        Some(rule) => Some(rule),
        None => repeat::from_input(
            &form.repeat,
            &days,
            anchor.unwrap_or_else(|| time::paris_date(time::now())),
        )
        .map_err(AppError::BadRequest)?,
    };
    let rule = rule.map(|r| r.store());
    sqlx::query!(
        "UPDATE tasks SET title = ?, due_date = ?, due_time = ?, priority = ?, note = ?, repeat = ? WHERE id = ?",
        title,
        due,
        at,
        priority,
        note,
        rule,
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
    crate::dashboard::remove_task(&state.db, ctx.user.id, id).await?;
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
    if !cocher_etape(&state.db, ctx.user.id, id, item, None).await? {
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
    fn sections_d_echeance() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        let day = |d: u32| NaiveDate::from_ymd_opt(2026, 12, d);
        assert_eq!(section_of(day(20), today), 0);
        assert_eq!(section_of(day(21), today), 1);
        assert_eq!(section_of(day(27), today), 1);
        assert_eq!(section_of(day(28), today), 2);
        assert_eq!(section_of(None, today), 2);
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
