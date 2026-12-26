//! La session de l'éditeur de l'app iPhone (ios/ARCHITECTURE.md § 3.2), pour
//! une note ou un tableau. L'app demande un billet avec son jeton ; sa vue web
//! l'échange, en ouvrant la page, contre une session qui n'ouvre que cette
//! note-là, ou ce tableau-là.
//!
//! Cette session porte [`SESSION`] et jamais `USER_ID` :
//! `auth::session::compte` ne la reconnaît pas, donc OAuth, la connexion,
//! Google et Microsoft y voient un anonyme. [`compte_app`] n'a que deux
//! appelants : `Ctx` (par [`admettre`], après le contrôle de la route) et les
//! canaux en direct des notes et des tableaux (par [`canal_ouvert`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use axum::Json;
use axum::extract::{Extension, FromRequestParts, MatchedPath, Path, State};
use axum::http::request::Parts;
use axum::http::{Method, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tower_sessions::cookie::time::Duration;
use tower_sessions::session::Id;
use tower_sessions::{Expiry, Session};

use super::{Identite, jetons, note, tableaux};
use crate::AppState;
use crate::api::{self, ApiResult, ApiUser};
use crate::auth::session::{Compte, Ctx, USER_ID};
use crate::auth::tokens::hash;
use crate::oauth::no_store;
use crate::time;
use crate::verrou::{self, Element};
use crate::web::{AppError, AppResult, csrf};

pub const SESSION: &str = "uid_app";
const EN_TETE: &str = "x-survol-billet";
const BILLET_SECONDES: i64 = 60;
/// Billets vivants par téléphone ; le plus ancien laisse la place.
const BILLETS: usize = 10;
/// Sans activité, l'éditeur demande un nouveau billet.
const HEURES: i64 = 12;

/// La seule chose qu'une session de l'éditeur ouvre. Rangée à plat dans la
/// session, `"note": 12` : la forme d'avant les tableaux.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cible {
    Note(i64),
    Tableau(i64),
}

impl Cible {
    fn adresse(self) -> String {
        match self {
            Self::Note(id) => format!("/app/notes/{id}"),
            Self::Tableau(id) => format!("/app/tableaux/{id}"),
        }
    }
}

/// Ce que la session de l'éditeur garde.
#[derive(Clone, Serialize, Deserialize)]
pub struct Editeur {
    pub autorisation: i64,
    pub compte: i64,
    #[serde(flatten)]
    pub cible: Cible,
    /// Dernier passage : la durée ne dépend pas du cookie.
    pub vu: i64,
}

struct Billet {
    autorisation: i64,
    compte: i64,
    cible: Cible,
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

