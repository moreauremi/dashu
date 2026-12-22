//! Le compte, réglé depuis l'app iPhone (ios/ARCHITECTURE.md § 2.5) : nom
//! d'utilisateur, visibilité, mot de passe, appareils, suppression.
//!
//! Les règles sont celles du site, par ses fonctions. Un jeton d'app ne prouve
//! pas que la personne est là : changer le mot de passe et supprimer le compte
//! demandent le mot de passe, ou une connexion de moins de dix minutes pour un
//! compte qui n'en a pas.

use std::net::IpAddr;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{FromRequestParts, Path, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::Response;
use serde::{Deserialize, Serialize};

use super::jetons::{self, Autorisation};
use super::{Identite, rendre};
use crate::AppState;
use crate::api::{ApiError, ApiResult, iso};
use crate::auth::session::User;
use crate::auth::{password, ratelimit};
use crate::settings::appareils;
use crate::settings::suppression::{self, Acteur};
use crate::web::AppError;
use crate::{annuaire, messagerie, noms, settings};

type Corps<T> = Result<Json<T>, JsonRejection>;

fn deconnecte() -> ApiError {
    ApiError::new(StatusCode::UNAUTHORIZED, "jeton de l'app absent ou expiré")
}

/// La personne qui règle son compte, et le téléphone qu'elle tient. À la place
/// d'`ApiUser`, qui refuse toute écriture en lecture seule : le compte se règle
/// et se supprime encore après l'essai, comme sur le site
/// (`essai::ecriture_permise`).
pub(super) struct Titulaire {
    user: User,
    telephone: Autorisation,
    ip: IpAddr,
}

impl FromRequestParts<AppState> for Titulaire {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let qui = parts
            .extensions
            .get::<Identite>()
            .cloned()
            .ok_or_else(deconnecte)?;
        ratelimit::passer(&state.debit_api, &qui.compte).map_err(ApiError::trop_d_appels)?;
        tracing::info!("appel d'API");
        let (compte, telephone) = jetons::valable(state, qui.autorisation, qui.compte)
            .await?
            .ok_or_else(deconnecte)?;
        Ok(Self {
            user: compte.user,
            telephone,
            ip: ratelimit::adresse(&parts.headers, &parts.extensions),
        })
    }
}

impl Titulaire {
    /// Un essai de mot de passe, compté avec ceux de la page de connexion : un
    /// jeton volé n'en donne pas un de plus.
    fn essai(&self, state: &AppState) -> ApiResult<()> {
        state
            .connexions
            .essai(self.ip, &self.user.email)
            .map_err(ApiError::trop_d_appels)
    }
}

#[derive(Serialize)]
pub(super) struct CompteOut {
    nom_utilisateur: Option<String>,
    /// `null` : tout de suite.
    nom_modifiable_le: Option<String>,
    visibilite: Visibilite,
}

/// `null` : ce réglage n'est pas à montrer pour ce compte.
#[derive(Serialize)]
struct Visibilite {
    trouvable: bool,
    photo_annuaire: Option<bool>,
    messages_lus: Option<bool>,
}

async fn etat(state: &AppState, user: &User) -> ApiResult<Json<CompteOut>> {
    let (nom_utilisateur, trouvable, modifiable_le) = noms::reglages(&state.db, user.id).await?;
    let mut visibilite = Visibilite {
        trouvable,
        photo_annuaire: None,
        messages_lus: None,
    };
    if let Some(ecole) = user.organisation_id {
        // Annuaire fermé : un accord déjà donné se retire quand même.
        let montree = annuaire::photo_montree(&state.db, user.id).await?;
        visibilite.photo_annuaire =
            (montree || annuaire::ouvert(&state.db, ecole).await?).then_some(montree);
    }
    if matches!(
        messagerie::accord::ouverture(state, user.id).await?,
        messagerie::accord::Ouverture::Ouverte(_)
    ) {
        visibilite.messages_lus = Some(messagerie::lus_montres(&state.db, user.id).await?);
    }
    Ok(Json(CompteOut {
        nom_utilisateur,
        nom_modifiable_le: modifiable_le.map(iso),
        visibilite,
    }))
}

