//! Profil et affichage : prénom et nom, nom d'utilisateur, photo de profil, taille de
//! l'interface, barre latérale ancrée ou détachée.
//!
//! La photo est recadrée au carré et réduite dans le navigateur
//! (frontend/js/app.js) avant l'envoi : le serveur ne reçoit qu'une petite
//! image. Il la relit quand même entièrement (limites strictes, contre une
//! image piégée) et la réenregistre en JPEG de 256 px, sans ses métadonnées.

use std::io::Cursor;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{ImageFormat, ImageReader, Limits};
use serde::Deserialize;

use crate::AppState;
use crate::auth::session::Ctx;
use crate::web::{AppError, AppResult, local_path, see_other};

/// Longueur maximale du prénom et du nom.
pub const NAME_MAX_CHARS: usize = 40;

/// Côté de la photo de profil enregistrée, en pixels.
const AVATAR_SIDE: u32 = 256;

/// Retour aux réglages, sur la carte du profil.
const BACK: &str = "/settings/compte";

#[derive(Deserialize)]
pub struct ProfileForm {
    first_name: String,
    last_name: String,
}

/// Nom nettoyé : espaces resserrés, ni caractère de contrôle ni mot interdit.
pub(crate) fn clean(raw: &str) -> Result<String, String> {
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.chars().count() > NAME_MAX_CHARS || name.chars().any(char::is_control) {
        return Err(format!(
            "Le prénom et le nom tiennent en {NAME_MAX_CHARS} caractères."
        ));
    }
    if crate::mots::interdit(&name) {
        return Err(crate::mots::REFUS.into());
    }
    Ok(name)
}

/// Enregistre le prénom et le nom (déjà nettoyés). Aussi pour l'API.
pub(crate) async fn store_names(
    db: &sqlx::SqlitePool,
    user: i64,
    first: &str,
    last: &str,
) -> AppResult<()> {
    sqlx::query!(
        "UPDATE users SET first_name = ?, last_name = ? WHERE id = ?",
        first,
        last,
        user
    )
    .execute(db)
    .await?;
    Ok(())
}

/// `POST /settings/profile` : prénom et nom.
pub async fn save_profile(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<ProfileForm>,
) -> AppResult<Response> {
    let (first, last) = match (clean(&form.first_name), clean(&form.last_name)) {
        (Ok(first), Ok(last)) => (first, last),
        (Err(message), _) | (_, Err(message)) => {
            ctx.flash_error(message).await?;
            return Ok(see_other(BACK));
        }
    };
    store_names(&state.db, ctx.user.id, &first, &last).await?;
    ctx.flash_ok("Profil enregistré").await?;
    Ok(see_other(BACK))
}

#[derive(Deserialize)]
pub struct UsernameForm {
    username: String,
}

/// `POST /settings/profil/nom` : le nom d'utilisateur (voir [`crate::noms`]).
pub async fn save_username(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<UsernameForm>,
) -> AppResult<Response> {
    match crate::noms::choisir(&state.db, ctx.user.id, &form.username).await? {
        Ok(nom) => {
            ctx.flash_ok(format!("Ton nom d'utilisateur est @{nom}"))
                .await?
        }
        Err(message) => ctx.flash_error(message).await?,
    }
    Ok(see_other(BACK))
}

#[derive(Deserialize)]
pub struct FindableForm {
    /// Case cochée : présente ; décochée : absente.
    trouvable: Option<String>,
}

/// `POST /settings/profil/trouvable` : « me trouver par mon nom d'utilisateur ».
pub async fn save_findable(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<FindableForm>,
) -> AppResult<Response> {
    let oui = form.trouvable.is_some();
    crate::noms::regler_trouvable(&state.db, ctx.user.id, oui).await?;
    ctx.flash_ok(if oui {
        "Les personnes de ton école ou de ton cercle peuvent te trouver par ton nom d'utilisateur"
    } else {
        "On ne peut plus te trouver par ton nom d'utilisateur"
    })
    .await?;
    Ok(see_other(BACK))
}

#[derive(Deserialize)]
pub struct CouleurForm {
    pub(crate) color: String,
}