    fn donner(&self, qui: &Identite, cible: Cible) -> String {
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
                cible,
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
    state.live.doute(id);
    api::fetch_note(&state.db, &user, id).await?;
    verrou::verifier(&state.db, user.id, Element::Note(id)).await?;
    Ok(donner(&state, &qui, Cible::Note(id)))
}

/// La réponse qui porte un billet ; l'accès à `cible` est vérifié par
/// l'appelant.
pub(super) fn donner(state: &AppState, qui: &Identite, cible: Cible) -> Response {
    no_store(
        Json(json!({
            "url": cible.adresse(),
            "billet": state.porte.billets.donner(qui, cible),
            "expire_dans": BILLET_SECONDES,
        }))
        .into_response(),
    )
}

/// Session absente ou morte : l'app demande un billet neuf. Jamais de
/// redirection vers la connexion, que la vue web n'a pas à ouvrir.
fn perimee() -> Response {
    // En HTML : la page d'erreur commune ne réécrit que le texte brut, et
    // perdrait l'effacement du cookie.
    no_store((StatusCode::UNAUTHORIZED, Html("<p>Éditeur à rouvrir</p>")).into_response())
}

/// `GET /app/notes/{id}`
pub async fn ouvrir(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<i64>,
    parts: Parts,
) -> AppResult<Response> {
    ouvrir_cible(state, session, Cible::Note(id), parts).await
}

/// `GET /app/tableaux/{id}`
pub async fn ouvrir_tableau(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<i64>,
    parts: Parts,
) -> AppResult<Response> {
    ouvrir_cible(state, session, Cible::Tableau(id), parts).await
}

/// Dans cet ordre : une session du site n'est jamais touchée ; une session
/// valable pour cette cible sert la page (un rechargement renvoie son billet
/// usé) ; un billet vivant remplace la session en entier.
async fn ouvrir_cible(
    state: AppState,
    session: Session,
    cible: Cible,
    mut parts: Parts,
) -> AppResult<Response> {
    if session.get::<i64>(USER_ID).await?.is_some() {
        return Err(AppError::Forbidden);
    }
    let billet = parts
        .headers
        .get(EN_TETE)
        .and_then(|v| v.to_str().ok())
        .and_then(|clair| state.porte.billets.prendre(clair));
    let ouverte = compte_app(&state, &session)
        .await?
        .map(|(_, editeur)| editeur)
        .filter(|editeur| editeur.cible == cible);
    match (ouverte, billet) {
        (Some(editeur), Some(b)) if b.autorisation != editeur.autorisation => {
            session.flush().await?;
            return Ok(perimee());
        }
        (Some(_), _) => {}
        (None, Some(b)) if b.cible == cible => {
            if jetons::valable(&state, b.autorisation, b.compte)
                .await?
                .is_none()
            {
                return Ok(perimee());
            }
            poser(&session, b).await?;
        }
        (None, _) => return Ok(perimee()),
    }
    let ctx = match Ctx::from_request_parts(&mut parts, &state).await {
        Ok(ctx) => ctx,
        Err(refus) => return Ok(refus),
    };
    match cible {
        Cible::Note(id) => note::page(ctx, State(state), Path(id)).await,
        Cible::Tableau(id) => tableaux::page(ctx, &state, id).await,
    }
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
            cible: b.cible,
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

/// La session `id`, de l'app, ouvre-t-elle toujours `cible` à ce compte ? Pour
/// les canaux en direct des notes et des tableaux, et eux seuls : relue en base
/// à chaque fois, comme `auth::session::vaut_encore`, qui ne la connaît pas.
pub(crate) async fn canal_ouvert(
    state: &AppState,
    id: Option<Id>,
    user: i64,
    cible: Cible,
) -> bool {
    let store = Arc::new(crate::db::session_store(&state.db));
    let session = Session::new(id, store, None);
    matches!(
        compte_app(state, &session).await,
        Ok(Some((compte, editeur)))
            if compte.user.id == user && !compte.a_lier && editeur.cible == cible
    )
}

/// Pour `Ctx` : 401 si la session est morte, 404 sur toute route qui n'est pas
/// celle de sa note ou de son tableau.
pub(crate) async fn admettre(
    state: &AppState,
    session: &Session,
    parts: &mut Parts,
) -> AppResult<Result<Compte, Response>> {
    let Some((compte, editeur)) = compte_app(state, session).await? else {
        return Ok(Err(perimee()));
    };
    if !route_ouverte(state, &editeur, parts).await? {
        return Err(AppError::NotFound);
    }
    let now = time::now();
    if now - editeur.vu >= 60 {
        marquer(session, Editeur { vu: now, ..editeur }).await?;
    }
    Ok(Ok(compte))
}

/// La méthode **et** la route en modèle, jamais un préfixe : `/notes/modeles`
/// ressemble à `/notes/{id}`. La page n'envoie ni formulaire ni fichier : tout
/// s'enregistre par le canal en direct, et une photo part de l'app, avec son jeton.
async fn route_ouverte(state: &AppState, editeur: &Editeur, parts: &mut Parts) -> AppResult<bool> {
    let route = parts.extensions.get::<MatchedPath>().cloned();
    let id = Path::<i64>::from_request_parts(parts, state).await;
    let (Some(route), Ok(Path(id))) = (route, id) else {
        return Ok(false);
    };
    if parts.method != Method::GET {
        return Ok(false);
    }
    Ok(match (route.as_str(), editeur.cible) {
        ("/app/notes/{id}" | "/notes/{id}/live", Cible::Note(note)) => id == note,
        // `export` : ce que lit la page d'un compte en lecture seule.
        (
            "/app/tableaux/{id}" | "/tableaux/{id}/live" | "/tableaux/{id}/export",
            Cible::Tableau(tableau),
        ) => id == tableau,
        // Une image de la note : une image de son espace, jamais un autre fichier.
        ("/files/{id}/raw" | "/files/{id}/thumb" | "/files/{id}/preview", Cible::Note(note)) => {
            sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM files f JOIN notes n ON n.space_id = f.space_id
                                 WHERE f.id = ? AND f.expires_at IS NULL AND n.id = ?
                                   AND f.mime LIKE 'image/%')",
            )
            .bind(id)
            .bind(note)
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
        let clair = billets.donner(&qui(1), Cible::Note(12));
        assert_eq!(
            billets.prendre(&clair).map(|b| b.cible),
            Some(Cible::Note(12))
        );
        assert!(billets.prendre(&clair).is_none());

        let clair = billets.donner(&qui(1), Cible::Note(12));
        for billet in billets.0.lock().unwrap().values_mut() {
            assert_eq!(billet.fin - time::now(), BILLET_SECONDES);
            billet.fin = time::now();
        }
        assert!(billets.prendre(&clair).is_none(), "périmé");

        let voisin = billets.donner(&qui(2), Cible::Note(12));
        let mut donnes = Vec::new();
        for n in 0..12 {
            donnes.push(billets.donner(&qui(1), Cible::Tableau(n)));
        }
        assert_eq!(billets.0.lock().unwrap().len(), BILLETS + 1);
        assert!(billets.prendre(&voisin).is_some());
        assert!(billets.prendre(&donnes[11]).is_some());
    }

    /// Une session ouverte avant les tableaux reste lisible, et l'inverse.
    #[test]
    fn la_cible_se_range_a_plat_dans_la_session() {
        let avant = json!({ "autorisation": 1, "compte": 2, "note": 12, "vu": 3 });
        let editeur: Editeur = serde_json::from_value(avant.clone()).unwrap();
        assert_eq!(editeur.cible, Cible::Note(12));
        assert_eq!(serde_json::to_value(&editeur).unwrap(), avant);
        let tableau = Editeur {
            cible: Cible::Tableau(12),
            ..editeur
        };
        let range = serde_json::to_value(&tableau).unwrap();
        assert_eq!(range["tableau"], 12);
        assert!(range.get("note").is_none());
    }
}
