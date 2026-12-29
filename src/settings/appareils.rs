//! Appareils connectés (SPEC, « Réglages en menus », lot 5), dans Réglages ›
//! Compte : les sessions ouvertes du compte, et les couper.
//!
//! * Chaque requête connectée note sa session dans `user_sessions` (au plus
//!   toutes les cinq minutes, ou quand le navigateur change, grâce à une
//!   mémoire en processus) : appareil et
//!   navigateur (User-Agent), première fois vue, dernière activité. Pas
//!   d'adresse IP.
//! * « Déconnecter » un appareil efface sa session (table `sessions` de
//!   tower-sessions, lue à chaque requête : l'effet est immédiat).
//! * « Déconnecter tous les autres » et un changement de mot de passe
//!   augmentent `users.session_epoch` : une session dont la génération ne
//!   correspond plus est refusée (`auth::session`), même une session pas
//!   encore vue depuis cette mise à jour. Celle qui demande garde la nouvelle
//!   génération.
//! * L'app iPhone (`appli::jetons`) est dans la même liste ; « Déconnecter tous
//!   les autres » et un mot de passe changé la déconnectent aussi.
//! * On ne voit et ne coupe que ses propres sessions ; le formulaire porte
//!   un numéro de ligne, jamais l'identifiant de session.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use tower_sessions::Session;

use crate::AppState;
use crate::appli::jetons;
use crate::auth::session::{Ctx, EPOCH};
use crate::time;
use crate::web::{AppError, AppResult, see_other};

/// Délai entre deux notes de la même session.
const SEEN_EVERY: i64 = 300;
/// Au-delà, la mémoire en processus repart de zéro (elle ne sert qu'à
/// éviter une écriture par requête).
const SEEN_MAX: usize = 10_000;
const BACK: &str = "/settings/compte";

/// Dernière note de chaque session, en processus : quand, l'empreinte du
/// User-Agent noté, et le dernier jour compté comme une visite.
pub type Seen = Arc<Mutex<HashMap<String, (i64, u64, Option<i64>)>>>;

/// Note la session de cette requête. Une erreur n'empêche pas la page : elle
/// est seulement journalisée. `visite` : la personne ouvre une page
/// (`web::est_une_visite`) ; le reste ne compte pas comme un jour d'activité.
pub async fn touch(state: &AppState, session_id: &str, user: i64, user_agent: &str, visite: bool) {
    let now = time::now();
    let jour = now / 86_400;
    let user_agent: String = user_agent.chars().take(300).collect();
    let print = {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        user_agent.hash(&mut hasher);
        hasher.finish()
    };
    let (session_due, jour_du) = {
        let Ok(mut seen) = state.devices_seen.lock() else {
            return;
        };
        let avant = seen.get(session_id).copied();
        let recente = avant.filter(|(last, ua, _)| now - last < SEEN_EVERY && *ua == print);
        let compte = avant.and_then(|(.., compte)| compte);
        let jour_du = visite && compte != Some(jour);
        if recente.is_some() && !jour_du {
            return;
        }
        if seen.len() >= SEEN_MAX {
            seen.clear();
        }
        seen.insert(
            session_id.to_string(),
            (
                recente.map_or(now, |(last, ..)| last),
                print,
                if jour_du { Some(jour) } else { compte },
            ),
        );
        (recente.is_none(), jour_du)
    };
    if jour_du {
        noter_jour(state, user, now).await;
    }
    if !session_due {
        return;
    }
    let result = sqlx::query!(
        "INSERT INTO user_sessions (session_id, user_id, created_at, last_seen_at, user_agent)
         VALUES (?1, ?2, ?3, ?3, ?4)
         ON CONFLICT (session_id) DO UPDATE SET
             last_seen_at = excluded.last_seen_at, user_agent = excluded.user_agent",
        session_id,
        user,
        now,
        user_agent
    )
    .execute(&state.db)
    .await;
    if let Err(error) = result {
        tracing::warn!("appareils : session non notée ({error})");
    }
}

/// `POST /retour` : la page, restée ouverte, revient à l'écran un autre jour
/// (app.js). C'est une visite, sans page à charger.
pub async fn retour(ctx: Ctx, State(state): State<AppState>) -> StatusCode {
    noter_jour(&state, ctx.user.id, time::now()).await;
    StatusCode::NO_CONTENT
}