/// `POST /settings/profil/couleur` : « Ta couleur », celle de la pastille et du
/// curseur que voient les autres quand on écrit à plusieurs.
pub async fn save_couleur(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<CouleurForm>,
) -> AppResult<Response> {
    let color = crate::spaces::parse_color(&form.color).map_err(AppError::BadRequest)?;
    sqlx::query("UPDATE users SET avatar_color = ? WHERE id = ?")
        .bind(color)
        .bind(ctx.user.id)
        .execute(&state.db)
        .await?;
    ctx.flash_ok("Couleur enregistrée").await?;
    Ok(see_other(super::display::PERSONNALISER))
}

/// Relit l'image envoyée et la réenregistre en JPEG carré de 256 px.
pub(crate) fn normalize_avatar(bytes: &[u8]) -> Result<Vec<u8>, String> {
    const UNREADABLE: &str = "Cette image n'a pas pu être lue (JPEG, PNG ou WebP).";
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| UNREADABLE.to_string())?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP)
    ) {
        return Err(UNREADABLE.into());
    }
    // Le navigateur envoie 256 px ; au-delà de 2048, ce n'est pas lui.
    let mut limits = Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().map_err(|_| UNREADABLE.to_string())?;
    let square = image.resize_to_fill(AVATAR_SIDE, AVATAR_SIDE, FilterType::Lanczos3);
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 85)
        .encode_image(&square.to_rgb8())
        .map_err(|_| "La photo n'a pas pu être enregistrée.".to_string())?;
    Ok(out)
}

/// Relit l'image reçue et en fait la photo du compte (une image illisible
/// est refusée). Aussi pour l'API.
pub(crate) async fn store_avatar(db: &sqlx::SqlitePool, user: i64, body: Bytes) -> AppResult<()> {
    if body.is_empty() {
        return Err(AppError::BadRequest("Aucune image reçue.".into()));
    }
    let jpeg = tokio::task::spawn_blocking(move || normalize_avatar(&body))
        .await?
        .map_err(AppError::BadRequest)?;
    sqlx::query!(
        "UPDATE users SET avatar = ?, avatar_version = avatar_version + 1 WHERE id = ?",
        jpeg,
        user
    )
    .execute(db)
    .await?;
    Ok(())
}

/// `POST /settings/avatar` : la nouvelle photo, en corps brut (image/jpeg
/// préparée par le navigateur). Répond 204 ; la page se recharge ensuite.
pub async fn upload_avatar(
    ctx: Ctx,
    State(state): State<AppState>,
    body: Bytes,
) -> AppResult<Response> {
    store_avatar(&state.db, ctx.user.id, body).await?;
    ctx.flash_ok("Photo de profil changée").await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// Retire la photo du compte : retour aux initiales. Aussi pour l'API.
pub(crate) async fn remove_avatar(db: &sqlx::SqlitePool, user: i64) -> AppResult<()> {
    sqlx::query!(
        "UPDATE users SET avatar = NULL, avatar_version = avatar_version + 1 WHERE id = ?",
        user
    )
    .execute(db)
    .await?;
    Ok(())
}

/// `POST /settings/avatar/delete` : retour aux initiales.
pub async fn delete_avatar(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    remove_avatar(&state.db, ctx.user.id).await?;
    ctx.flash_ok("Photo de profil retirée").await?;
    Ok(see_other(BACK))
}

/// `GET /profile/avatar?v=3` : la photo de l'utilisateur connecté. L'adresse
/// change avec la photo (`v`) : elle se garde un an dans le navigateur.
pub async fn avatar(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    let jpeg = sqlx::query_scalar!("SELECT avatar FROM users WHERE id = ?", ctx.user.id)
        .fetch_one(&state.db)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (
                header::CACHE_CONTROL,
                "private, max-age=31536000, immutable",
            ),
        ],
        jpeg,
    )
        .into_response())
}

#[derive(Deserialize)]
pub struct SizeForm {
    /// `small` (Normale), `normal` (Grande) ou `large` (Très grande).
    pub(crate) size: String,
    pub(crate) next: Option<String>,
}

