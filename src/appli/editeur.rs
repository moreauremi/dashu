//! La session de l'éditeur de notes de l'app iPhone (ios/ARCHITECTURE.md
//! § 3.2). L'app demande un billet avec son jeton ; sa vue web l'échange, en
//! ouvrant la page, contre une session qui n'ouvre que cette note-là.
//!
//! Cette session porte [`SESSION`] et jamais `USER_ID` :
//! `auth::session::compte` ne la reconnaît pas, donc OAuth, la connexion,
//! Google et Microsoft y voient un anonyme. [`compte_app`] n'a que deux
//! appelants : `Ctx` (par [`admettre`], après le contrôle de la route) et le
//! canal en direct (`notes::live`).

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use axum::Json;
use axum::extract::{Extension, FromRequestParts, MatchedPath, Path, Request, State};
use axum::http::request::Parts;
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tower_sessions::cookie::time::Duration;
use tower_sessions::{Expiry, Session};

use super::{Identite, jetons, note};
use crate::AppState;
use crate::api::{self, ApiResult, ApiUser};
use crate::auth::session::{Compte, Ctx, USER_ID};
use crate::auth::tokens::hash;
use crate::oauth::no_store;
use crate::time;
use crate::web::{AppError, AppResult, csrf};

pub const SESSION: &str = "uid_app";
const EN_TETE: &str = "x-survol-billet";
const BILLET_SECONDES: i64 = 60;
/// Billets vivants par téléphone ; le plus ancien laisse la place.
const BILLETS: usize = 10;
/// Sans activité, l'éditeur demande un nouveau billet.
const HEURES: i64 = 12;

/// Ce que la session de l'éditeur garde.
#[derive(Clone, Serialize, Deserialize)]
pub struct Editeur {
    pub autorisation: i64,
    pub compte: i64,
    pub note: i64,
    /// Dernier passage : la durée ne dépend pas du cookie.
    pub vu: i64,
}

struct Billet {
    autorisation: i64,
    compte: i64,
    note: i64,
    fin: i64,
}

/// Billets en attente, par empreinte. En mémoire : un redémarrage les perd, et
/// l'app en redemande un.
#[derive(Default)]
pub(crate) struct Billets(Mutex<HashMap<String, Billet>>);

impl Billets {
    fn vivants(&self, now: i64) -> MutexGuard<'_, HashMap<String, Billet>> {
        let mut billets = self.0.lock().unwrap_or_else(|e| e.into_inner());
        billets.retain(|_, b| b.fin > now);
        billets
    }

    fn donner(&self, qui: &Identite, note: i64) -> String {
        let now = time::now();
        let clair = csrf::random_token();
        let mut billets = self.vivants(now);
        let a_lui = |b: &Billet| b.autorisation == qui.autorisation;
        if billets.values().filter(|b| a_lui(b)).count() >= BILLETS
            && let Some(ancien) = billets
                .iter()
                .filter(|(_, b)| a_lui(b))
                .min_by_key(|(_, b)| b.fin)
                .map(|(cle, _)| cle.clone())
        {
            billets.remove(&ancien);
        }
        billets.insert(
            hash(&clair),
            Billet {
                autorisation: qui.autorisation,
                compte: qui.compte,
                note,
                fin: now + BILLET_SECONDES,
            },
        );
        clair
    }

    /// Un billet ne se présente qu'une fois.
    fn prendre(&self, clair: &str) -> Option<Billet> {
        self.vivants(time::now()).remove(&hash(clair))
    }
}

/// `POST /api/app/v1/notes/{id}/editeur` : un billet pour modifier la note.
pub(super) async fn demander(
    user: ApiUser,
    Extension(qui): Extension<Identite>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    api::fetch_note(&state.db, &user, id).await?;
    let billet = state.porte.billets.donner(&qui, id);
    Ok(no_store(
        Json(json!({
            "url": format!("/app/notes/{id}"),
            "billet": billet,
            "expire_dans": BILLET_SECONDES,
        }))
        .into_response(),
    ))
}

/// Session absente ou morte : l'app demande un billet neuf. Jamais de
/// redirection vers la connexion, que la vue web n'a pas à ouvrir.
fn perimee() -> Response {
    no_store((StatusCode::UNAUTHORIZED, "Éditeur à rouvrir").into_response())
}

/// `GET /app/notes/{id}`, dans cet ordre : une session du site n'est jamais
/// touchée ; une session valable pour cette note sert la page (un rechargement
/// renvoie son billet usé) ; un billet vivant remplace la session en entier.
pub async fn ouvrir(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    request: Request,
) -> Result<Response, Response> {
    let refus = |e: AppError| e.into_response();
    let (mut parts, _) = request.into_parts();
    let session = Session::from_request_parts(&mut parts, &state)
        .await
        .map_err(IntoResponse::into_response)?;
    if session
        .get::<i64>(USER_ID)
        .await
        .map_err(|e| refus(e.into()))?
        .is_some()
    {
        return Err(refus(AppError::Forbidden));
    }
    let billet = parts
        .headers
        .get(EN_TETE)
        .and_then(|v| v.to_str().ok())
        .and_then(|clair| state.porte.billets.prendre(clair));
    let ouverte = compte_app(&state, &session)
        .await
        .map_err(refus)?
        .map(|(_, editeur)| editeur)
        .filter(|editeur| editeur.note == id);
    match (ouverte, billet) {
        (Some(editeur), Some(b)) if b.autorisation != editeur.autorisation => {
            session.flush().await.map_err(|e| refus(e.into()))?;
            return Err(perimee());
        }
        (Some(_), _) => {}
        (None, Some(b)) if b.note == id => {
            if jetons::valable(&state, b.autorisation, b.compte)
                .await
                .map_err(refus)?
                .is_none()
            {
                return Err(perimee());
            }
            poser(&session, b).await.map_err(refus)?;
        }
        (None, _) => return Err(perimee()),
    }
    let ctx = Ctx::from_request_parts(&mut parts, &state).await?;
    note::page(ctx, State(state), Path(id)).await.map_err(refus)
}

