//! Agenda et tâches, réglés sur le compte (SPEC, « Réglages en menus »,
//! lot 3) : quand une tâche cochée disparaît, heures de la grille de
//! l'agenda, semaine de 5 ou 7 jours. Lus par le widget des tâches
//! (`dashboard::day_tasks`), la page Agenda et le widget Calendrier
//! (`calendar::Prefs`).

use axum::extract::State;
use axum::response::Response;
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::AppState;
use crate::auth::session::Ctx;
use crate::calendar::view::{DEFAULT_FIRST_HOUR, DEFAULT_LAST_HOUR};
use crate::web::{AppError, AppResult, see_other};

/// Quand une tâche cochée disparaît : tout de suite, à minuit, jamais.
pub const DONE_RULES: &[&str] = &["now", "midnight", "never"];
/// Semaine de l'agenda : automatique, 5 jours, 7 jours.
pub const WEEKS: &[&str] = &["auto", "5", "7"];

const BACK: &str = "/settings/agenda";

fn known(list: &[&'static str], raw: &str, what: &str) -> Result<&'static str, String> {
    list.iter()
        .find(|v| **v == raw)
        .copied()
        .ok_or_else(|| format!("{what} inconnue : {}.", list.join(", ")))
}

pub fn parse_done(raw: &str) -> Result<&'static str, String> {
    known(DONE_RULES, raw, "Règle des tâches cochées")
}

pub fn parse_week(raw: &str) -> Result<&'static str, String> {
    known(WEEKS, raw, "Semaine")
}

/// Heures de la grille : début de 0 à 23 h, fin de 1 à 24 h, `None` pour
/// automatique (8 h et 18 h) ; le début, réglé ou non, avant la fin.
pub fn check_hours(start: Option<u32>, end: Option<u32>) -> Result<(), String> {
    if start.is_some_and(|h| h > 23) {
        return Err("L'heure de début va de 0 à 23 h.".into());
    }
    if end.is_some_and(|h| !(1..=24).contains(&h)) {
        return Err("L'heure de fin va de 1 à 24 h.".into());
    }
    let (first, last) = (
        start.unwrap_or(DEFAULT_FIRST_HOUR),
        end.unwrap_or(DEFAULT_LAST_HOUR),
    );
    if first >= last {
        return Err(format!(
            "La grille doit commencer avant de finir : {first} h puis {last} h."
        ));
    }
    Ok(())
}

/// Ce qui change ; `None` : la valeur reste. Pour les heures,
/// `Some(None)` revient à automatique.
#[derive(Default)]
pub struct Changes {
    pub done_tasks: Option<&'static str>,
    pub week: Option<&'static str>,
    pub start_hour: Option<Option<u32>>,
    pub end_hour: Option<Option<u32>>,
}

/// Enregistre les changements, en une requête. Les heures se vérifient
/// avant (`check_hours`), avec celles qui restent.
pub async fn store(db: &SqlitePool, user: i64, changes: &Changes) -> AppResult<()> {
    let (set_start, start) = match changes.start_hour {
        Some(hour) => (true, hour),
        None => (false, None),
    };
    let (set_end, end) = match changes.end_hour {
        Some(hour) => (true, hour),
        None => (false, None),
    };
    sqlx::query!(
        "UPDATE users SET
            done_tasks = COALESCE(?, done_tasks),
            cal_week = COALESCE(?, cal_week),
            cal_start_hour = CASE WHEN ? THEN ? ELSE cal_start_hour END,
            cal_end_hour = CASE WHEN ? THEN ? ELSE cal_end_hour END
         WHERE id = ?",
        changes.done_tasks,
        changes.week,
        set_start,
        start,
        set_end,
        end,
        user
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Une heure du formulaire : vide pour automatique.
fn hour_field(raw: &str) -> Result<Option<u32>, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    raw.parse::<u32>()
        .map(Some)
        .map_err(|_| "Heure invalide.".to_string())
}

#[derive(Deserialize)]
pub struct AgendaForm {
    done_tasks: String,
    week: String,
    #[serde(default)]
    start_hour: String,
    #[serde(default)]
    end_hour: String,
}

/// `POST /settings/agenda/affichage`. Une valeur inconnue (formulaire
/// trafiqué) : 400 ; des heures qui ne vont pas ensemble : le message, et
/// rien ne change.
pub async fn save(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<AgendaForm>,
) -> AppResult<Response> {
    let done = parse_done(&form.done_tasks).map_err(AppError::BadRequest)?;
    let week = parse_week(&form.week).map_err(AppError::BadRequest)?;
    let start = hour_field(&form.start_hour).map_err(AppError::BadRequest)?;
    let end = hour_field(&form.end_hour).map_err(AppError::BadRequest)?;
    if let Err(message) = check_hours(start, end) {
        ctx.flash_error(message).await?;
        return Ok(see_other(BACK));
    }
    let changes = Changes {
        done_tasks: Some(done),
        week: Some(week),
        start_hour: Some(start),
        end_hour: Some(end),
    };
    store(&state.db, ctx.user.id, &changes).await?;
    ctx.flash_ok("Agenda et tâches enregistrés").await?;
    Ok(see_other(BACK))
}

/// Une heure proposée dans les listes de la carte.
pub struct HourChoice {
    pub value: String,
    pub label: String,
    pub selected: bool,
}

/// Les heures proposées pour le début (0 à 23 h) ou la fin (1 à 24 h), la
/// première ligne étant « Automatique ».
pub fn hour_choices(
    range: std::ops::RangeInclusive<u32>,
    current: Option<u32>,
    auto: u32,
) -> Vec<HourChoice> {
    std::iter::once(HourChoice {
        value: String::new(),
        label: format!("Automatique ({auto} h)"),
        selected: current.is_none(),
    })
    .chain(range.map(|h| HourChoice {
        value: h.to_string(),
        label: format!("{h} h"),
        selected: current == Some(h),
    }))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heures_de_la_grille() {
        assert!(check_hours(None, None).is_ok());
        assert!(check_hours(Some(7), Some(20)).is_ok());
        assert!(check_hours(Some(0), Some(24)).is_ok());
        assert!(check_hours(Some(7), None).is_ok(), "7 h puis 18 h");
        // Début après la fin automatique (18 h), ou égal à la fin.
        assert!(check_hours(Some(19), None).is_err());
        assert!(check_hours(Some(10), Some(10)).is_err());
        assert!(check_hours(Some(24), Some(24)).is_err());
        assert!(check_hours(None, Some(0)).is_err());
        assert!(check_hours(None, Some(25)).is_err());
    }

    #[test]
    fn seules_les_valeurs_connues_passent() {
        assert_eq!(parse_done("never"), Ok("never"));
        assert_eq!(parse_week("5"), Ok("5"));
        assert!(parse_done("demain").is_err());
        assert!(parse_week("6").is_err());
        assert_eq!(hour_field(" "), Ok(None));
        assert_eq!(hour_field("7"), Ok(Some(7)));
        assert!(hour_field("sept").is_err());
    }
}