/// Valeur enregistrée pour une taille : `normal`, `large`, ou rien pour `small`, celle de départ depuis le
/// 28 décembre 2026. Les mots sont ceux de l'API : chacun a gardé sa grandeur sur ordinateur, seuls les noms
/// affichés ont changé (Normale, Grande, Très grande).
pub(crate) fn parse_size(raw: &str) -> Result<Option<&'static str>, String> {
    match raw {
        "small" => Ok(None),
        "normal" => Ok(Some("normal")),
        "large" => Ok(Some("large")),
        _ => Err("Taille inconnue.".into()),
    }
}

/// Enregistre la taille de l'interface sur le compte. Aussi pour l'API.
pub(crate) async fn store_size(
    db: &sqlx::SqlitePool,
    user: i64,
    size: Option<&str>,
) -> AppResult<()> {
    sqlx::query!("UPDATE users SET ui_size = ? WHERE id = ?", size, user)
        .execute(db)
        .await?;
    Ok(())
}

/// `POST /settings/size` : taille de l'interface, enregistrée sur le compte.
pub async fn set_size(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<SizeForm>,
) -> AppResult<Response> {
    let size = parse_size(&form.size).map_err(AppError::BadRequest)?;
    store_size(&state.db, ctx.user.id, size).await?;
    Ok(see_other(local_path(form.next.as_deref())))
}

#[derive(Deserialize)]
pub struct SidebarForm {
    /// `1` : détachée (cachée à gauche) ; `0` : ancrée.
    pub(crate) floating: String,
    pub(crate) next: Option<String>,
}

/// Enregistre la barre latérale, ancrée ou détachée. Aussi pour l'API.
pub(crate) async fn store_sidebar(
    db: &sqlx::SqlitePool,
    user: i64,
    floating: bool,
) -> AppResult<()> {
    sqlx::query!(
        "UPDATE users SET sidebar_floating = ? WHERE id = ?",
        floating,
        user
    )
    .execute(db)
    .await?;
    Ok(())
}

/// `POST /settings/sidebar` : barre latérale ancrée ou détachée.
pub async fn set_sidebar(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<SidebarForm>,
) -> AppResult<Response> {
    let floating = match form.floating.as_str() {
        "1" => true,
        "0" => false,
        _ => return Err(AppError::BadRequest("Choix inconnu.".into())),
    };
    store_sidebar(&state.db, ctx.user.id, floating).await?;
    Ok(see_other(local_path(form.next.as_deref())))
}

#[derive(Deserialize)]
pub struct RailForm {
    /// `1` : replié ; `0` : ouvert.
    replie: String,
}

/// `POST /settings/rail` : le rail du jour, replié ou ouvert (app.js, qui l'a
/// déjà montré : rien à renvoyer).
pub async fn set_rail(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<RailForm>,
) -> AppResult<Response> {
    let replie = match form.replie.as_str() {
        "1" => true,
        "0" => false,
        _ => return Err(AppError::BadRequest("Choix inconnu.".into())),
    };
    sqlx::query!(
        "UPDATE users SET rail_replie = ? WHERE id = ?",
        replie,
        ctx.user.id
    )
    .execute(&state.db)
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST /visite` : « Pour commencer » (`dashboard::depart`) est fermé à la
/// main et ne revient plus. La date est celle de l'ancienne visite guidée : un
/// compte qui l'avait vue n'a pas le bloc. Déjà fermé, la date d'origine reste.
pub async fn visite_vue(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    let now = crate::time::now();
    sqlx::query!(
        "UPDATE users SET visite_vue_le = ? WHERE id = ? AND visite_vue_le IS NULL",
        now,
        ctx.user.id
    )
    .execute(&state.db)
    .await?;
    Ok(see_other("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noms() {
        assert_eq!(clean("  Rémi   ").unwrap(), "Rémi");
        assert_eq!(clean("Jean  Pierre").unwrap(), "Jean Pierre");
        assert!(clean(&"a".repeat(41)).is_err());
        assert!(clean("a\u{0}b").is_err());
    }
}