/// Jour d'activité du compte (indicateurs du pilote) : une ligne par jour où la
/// personne a ouvert Survol (ou l'app iPhone), sans rien de ce qu'elle fait.
pub(crate) async fn noter_jour(state: &AppState, user: i64, now: i64) {
    let jour = now / 86_400;
    let result = sqlx::query!(
        "INSERT OR IGNORE INTO activite_jour (user_id, jour) VALUES (?, ?)",
        user,
        jour
    )
    .execute(&state.db)
    .await;
    if let Err(error) = result {
        tracing::warn!("appareils : jour d'activité non noté ({error})");
    }
}

/// « iPhone · Safari », d'après le User-Agent.
pub fn device_label(user_agent: &str) -> String {
    let ua = user_agent;
    let device = if ua.contains("iPhone") {
        "iPhone"
    } else if ua.contains("iPad") {
        "iPad"
    } else if ua.contains("Android") {
        "Android"
    } else if ua.contains("Macintosh") || ua.contains("Mac OS X") {
        "Mac"
    } else if ua.contains("Windows") {
        "Windows"
    } else if ua.contains("CrOS") {
        "Chromebook"
    } else if ua.contains("Linux") {
        "Linux"
    } else {
        "Appareil inconnu"
    };
    let browser = if ua.contains("Edg/") || ua.contains("EdgiOS") {
        Some("Edge")
    } else if ua.contains("Firefox/") || ua.contains("FxiOS") {
        Some("Firefox")
    } else if ua.contains("Chrome/") || ua.contains("CriOS") {
        Some("Chrome")
    } else if ua.contains("Safari/") || ua.contains("AppleWebKit") {
        Some("Safari")
    } else {
        None
    };
    match browser {
        Some(browser) => format!("{device} · {browser}"),
        None => device.to_string(),
    }
}

/// Un appareil de la carte.
pub struct Device {
    /// Un iPhone connecté par l'app (`id` : son autorisation) ; sinon un
    /// navigateur (`id` : sa ligne de `user_sessions`).
    pub app: bool,
    pub id: i64,
    pub cree_le: i64,
    pub vu_le: i64,
    /// Où envoyer « Déconnecter ». Porte le numéro de ligne, jamais
    /// l'identifiant de session.
    pub retrait: String,
    pub label: String,
    pub current: bool,
    /// « il y a 3 jours »
    pub since: String,
    pub seen: String,
}

/// Les iPhone connectés par l'app, puis les sessions vivantes du compte, la
/// plus récente d'abord ; `current` : celle de la requête.
pub async fn list(
    db: &sqlx::SqlitePool,
    user: i64,
    current: Option<&str>,
) -> AppResult<Vec<Device>> {
    let now = time::now();
    let rows = sqlx::query!(
        r#"SELECT d.id AS "id!", d.session_id, d.created_at, d.last_seen_at, d.user_agent
           FROM user_sessions d JOIN sessions s ON s.id = d.session_id
           WHERE d.user_id = ? AND datetime(s.expiry_date) > datetime('now')
           ORDER BY d.last_seen_at DESC"#,
        user
    )
    .fetch_all(db)
    .await?;
    let app = jetons::liste(db, user).await?;
    Ok(app
        .into_iter()
        .map(|(id, nom, cree_le, vu_le)| Device {
            app: true,
            id,
            cree_le,
            vu_le,
            retrait: format!("/settings/sessions/app/{id}/revoke"),
            label: nom,
            current: false,
            since: time::ago(cree_le, now),
            seen: time::ago(vu_le, now),
        })
        .chain(rows.into_iter().map(|row| Device {
            app: false,
            id: row.id,
            cree_le: row.created_at,
            vu_le: row.last_seen_at,
            retrait: format!("/settings/sessions/{}/revoke", row.id),
            label: device_label(&row.user_agent),
            current: current == Some(row.session_id.as_str()),
            since: time::ago(row.created_at, now),
            seen: time::ago(row.last_seen_at, now),
        }))
        .collect())
}

/// L'identifiant de la session de la requête, s'il existe déjà.
pub fn current_id(session: &Session) -> Option<String> {
    session.id().map(|id| id.to_string())
}

/// Coupe toutes les sessions du compte sauf celle-ci, qui garde la nouvelle
/// génération.
pub async fn sign_out_others(
    tx: &mut sqlx::SqliteConnection,
    user: i64,
    session: &Session,
) -> AppResult<()> {
    let keep = current_id(session).unwrap_or_default();
    let epoch = couper_les_autres(tx, user, &keep).await?;
    session.insert(EPOCH, epoch).await?;
    Ok(())
}

