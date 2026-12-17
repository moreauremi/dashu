//! Réglages › Données (SPEC, « Réglages en menus », lot 4) : la place prise
//! par chaque espace, et la durée de la corbeille (7, 30 ou 90 jours).
//!
//! Le stockage suit le calcul du plafond (`files::quota::usage`, jauge de
//! Fichiers, `dashu quota`) : les fichiers envoyés par le compte, corbeille
//! comprise, sans Temporaire. Un fichier qu'il a envoyé dans l'espace d'un
//! autre compte compte pour lui, sous le nom de cet espace.

use axum::extract::State;
use axum::response::Response;
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::AppState;
use crate::auth::session::Ctx;
use crate::files::quota::{self, Usage, size_label};
use crate::trash::KEEP_CHOICES;
use crate::web::{AppError, AppResult, see_other};

/// Une ligne du stockage : un espace, la corbeille ou Temporaire.
pub struct StorageRow {
    pub name: String,
    /// Couleur de l'espace ; vide pour la corbeille et Temporaire.
    pub color: String,
    pub files: i64,
    pub size: i64,
    /// « 1,2 Go »
    pub label: String,
}

impl StorageRow {
    /// « 3 fichiers »
    pub fn count_label(&self) -> String {
        match self.files {
            1 => "1 fichier".into(),
            n => format!("{n} fichiers"),
        }
    }
}

pub struct Storage {
    /// Usage et plafond du compte.
    pub usage: Usage,
    /// Les espaces, du plus lourd au plus léger, puis la corbeille.
    pub rows: Vec<StorageRow>,
    /// Temporaire (onglet Outils), hors du total, mais compté dans la place
    /// d'un nouvel envoi (`quota::reserved`).
    pub temporary: StorageRow,
}

/// Le stockage du compte ; `None` si les fichiers ne sont pas activés sur ce
/// serveur (pas de `FILES_DIR`).
pub async fn storage(state: &AppState, user: i64) -> AppResult<Option<Storage>> {
    let Some(files) = &state.config.files else {
        return Ok(None);
    };
    let usage = quota::usage(&state.db, user, files.default_quota_bytes).await?;
    Ok(Some(Storage {
        usage,
        rows: rows(&state.db, user).await?,
        temporary: temporary(&state.db, user).await?,
    }))
}

async fn rows(db: &SqlitePool, user: i64) -> sqlx::Result<Vec<StorageRow>> {
    let groups = sqlx::query!(
        r#"SELECT s.name, s.color,
                  (s.trash_of IS NOT NULL OR s.deleted_at IS NOT NULL) AS "trash!: bool",
                  count(*) AS "files!: i64", coalesce(sum(f.size), 0) AS "size!: i64"
           FROM files f JOIN spaces s ON s.id = f.space_id
           WHERE f.user_id = ? AND f.expires_at IS NULL
           GROUP BY f.space_id"#,
        user
    )
    .fetch_all(db)
    .await?;
    let mut rows = Vec::new();
    let (mut trash_files, mut trash_size) = (0, 0);
    for group in groups {
        if group.trash {
            trash_files += group.files;
            trash_size += group.size;
        } else {
            rows.push(StorageRow {
                label: size_label(group.size),
                name: group.name,
                color: group.color,
                files: group.files,
                size: group.size,
            });
        }
    }
    rows.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
    if trash_files > 0 {
        rows.push(StorageRow {
            name: "Corbeille".into(),
            color: String::new(),
            files: trash_files,
            size: trash_size,
            label: size_label(trash_size),
        });
    }
    Ok(rows)
}

async fn temporary(db: &SqlitePool, user: i64) -> sqlx::Result<StorageRow> {
    let row = sqlx::query!(
        r#"SELECT count(*) AS "files!: i64", coalesce(sum(size), 0) AS "size!: i64"
           FROM files WHERE user_id = ? AND expires_at IS NOT NULL"#,
        user
    )
    .fetch_one(db)
    .await?;
    Ok(StorageRow {
        name: "Temporaire".into(),
        color: String::new(),
        files: row.files,
        size: row.size,
        label: size_label(row.size),
    })
}

/// Une durée de corbeille connue, ou le message du refus.
pub fn parse_days(raw: i64) -> Result<i64, String> {
    if KEEP_CHOICES.contains(&raw) {
        Ok(raw)
    } else {
        Err(format!(
            "Durée inconnue : {} jours.",
            KEEP_CHOICES
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        ))
    }
}

/// Enregistre la durée de la corbeille du compte.
pub async fn store_days(db: &SqlitePool, user: i64, days: i64) -> AppResult<()> {
    sqlx::query!("UPDATE users SET trash_days = ? WHERE id = ?", days, user)
        .execute(db)
        .await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct TrashForm {
    days: String,
}

/// `POST /settings/donnees/corbeille`. Une durée plus courte s'applique à ce
/// qui est déjà dans la corbeille : ce qui la dépasse part à la purge
/// suivante (au plus une heure).
pub async fn save_trash(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<TrashForm>,
) -> AppResult<Response> {
    let days = form
        .days
        .trim()
        .parse::<i64>()
        .map_err(|_| AppError::BadRequest("Durée invalide.".into()))
        .and_then(|d| parse_days(d).map_err(AppError::BadRequest))?;
    store_days(&state.db, ctx.user.id, days).await?;
    ctx.flash_ok(format!("Corbeille : {days} jours")).await?;
    Ok(see_other("/settings/donnees"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seules_les_durees_connues_passent() {
        for days in [7, 30, 90] {
            assert_eq!(parse_days(days), Ok(days));
        }
        for days in [0, 1, 31, 365, -7] {
            assert!(parse_days(days).is_err(), "{days}");
        }
    }
}
