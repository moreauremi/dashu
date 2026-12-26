//! « Ordinateur partagé », la case de la page de connexion : un poste prêté à
//! plusieurs personnes.
//!
//! * La session finit 2 heures après le dernier geste de la personne. C'est
//!   `sessions.expiry_date` qui le dit, relue à chaque chargement d'une session :
//!   les canaux en direct (`session::vaut_encore`) se ferment avec elle, et les
//!   notifications partent avec sa ligne (clé étrangère, 0080).
//! * **Un geste ne se devine pas à la requête** : une page ouverte interroge le
//!   serveur toute seule. Seul [`geste`] repousse la fin ; app.js l'appelle sur
//!   une touche, un clic ou la molette, jamais d'un minuteur. Tout le reste
//!   garde l'échéance ([`tenir`]).
//! * Le cookie n'a pas de durée ([`cookie_de_session`]) : le navigateur l'oublie
//!   en se fermant, sauf s'il rouvre ses onglets. D'où la limite du serveur.
//! * Aucune réponse n'est gardée par le navigateur (`no-store`).

use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;
use serde::Deserialize;
use tower_sessions::cookie::time::{Duration, OffsetDateTime};
use tower_sessions::{Expiry, Session};

use super::session::compte;
use crate::AppState;
use crate::web::AppResult;

/// Dans la session : elle a été ouverte sur un ordinateur partagé. Posée ou
/// retirée par `session::sign_in`, à chaque connexion.
pub const PARTAGE: &str = "partage";
/// Dans une session sans compte : la case revient cochée sur la page de
/// connexion, et reste décochable. Le choix, lui, part avec le formulaire.
pub const COCHEE: &str = "partage-coche";
/// Sans un geste pendant ce temps, la session est finie.
pub const HEURES: i64 = 2;

/// La case, dans une adresse ou un formulaire qui part chez Google ou
/// Microsoft : présente seulement si elle est cochée. Au retour, le choix se lit
/// dans la session, jamais dans l'adresse.
#[derive(Deserialize)]
pub struct Choix {
    partage: Option<String>,
}

impl Choix {
    pub fn coche(&self) -> bool {
        self.partage.is_some()
    }
}

pub async fn est_partagee(session: &Session) -> AppResult<bool> {
    Ok(session.get::<bool>(PARTAGE).await?.unwrap_or(false))
}

fn echeance() -> OffsetDateTime {
    OffsetDateTime::now_utc() + Duration::hours(HEURES)
}

/// Marque une réponse dont le cookie de session part sans durée.
#[derive(Clone)]
struct SansDuree;

/// Middleware, juste sous la couche des sessions. Celle-ci, dès qu'une requête
/// change la session, en repousse la fin : pas ici.
pub async fn tenir(
    State(state): State<AppState>,
    session: Session,
    request: Request,
    next: Next,
) -> AppResult<Response> {
    let mut response = next.run(request).await;
    if !est_partagee(&session).await? {
        return Ok(response);
    }
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if !session.is_modified() {
        return Ok(response);
    }
    let fin = match session.id() {
        // La connexion vient d'avoir lieu : la session naît avec cette réponse.
        None => Some(echeance()),
        Some(id) => {
            sqlx::query_scalar("SELECT expiry_date FROM sessions WHERE id = ?")
                .bind(id.to_string())
                .fetch_optional(&state.db)
                .await?
        }
    };
    match fin {
        Some(fin) => {
            session.set_expiry(Some(Expiry::AtDateTime(fin)));
            response.extensions_mut().insert(SansDuree);
        }
        // Fermée pendant cette requête : elle le reste.
        None => session.flush().await?,
    }
    Ok(response)
}

/// Middleware, autour de la couche des sessions : elle ne sait pas donner une
/// fin à la session sans en donner une au cookie.
pub async fn cookie_de_session(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    if response.extensions_mut().remove::<SansDuree>().is_none() {
        return response;
    }
    if let header::Entry::Occupied(mut cookies) = response.headers_mut().entry(header::SET_COOKIE) {
        for cookie in cookies.iter_mut() {
            if let Some(court) = sans_duree(cookie) {
                *cookie = court;
            }
        }
    }
    response
}

fn sans_duree(cookie: &HeaderValue) -> Option<HeaderValue> {
    let attributs: Vec<&str> = cookie
        .to_str()
        .ok()?
        .split("; ")
        .filter(|a| !a.starts_with("Max-Age="))
        .collect();
    HeaderValue::from_str(&attributs.join("; ")).ok()
}

/// `POST /session` : la personne vient de faire un geste. Seule la fin change, et
/// seulement si la session est encore ouverte : le clic sur « Se déconnecter »
/// est aussi un geste.
pub async fn geste(State(state): State<AppState>, session: Session) -> AppResult<StatusCode> {
    let Some(id) = session.id() else {
        return Ok(StatusCode::UNAUTHORIZED);
    };
    if compte(&state, &session).await?.is_none() {
        return Ok(StatusCode::UNAUTHORIZED);
    }
    if est_partagee(&session).await? {
        sqlx::query("UPDATE sessions SET expiry_date = ? WHERE id = ? AND expiry_date > ?")
            .bind(echeance())
            .bind(id.to_string())
            .bind(OffsetDateTime::now_utc())
            .execute(&state.db)
            .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_cookie_perd_sa_duree_et_garde_le_reste() {
        let cookie = HeaderValue::from_static(
            "__Host-dashu=abc=; HttpOnly; SameSite=Lax; Secure; Path=/; Max-Age=7200",
        );
        assert_eq!(
            sans_duree(&cookie).unwrap(),
            "__Host-dashu=abc=; HttpOnly; SameSite=Lax; Secure; Path=/"
        );
    }
}