async fn poser(session: &Session, b: Billet) -> AppResult<()> {
    session.clear().await;
    session.cycle_id().await?;
    csrf::rotate(session).await?;
    marquer(
        session,
        Editeur {
            autorisation: b.autorisation,
            compte: b.compte,
            note: b.note,
            vu: time::now(),
        },
    )
    .await
}

async fn marquer(session: &Session, editeur: Editeur) -> AppResult<()> {
    session.insert(SESSION, editeur).await?;
    // Vaut pour cette requête seulement : à reposer à chaque passage.
    session.set_expiry(Some(Expiry::OnInactivity(Duration::hours(HEURES))));
    Ok(())
}

/// Le compte d'une session de l'éditeur encore valable. `APP_IOS=off` ferme
/// aussi les éditeurs déjà ouverts. Une session qui porte
/// aussi un compte du site ne vaut rien ici.
pub(crate) async fn compte_app(
    state: &AppState,
    session: &Session,
) -> AppResult<Option<(Compte, Editeur)>> {
    if !state.config.app_ios || session.get::<i64>(USER_ID).await?.is_some() {
        return Ok(None);
    }
    let Some(editeur) = session.get::<Editeur>(SESSION).await? else {
        return Ok(None);
    };
    if time::now() - editeur.vu >= HEURES * 3600 {
        return Ok(None);
    }
    Ok(jetons::valable(state, editeur.autorisation, editeur.compte)
        .await?
        .map(|(compte, _)| (compte, editeur)))
}

/// Pour `Ctx` : 401 si la session est morte, 404 sur toute route qui n'est pas
/// celle de sa note.
pub(crate) async fn admettre(
    state: &AppState,
    session: &Session,
    parts: &mut Parts,
) -> Result<Compte, Response> {
    let refus = |e: AppError| e.into_response();
    let Some((compte, editeur)) = compte_app(state, session).await.map_err(refus)? else {
        return Err(perimee());
    };
    if !route_ouverte(state, &editeur, parts).await.map_err(refus)? {
        return Err(refus(AppError::NotFound));
    }
    let now = time::now();
    if now - editeur.vu >= 60 {
        marquer(session, Editeur { vu: now, ..editeur })
            .await
            .map_err(refus)?;
    }
    Ok(compte)
}

/// La méthode **et** la route en modèle, jamais un préfixe : `/notes/modeles`
/// ressemble à `/notes/{id}`. La page n'envoie ni formulaire ni fichier : tout
/// s'enregistre par le canal en direct.
async fn route_ouverte(state: &AppState, editeur: &Editeur, parts: &mut Parts) -> AppResult<bool> {
    let route = parts.extensions.get::<MatchedPath>().cloned();
    let id = Path::<i64>::from_request_parts(parts, state).await;
    let (Some(route), Ok(Path(id))) = (route, id) else {
        return Ok(false);
    };
    if parts.method != Method::GET {
        return Ok(false);
    }
    Ok(match route.as_str() {
        "/app/notes/{id}" | "/notes/{id}/live" => id == editeur.note,
        // Une image de la note : un fichier de son espace.
        "/files/{id}/raw" | "/files/{id}/thumb" | "/files/{id}/preview" => {
            sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM files f JOIN notes n ON n.space_id = f.space_id
                                 WHERE f.id = ? AND f.expires_at IS NULL AND n.id = ?)",
            )
            .bind(id)
            .bind(editeur.note)
            .fetch_one(&state.db)
            .await?
        }
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_billet_vit_une_minute_et_ne_sert_qu_une_fois() {
        let billets = Billets::default();
        let qui = |autorisation| Identite {
            compte: 1,
            autorisation,
            nom: String::new(),
        };
        let clair = billets.donner(&qui(1), 12);
        assert_eq!(billets.prendre(&clair).map(|b| b.note), Some(12));
        assert!(billets.prendre(&clair).is_none());

        let clair = billets.donner(&qui(1), 12);
        for billet in billets.0.lock().unwrap().values_mut() {
            assert_eq!(billet.fin - time::now(), BILLET_SECONDES);
            billet.fin = time::now();
        }
        assert!(billets.prendre(&clair).is_none(), "périmé");

        let voisin = billets.donner(&qui(2), 12);
        let mut donnes = Vec::new();
        for n in 0..12 {
            donnes.push(billets.donner(&qui(1), n));
        }
        assert_eq!(billets.0.lock().unwrap().len(), BILLETS + 1);
        assert!(billets.prendre(&voisin).is_some());
        assert!(billets.prendre(&donnes[11]).is_some());
    }
}