/// `GET /compte`
pub(super) async fn lire(
    qui: Titulaire,
    State(state): State<AppState>,
) -> ApiResult<Json<CompteOut>> {
    etat(&state, &qui.user).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Nom {
    nom: String,
}

/// `PUT /compte/nom-utilisateur`
pub(super) async fn nommer(
    qui: Titulaire,
    State(state): State<AppState>,
    corps: Corps<Nom>,
) -> ApiResult<Json<CompteOut>> {
    let Json(demande) = corps?;
    noms::choisir(&state.db, qui.user.id, &demande.nom)
        .await?
        .map_err(ApiError::bad_request)?;
    etat(&state, &qui.user).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Changements {
    trouvable: Option<bool>,
    photo_annuaire: Option<bool>,
    messages_lus: Option<bool>,
}

/// `PATCH /compte/visibilite` : les champs donnés changent, les autres restent.
pub(super) async fn regler_visibilite(
    qui: Titulaire,
    State(state): State<AppState>,
    corps: Corps<Changements>,
) -> ApiResult<Json<CompteOut>> {
    let Json(voulu) = corps?;
    let id = qui.user.id;
    // Les refus d'abord : une demande refusée ne change rien.
    if voulu.photo_annuaire.is_some() && qui.user.organisation_id.is_none() {
        return Err(AppError::NotFound.into());
    }
    if let Some(oui) = voulu.messages_lus {
        messagerie::regler_lus(&state, id, oui).await?;
    }
    if let Some(oui) = voulu.photo_annuaire {
        annuaire::regler_photo(&state.db, id, oui).await?;
    }
    if let Some(oui) = voulu.trouvable {
        noms::regler_trouvable(&state.db, id, oui).await?;
    }
    etat(&state, &qui.user).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MotDePasse {
    actuel: String,
    nouveau: String,
}

/// `POST /compte/mot-de-passe` : tout est coupé, ce téléphone compris, puis il
/// reçoit une autorisation et des jetons neufs. Il reste connecté, et une copie
/// de ses anciens jetons ne vaut plus rien.
pub(super) async fn changer_mot_de_passe(
    qui: Titulaire,
    State(state): State<AppState>,
    corps: Corps<MotDePasse>,
) -> ApiResult<Response> {
    let Json(demande) = corps?;
    // Le site laisse une session en poser un premier ; ici, ce serait donner le
    // compte à qui a le jeton.
    if !qui.user.has_password {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "Ton compte n'a pas de mot de passe : tu te connectes avec Microsoft ou Google.",
        ));
    }
    settings::longueur_permise(&demande.nouveau).map_err(ApiError::bad_request)?;
    qui.essai(&state)?;
    if !password::est_le_sien(&state.db, qui.user.id, demande.actuel).await? {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            settings::ACTUEL_INCORRECT,
        ));
    }
    let hash = password::hash(demande.nouveau).await?;
    let mut tx = state.db.begin().await?;
    // Retiré entre-temps (autre appareil, mot de passe changé sur le site) : il
    // ne revit pas, et rien ne change.
    if !jetons::retirer(&mut *tx, qui.telephone.id, qui.user.id).await? {
        return Err(deconnecte());
    }
    let epoch = settings::poser_mot_de_passe(&mut tx, qui.user.id, &hash, "").await?;
    let paire = jetons::rouvrir(&mut tx, &qui.telephone, epoch).await?;
    tx.commit().await?;
    tracing::info!("app iPhone : mot de passe changé");
    Ok(rendre(paire))
}

#[derive(Serialize)]
pub(super) struct AppareilOut {
    id: String,
    /// `telephone` (l'app) ou `navigateur`.
    sorte: &'static str,
    nom: String,
    courant: bool,
    cree_le: String,
    vu_le: String,
}

/// `GET /appareils` : la carte « Appareils connectés » du site.
pub(super) async fn lister_appareils(
    qui: Titulaire,
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<AppareilOut>>> {
    let appareils = appareils::list(&state.db, qui.user.id, None).await?;
    Ok(Json(
        appareils
            .into_iter()
            .map(|a| {
                let (prefixe, sorte) = if a.app {
                    ("app", "telephone")
                } else {
                    ("web", "navigateur")
                };
                AppareilOut {
                    id: format!("{prefixe}-{}", a.id),
                    sorte,
                    nom: a.label,
                    courant: a.app && a.id == qui.telephone.id,
                    cree_le: iso(a.cree_le),
                    vu_le: iso(a.vu_le),
                }
            })
            .collect(),
    ))
}

/// `DELETE /appareils/{id}`. Celui d'un autre compte : 404, comme un inconnu.
pub(super) async fn retirer_appareil(
    qui: Titulaire,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    ratelimit::passer(&state.porte.retraits, &qui.user.id).map_err(ApiError::trop_d_appels)?;
    let (sorte, numero) = id
        .split_once('-')
        .and_then(|(sorte, n)| Some((sorte, n.parse::<i64>().ok()?)))
        .ok_or(AppError::NotFound)?;
    match sorte {
        "app" if numero == qui.telephone.id => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "C'est ce téléphone : pour le déconnecter, utilise « Se déconnecter ».",
            ));
        }
        "app" if jetons::retirer(&state.db, numero, qui.user.id).await? => {}
        "web" => {
            let session = appareils::session_notee(&state.db, numero, qui.user.id).await?;
            appareils::couper_session(&state.db, numero, &session).await?;
        }
        _ => return Err(AppError::NotFound.into()),
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Suppression {
    /// Le compte affiché : après une reconnexion, ce peut être un autre.
    compte: i64,
    #[serde(default)]
    mot_de_passe: String,
}

/// `POST /compte/suppression` : comme Réglages › Données › Supprimer.
pub(super) async fn supprimer(
    qui: Titulaire,
    State(state): State<AppState>,
    corps: Corps<Suppression>,
) -> ApiResult<StatusCode> {
    let Json(demande) = corps?;
    let id = qui.user.id;
    if demande.compte != id {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "Tu es connecté avec un autre compte : rien n'a été supprimé.",
        ));
    }
    if qui.user.has_password {
        qui.essai(&state)?;
    }
    let cible = suppression::target(&state, id).await?;
    let acteur = Acteur {
        id,
        a_mot_de_passe: qui.user.has_password,
        saisie: demande.mot_de_passe,
        connecte_le: Some(qui.telephone.connecte_le),
    };
    suppression::supprimer(&state, acteur, &cible)
        .await?
        .map_err(|refus| ApiError::new(StatusCode::FORBIDDEN, refus.message()))?;
    Ok(StatusCode::NO_CONTENT)
}