/// Nouvelle génération (rendue, pour ce qui reste connecté) ; les sessions
/// notées sauf `keep` et l'app iPhone sont effacées.
pub(crate) async fn couper_les_autres(
    tx: &mut sqlx::SqliteConnection,
    user: i64,
    keep: &str,
) -> AppResult<i64> {
    let epoch = sqlx::query_scalar!(
        r#"UPDATE users SET session_epoch = session_epoch + 1 WHERE id = ?
           RETURNING session_epoch AS "epoch!: i64""#,
        user
    )
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query!(
        "DELETE FROM sessions WHERE id IN (
             SELECT session_id FROM user_sessions WHERE user_id = ?1 AND session_id <> ?2)",
        user,
        keep
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "DELETE FROM user_sessions WHERE user_id = ? AND session_id <> ?",
        user,
        keep
    )
    .execute(&mut *tx)
    .await?;
    jetons::retirer_tout(&mut *tx, user).await?;
    tracing::info!("appareils : autres sessions coupées");
    Ok(epoch)
}

/// La session d'un navigateur noté de ce compte. Une ligne d'un autre compte :
/// 404, comme une ligne inconnue.
pub(crate) async fn session_notee(db: &sqlx::SqlitePool, id: i64, user: i64) -> AppResult<String> {
    sqlx::query!(
        "SELECT session_id FROM user_sessions WHERE id = ? AND user_id = ?",
        id,
        user
    )
    .fetch_optional(db)
    .await?
    .map(|row| row.session_id)
    .ok_or(AppError::NotFound)
}

/// Déconnecte le navigateur trouvé par [`session_notee`].
pub(crate) async fn couper_session(
    db: &sqlx::SqlitePool,
    id: i64,
    session_id: &str,
) -> AppResult<()> {
    let mut tx = db.begin().await?;
    sqlx::query!("DELETE FROM sessions WHERE id = ?", session_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query!("DELETE FROM user_sessions WHERE id = ?", id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!("appareils : une session coupée");
    Ok(())
}

/// `POST /settings/sessions/{id}/revoke` : déconnecte un appareil du compte.
pub async fn revoke(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let session_id = session_notee(&state.db, id, ctx.user.id).await?;
    if current_id(&ctx.session).as_ref() == Some(&session_id) {
        ctx.flash_error(
            "C'est l'appareil que tu utilises : pour le déconnecter, utilise l'icône « Se déconnecter » en bas de la barre latérale.",
        )
        .await?;
        return Ok(see_other(BACK));
    }
    couper_session(&state.db, id, &session_id).await?;
    ctx.flash_ok("Appareil déconnecté").await?;
    Ok(see_other(BACK))
}

/// `POST /settings/sessions/app/{id}/revoke` : déconnecte un iPhone.
pub async fn revoke_app(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    if !jetons::retirer(&state.db, id, ctx.user.id).await? {
        return Err(AppError::NotFound);
    }
    tracing::info!("appareils : un iPhone déconnecté");
    ctx.flash_ok("Appareil déconnecté").await?;
    Ok(see_other(BACK))
}

/// `POST /settings/sessions/revoke-others`
pub async fn revoke_others(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    let mut tx = state.db.begin().await?;
    sign_out_others(&mut tx, ctx.user.id, &ctx.session).await?;
    tx.commit().await?;
    ctx.flash_ok("Les autres appareils sont déconnectés")
        .await?;
    Ok(see_other(BACK))
}

/// Efface les lignes des sessions disparues (expirées, déconnectées).
pub async fn prune(db: &sqlx::SqlitePool) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM user_sessions WHERE session_id NOT IN (SELECT id FROM sessions)")
        .execute(db)
        .await?;
    // Jours d'activité : rien au-delà de 90 jours (minimisation, RGPD).
    let oldest = time::now() / 86_400 - crate::organisations::ACTIVITE_JOURS;
    sqlx::query!("DELETE FROM activite_jour WHERE jour < ?", oldest)
        .execute(db)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appareil_et_navigateur() {
        let iphone = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1";
        assert_eq!(device_label(iphone), "iPhone · Safari");
        let mac_chrome = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
        assert_eq!(device_label(mac_chrome), "Mac · Chrome");
        let windows_edge = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0";
        assert_eq!(device_label(windows_edge), "Windows · Edge");
        let firefox = "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0";
        assert_eq!(device_label(firefox), "Linux · Firefox");
        assert_eq!(device_label(""), "Appareil inconnu");
        assert_eq!(device_label("curl/8.4.0"), "Appareil inconnu");
    }
}
