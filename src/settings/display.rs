//! Réglages d'affichage du compte (SPEC, « Réglages en menus », lot 2) :
//! réduire les animations, écran de lancement, largeur et police des notes,
//! correcteur orthographique. Enregistrés sur le compte, ils suivent d'un
//! appareil à l'autre, comme le thème ; l'habillage (`layout.html`) les
//! pose sur `#app`, l'éditeur lit le correcteur sur `#editor`.

use axum::extract::State;
use axum::response::Response;
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::AppState;
use crate::auth::session::Ctx;
use crate::web::{AppError, AppResult, see_other};

/// La page « Personnaliser », où reviennent ses formulaires.
pub const PERSONNALISER: &str = "/settings/apparence";

/// Largeurs du texte des notes.
pub const NOTE_WIDTHS: &[&str] = &["normal", "wide"];
/// Polices des notes : celle de l'app, avec empattement (celle du système),
/// à chasse fixe (IBM Plex Mono, celle de l'app).
pub const NOTE_FONTS: &[&str] = &["sans", "serif", "mono"];

/// Une largeur connue, ou le message du refus.
pub fn parse_width(raw: &str) -> Result<&'static str, String> {
    NOTE_WIDTHS
        .iter()
        .find(|w| **w == raw)
        .copied()
        .ok_or_else(|| format!("Largeur inconnue : {}.", NOTE_WIDTHS.join(", ")))
}

/// Une police connue, ou le message du refus.
pub fn parse_font(raw: &str) -> Result<&'static str, String> {
    NOTE_FONTS
        .iter()
        .find(|f| **f == raw)
        .copied()
        .ok_or_else(|| format!("Police inconnue : {}.", NOTE_FONTS.join(", ")))
}

/// Ce qui change ; `None` : la valeur reste. Sert au formulaire (tout est
/// donné) comme à l'API (seulement les champs envoyés).
#[derive(Default)]
pub struct Changes {
    pub reduce_motion: Option<bool>,
    pub launch_screen: Option<bool>,
    pub note_width: Option<&'static str>,
    pub note_font: Option<&'static str>,
    pub spellcheck: Option<bool>,
}

/// Enregistre les changements, en une requête.
pub async fn store(db: &SqlitePool, user: i64, changes: &Changes) -> AppResult<()> {
    sqlx::query!(
        "UPDATE users SET
            reduce_motion = COALESCE(?, reduce_motion),
            launch_screen = COALESCE(?, launch_screen),
            note_width = COALESCE(?, note_width),
            note_font = COALESCE(?, note_font),
            spellcheck = COALESCE(?, spellcheck)
         WHERE id = ?",
        changes.reduce_motion,
        changes.launch_screen,
        changes.note_width,
        changes.note_font,
        changes.spellcheck,
        user
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Le formulaire « Écran de lancement et notes » (menu Personnaliser). Une case décochée
/// n'est pas envoyée par le navigateur : absente, elle vaut « non ».
#[derive(Deserialize)]
pub struct DisplayForm {
    launch_screen: Option<String>,
    note_width: String,
    note_font: String,
    spellcheck: Option<String>,
}

/// `POST /settings/display`
pub async fn save(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<DisplayForm>,
) -> AppResult<Response> {
    let changes = Changes {
        launch_screen: Some(form.launch_screen.is_some()),
        note_width: Some(parse_width(&form.note_width).map_err(AppError::BadRequest)?),
        note_font: Some(parse_font(&form.note_font).map_err(AppError::BadRequest)?),
        spellcheck: Some(form.spellcheck.is_some()),
        ..Changes::default()
    };
    store(&state.db, ctx.user.id, &changes).await?;
    ctx.flash_ok("Affichage enregistré").await?;
    Ok(see_other(PERSONNALISER))
}

#[derive(Deserialize)]
pub struct AnimationsForm {
    reduce_motion: Option<String>,
}

/// `POST /settings/display/animations` : « Réduire les animations », enregistré au toucher.
pub async fn animations(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<AnimationsForm>,
) -> AppResult<Response> {
    let changes = Changes {
        reduce_motion: Some(form.reduce_motion.is_some()),
        ..Changes::default()
    };
    store(&state.db, ctx.user.id, &changes).await?;
    Ok(see_other(PERSONNALISER))
}

/// `POST /settings/display/origine` : thème Atelier, clair ou sombre selon le
/// système, taille normale, animations du système. Rien d'autre ne change.
pub async fn origine(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    super::palette::store(&state.db, ctx.user.id, &super::palette::PALETTES[0]).await?;
    super::store_theme(&state.db, ctx.user.id, None).await?;
    super::profile::store_size(&state.db, ctx.user.id, None).await?;
    let changes = Changes {
        reduce_motion: Some(false),
        ..Changes::default()
    };
    store(&state.db, ctx.user.id, &changes).await?;
    ctx.flash_ok("Réglages d'origine remis").await?;
    Ok(see_other(PERSONNALISER))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seules_les_valeurs_connues_passent() {
        assert_eq!(parse_width("wide"), Ok("wide"));
        assert_eq!(parse_font("serif"), Ok("serif"));
        assert!(parse_width("immense").is_err());
        assert!(parse_font("comic").is_err());
        assert!(parse_font("").is_err());
    }
}
