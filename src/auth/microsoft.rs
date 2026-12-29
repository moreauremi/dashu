//! Connexion Microsoft Entra ID des écoles (spec du 19 décembre 2026,
//! `agent-mathieu-renaud-spec-sso-microsoft`, migration 0056).
//!
//! Une application multi-locataire, inscrite chez Rémi ; chaque école a son
//! locataire (`organisations.entra_tid`). Un seul bouton : la connexion part
//! de `{autorité}/organizations` (comptes d'école seulement, jamais `common`),
//! l'élève choisit son compte chez Microsoft. Au retour, le `tid` du jeton,
//! lu sans lui faire confiance, désigne l'école ; puis la crate vérifie tout
//! le jeton avec les métadonnées de `{autorité}/{tid}/v2.0` : elle refuse un
//! émetteur qui ne serait pas exactement celui de cette école.
//!
//! Déroulé (comme `google.rs`) : PKCE S256, `state` et `nonce` gardés en
//! session, à usage unique, 10 minutes au plus ; retour en GET (le cookie
//! `SameSite=Lax` ne partirait pas sur un POST venu de Microsoft).
//!
//! Un compte Microsoft est le couple (`tid`, `oid`), jamais l'adresse : un
//! compte existant n'est lié que depuis les Réglages, session ouverte par mot
//! de passe. Refusés : invité B2B, domaine hors de la liste de l'école,
//! `tid` d'un autre locataire. Journaux : l'organisation, le `tid` et le code
//! du refus, jamais l'adresse ni l'`oid`.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow};
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use openidconnect::core::{
    CoreAuthPrompt, CoreAuthenticationFlow, CoreClient, CoreGenderClaim, CoreJsonWebKey,
    CoreJweContentEncryptionAlgorithm, CoreJwsSigningAlgorithm, CoreProviderMetadata,
};
use openidconnect::{
    AccessToken, AdditionalClaims, AuthType, AuthUrl, AuthorizationCode, ClaimsVerificationError,
    ClientId, ClientSecret, CsrfToken, EndpointNotSet, EndpointSet, IdToken, IdTokenClaims,
    IdTokenVerifier, IssuerUrl, Nonce, OAuth2TokenResponse, PkceCodeChallenge, PkceCodeVerifier,
    RedirectUrl, RequestTokenError, Scope, TokenResponse, TokenUrl, reqwest,
};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tower_sessions::Session;

use super::partage::{COCHEE, Choix};
use super::profil_externe;
use super::session::{self, Ctx, dater, set_flash, sign_in};
use crate::AppState;
use crate::config::MicrosoftConfig;
use crate::organisations;
use crate::rejoindre::{message, prive};
use crate::web::{self, AppError, AppResult, see_other};

const FLUX: &str = "microsoft_flux";
const ATTENTE: &str = "microsoft_identite";
/// La session a été ouverte par Microsoft (« Microsoft seul », `Ctx`).
pub const PAR_MICROSOFT: &str = "par_microsoft";
/// Durée d'un aller-retour chez Microsoft, et de l'identité en attente de
/// création du compte.
const FLUX_SECONDES: i64 = 600;
/// Métadonnées et clés d'un locataire gardées 24 heures (relues plus tôt si
/// aucune clé ne correspond : rotation).
const CACHE: Duration = Duration::from_secs(24 * 3600);

const ECHEC: &str = "/login?e=microsoft";
const REFUS: &str = "/login?e=microsoft-refuse";
const EXISTE_DEJA: &str = "Un compte Survol existe déjà à cette adresse : connecte-toi avec ton mot de passe, puis lie Microsoft dans Réglages › Compte.";
const ECOLE_DOIT_AUTORISER: &str = "Ton école doit d'abord autoriser Survol dans Microsoft. En attendant, tu peux t'inscrire par e-mail avec le lien de ton école.";
const COMPLET: &str = "L'essai a atteint son nombre de comptes pour cette école. Si tu penses que c'est une erreur, préviens ton école.";
const UTILISE_MICROSOFT: &str =
    "Ton école utilise la connexion Microsoft : utilise le bouton « Se connecter avec Microsoft ».";

/// Les claims propres à Entra ID. `acct` : 0 = membre du locataire, 1 =
/// invité ; `idp` : présent quand le compte vient d'ailleurs (invité).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EntraClaims {
    pub tid: Option<String>,
    pub oid: Option<String>,
    pub acct: Option<i64>,
    pub idp: Option<String>,
}
impl AdditionalClaims for EntraClaims {}

pub type EntraIdTokenClaims = IdTokenClaims<EntraClaims, CoreGenderClaim>;
type EntraIdToken = IdToken<
    EntraClaims,
    CoreGenderClaim,
    CoreJweContentEncryptionAlgorithm,
    CoreJwsSigningAlgorithm,
>;

/// Une identité Microsoft vérifiée, prête à désigner un compte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identite {
    pub tid: String,
    pub oid: String,
    /// Adresse canonique (`organisations::adresse_canonique`) : `email` s'il
    /// est présent, sinon `preferred_username`.
    pub email: String,
}

/// Pourquoi une identité Microsoft, au jeton pourtant valide, est refusée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refus {
    /// `tid` absent ou différent de celui de l'école.
    Locataire,
    /// `iss` n'est pas l'émetteur du locataire de l'école.
    Emetteur,
    /// `oid` absent ou vide.
    Oid,
    /// Invité B2B : `acct` absent ou ≠ 0, `idp` ≠ `iss`, ou `#EXT#`.
    Invite,
    /// Une adresse hors des domaines exacts de l'école.
    Domaine,
    /// Ni `email` ni `preferred_username`.
    SansAdresse,
}

impl Refus {
    /// Le code court des journaux.
    pub fn code(self) -> &'static str {
        match self {
            Refus::Locataire => "locataire",
            Refus::Emetteur => "emetteur",
            Refus::Oid => "oid",
            Refus::Invite => "invite",
            Refus::Domaine => "domaine",
            Refus::SansAdresse => "sans_adresse",
        }
    }
}

/// Règles de l'école sur un jeton dont la signature, l'émetteur, l'audience,
/// l'expiration et le `nonce` sont déjà vérifiés par la crate. Fermé par
/// défaut : un claim absent est un refus.
pub fn verifier_identite(
    claims: &EntraIdTokenClaims,
    autorite: &str,
    tid: &str,
    domaines: &[String],
) -> Result<Identite, Refus> {
    let extra = claims.additional_claims();
    if extra.tid.as_deref() != Some(tid) {
        return Err(Refus::Locataire);
    }
    let emetteur = format!("{autorite}/{tid}/v2.0");
    if claims.issuer().as_str() != emetteur {
        return Err(Refus::Emetteur);
    }
    let oid = extra
        .oid
        .as_deref()
        .map(str::trim)
        .filter(|oid| !oid.is_empty())
        .ok_or(Refus::Oid)?;
    if extra.acct != Some(0) || extra.idp.as_deref().is_some_and(|idp| idp != emetteur) {
        return Err(Refus::Invite);
    }
    let preferred = claims.preferred_username().map(|u| u.as_str());
    if preferred.is_some_and(|u| u.to_ascii_uppercase().contains("#EXT#")) {
        return Err(Refus::Invite);
    }
    let email = claims.email().map(|e| e.as_str());
    let accepte = |adresse: &str| {
        let canon = organisations::adresse_canonique(adresse).ok_or(Refus::Domaine)?;
        let domaine = canon.rsplit_once('@').map(|(_, d)| d).unwrap_or_default();
        if domaines.iter().any(|d| d.eq_ignore_ascii_case(domaine)) {
            Ok(canon)
        } else {
            Err(Refus::Domaine)
        }
    };
    let preferred = preferred.map(accepte).transpose()?;
    let email = email.map(accepte).transpose()?;
    let email = email.or(preferred).ok_or(Refus::SansAdresse)?;
    Ok(Identite {
        tid: tid.to_string(),
        oid: oid.to_string(),
        email,
    })
}

/// Le client du départ et de l'échange du code, sur `organizations`.
type ClientOrganisations = CoreClient<
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointSet,
    EndpointNotSet,
>;

pub struct MicrosoftOidc {
    client_id: ClientId,
    client_secret: ClientSecret,
    redirect_url: RedirectUrl,
    authority: String,
    /// Départ et échange du code seulement. Son jeu de clés est vide : il ne
    /// vérifie jamais un jeton (c'est le client du locataire qui le fait).
    organisations: ClientOrganisations,
    /// La photo du compte connecté chez Microsoft Graph (`User.Read`).
    photo_graph: url::Url,
    http: reqwest::Client,
    /// Métadonnées de chaque locataire, avec l'heure de leur lecture.
    cache: Mutex<HashMap<String, (Instant, CoreProviderMetadata)>>,
}

/// Ce qu'on garde en session entre le départ chez Microsoft et le retour.
#[derive(Serialize, Deserialize)]
struct Flux {
    state: String,
    nonce: String,
    pkce_verifier: String,
    /// L'école attendue (lien de l'école, Réglages) ; `None` : le bouton de
    /// la page de connexion, l'école vient du `tid` du jeton.
    organisation_id: Option<i64>,
    /// `Some(compte)` : liaison demandée depuis les Réglages par ce compte.
    lier: Option<i64>,
    cree_le: i64,
    /// « Ordinateur partagé », coché au départ.
    #[serde(default)]
    partage: bool,
}

/// Identité vérifiée sans compte : la page « Créer ton compte » l'attend.
#[derive(Serialize, Deserialize)]
struct Attente {
    organisation_id: i64,
    identite: Identite,
    cree_le: i64,
    /// `auth_time`, si Microsoft le donne (voir `session::dater`).
    #[serde(default)]
    connecte_le: Option<i64>,
    /// Prénom, nom et photo (JPEG déjà relu) pour pré-remplir le profil.
    #[serde(default)]
    profil: ProfilRecu,
    /// Le choix du départ ([`Flux`]) : la page le montre, son envoi décide.
    #[serde(default)]
    partage: bool,
}

/// Ce que Microsoft donne pour pré-remplir le profil (`profil_externe`).
#[derive(Default, Serialize, Deserialize)]
struct ProfilRecu {
    prenom: Option<String>,
    nom: Option<String>,
    photo: Option<Vec<u8>>,
}

impl MicrosoftOidc {
    pub fn new(config: &MicrosoftConfig, base_url: &str) -> anyhow::Result<Arc<Self>> {
        let http = reqwest::ClientBuilder::new()
            // Suivre les redirections exposerait à des attaques SSRF.
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()?;
        let authority = config.authority.trim_end_matches('/').to_string();
        let client_id = ClientId::new(config.client_id.clone());
        let client_secret = ClientSecret::new(config.client_secret.clone());
        let redirect_url = RedirectUrl::new(format!("{base_url}/auth/microsoft/callback"))
            .context("BASE_URL invalide")?;
        // `organizations` : les comptes d'école de tout locataire, jamais les
        // comptes personnels (`common` les laisserait passer).
        let depart = format!("{authority}/organizations");
        let organisations = CoreClient::new(
            client_id.clone(),
            IssuerUrl::new(format!("{depart}/v2.0"))?,
            Default::default(),
        )
        .set_client_secret(client_secret.clone())
        .set_auth_uri(AuthUrl::new(format!("{depart}/oauth2/v2.0/authorize"))?)
        .set_token_uri(TokenUrl::new(format!("{depart}/oauth2/v2.0/token"))?)
        .set_redirect_uri(redirect_url.clone())
        // Le secret dans le corps de la requête, comme le montre Microsoft.
        .set_auth_type(AuthType::RequestBody);
        Ok(Arc::new(Self {
            client_id,
            client_secret,
            redirect_url,
            authority,
            organisations,
            photo_graph: url::Url::parse(&format!(
                "{}/v1.0/me/photo/$value",
                config.graph.trim_end_matches('/')
            ))?,
            http,
            cache: Mutex::default(),
        }))
    }

    /// Métadonnées du locataire : `{autorité}/{tid}/v2.0/.well-known/…`. La
    /// crate refuse un `issuer` différent de l'adresse demandée.
    async fn metadata(&self, tid: &str, relire: bool) -> anyhow::Result<CoreProviderMetadata> {
        if !organisations::tid_valable(tid) {
            anyhow::bail!("locataire invalide");
        }
        if !relire
            && let Some((lu, meta)) = self.cache.lock().await.get(tid)
            && lu.elapsed() < CACHE
        {
            return Ok(meta.clone());
        }
        let issuer = IssuerUrl::new(format!("{}/{tid}/v2.0", self.authority))?;
        let meta = CoreProviderMetadata::discover_async(issuer, &self.http)
            .await
            .map_err(|e| anyhow!("découverte OpenID Connect : {e}"))?;
        self.cache
            .lock()
            .await
            .insert(tid.to_string(), (Instant::now(), meta.clone()));
        Ok(meta)
    }

    fn client(
        &self,
        meta: CoreProviderMetadata,
    ) -> CoreClient<
        openidconnect::EndpointSet,
        openidconnect::EndpointNotSet,
        openidconnect::EndpointNotSet,
        openidconnect::EndpointNotSet,
        openidconnect::EndpointMaybeSet,
        openidconnect::EndpointMaybeSet,
    > {
        CoreClient::from_provider_metadata(
            meta,
            self.client_id.clone(),
            Some(self.client_secret.clone()),
        )
        .set_redirect_uri(self.redirect_url.clone())
        // Le secret dans le corps de la requête, comme le montre Microsoft.
        .set_auth_type(AuthType::RequestBody)
    }

    /// L'adresse de Microsoft vers laquelle envoyer le navigateur, et le flux
    /// à garder en session.
    fn depart(
        &self,
        organisation_id: Option<i64>,
        lier: Option<i64>,
        reconnecter: bool,
        partage: bool,
    ) -> (String, Flux) {
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let demande = self
            .organisations
            .authorize_url(
                CoreAuthenticationFlow::AuthorizationCode,
                CsrfToken::new_random,
                Nonce::new_random,
            )
            // `profile` donne `oid` et `preferred_username` ; rien d'autre.
            .add_scope(Scope::new("profile".into()))
            .add_scope(Scope::new("email".into()))
            // La photo du profil, par Microsoft Graph (`/me/photo`).
            .add_scope(Scope::new("User.Read".into()))
            .set_pkce_challenge(challenge);
        // PC partagés des écoles : toujours choisir le compte. Pour une
        // reconnexion demandée, Microsoft redemande aussi le mot de passe.
        let demande = if reconnecter {
            demande
                .add_prompt(CoreAuthPrompt::Login)
                .set_max_age(Duration::ZERO)
        } else {
            demande.add_prompt(CoreAuthPrompt::SelectAccount)
        };
        let (url, state, nonce) = demande.url();
        (
            url.to_string(),
            Flux {
                state: state.secret().clone(),
                nonce: nonce.secret().clone(),
                pkce_verifier: verifier.secret().clone(),
                organisation_id,
                lier,
                cree_le: crate::time::now(),
                partage,
            },
        )
    }

    /// Échange le code (sur `organizations`) contre le jeton d'identité, pas
    /// encore vérifié, et le jeton d'accès à Graph (photo seulement).
    async fn echanger(
        &self,
        flux: &Flux,
        code: String,
    ) -> anyhow::Result<(EntraIdToken, AccessToken)> {
        let tokens = self
            .organisations
            .exchange_code(AuthorizationCode::new(code))
            .set_pkce_verifier(PkceCodeVerifier::new(flux.pkce_verifier.clone()))
            .request_async(&self.http)
            .await
            .map_err(|e| match e {
                // Le code seulement, jamais `error_description` (texte reçu).
                RequestTokenError::ServerResponse(r) => {
                    anyhow!("échange du code : {}", code_connu(r.error().as_ref()))
                }
                e => anyhow!("échange du code : {e}"),
            })?;
        let jeton = tokens
            .id_token()
            .context("Microsoft n'a pas renvoyé de jeton d'identité")?
            .to_string()
            .parse()
            .map_err(|e| anyhow!("jeton d'identité illisible : {e}"))?;
        Ok((jeton, tokens.access_token().clone()))
    }

    /// Le prénom et le nom du jeton (claims `given_name`, `family_name`) et
    /// la photo de Graph. Appelé seulement après la vérification du jeton.
    async fn profil(&self, claims: &EntraIdTokenClaims, acces: &AccessToken) -> ProfilRecu {
        let texte = |claim: Option<&str>| claim.filter(|v| !v.is_empty()).map(str::to_owned);
        ProfilRecu {
            prenom: texte(
                claims
                    .given_name()
                    .and_then(|n| n.get(None))
                    .map(|n| n.as_str()),
            ),
            nom: texte(
                claims
                    .family_name()
                    .and_then(|n| n.get(None))
                    .map(|n| n.as_str()),
            ),
            photo: profil_externe::photo_ou_rien(
                &self.http,
                "microsoft",
                self.photo_graph.clone(),
                Some(acces.secret()),
            )
            .await,
        }
    }

    /// Vérifie le jeton avec les métadonnées du locataire `tid` (celui de
    /// l'école) : la crate juge la signature RS256, l'émetteur
    /// `{autorité}/{tid}/v2.0`, l'audience, l'expiration et le nonce. Une clé
    /// inconnue fait relire les clés une fois (rotation).
    async fn verifier(
        &self,
        jeton: &EntraIdToken,
        tid: &str,
        nonce: &str,
    ) -> anyhow::Result<EntraIdTokenClaims> {
        let meta = self.metadata(tid, false).await?;
        match self.verifier_avec(meta, jeton, nonce) {
            Err(ClaimsVerificationError::SignatureVerification(_)) => {
                let meta = self.metadata(tid, true).await?;
                self.verifier_avec(meta, jeton, nonce)
                    .map_err(|e| anyhow!("jeton d'identité invalide : {e}"))
            }
            other => other.map_err(|e| anyhow!("jeton d'identité invalide : {e}")),
        }
    }

    /// La vérification de la crate avec ces métadonnées (RS256 seul).
    fn verifier_avec(
        &self,
        meta: CoreProviderMetadata,
        jeton: &EntraIdToken,
        nonce: &str,
    ) -> Result<EntraIdTokenClaims, ClaimsVerificationError> {
        let client = self.client(meta);
        let verifier = client
            .id_token_verifier()
            .set_allowed_algs([CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256]);
        jeton
            .claims(&verifier, &Nonce::new(nonce.to_string()))
            .cloned()
    }
}

/// Le `tid` qu'annonce le jeton, lu **sans** le vérifier (lecteur sans
/// vérification de la crate) : il ne sert qu'à choisir l'école, dont le
/// locataire vérifie ensuite tout le jeton. `Ok(None)` : absent ou pas un
/// GUID. `Err` : jeton illisible ou expiré.
fn tid_annonce(jeton: &EntraIdToken) -> Result<Option<String>, ClaimsVerificationError> {
    let lecteur = IdTokenVerifier::<CoreJsonWebKey>::new_insecure_without_verification();
    let claims = jeton.claims(&lecteur, |_: Option<&Nonce>| Ok(()))?;
    Ok(claims
        .additional_claims()
        .tid
        .clone()
        // Le locataire des comptes personnels n'est jamais celui d'une école.
        .filter(|tid| {
            organisations::tid_valable(tid) && tid != organisations::TID_COMPTES_PERSONNELS
        }))
}

/// Une école ouverte qui a un locataire Microsoft.
struct Ecole {
    id: i64,
    nom: String,
    tid: String,
}

async fn ecole(db: &sqlx::SqlitePool, organisation_id: i64) -> sqlx::Result<Option<Ecole>> {
    let row: Option<(i64, String, String)> = sqlx::query_as(
        "SELECT id, nom, entra_tid FROM organisations
          WHERE id = ? AND closed_at IS NULL AND entra_tid IS NOT NULL",
    )
    .bind(organisation_id)
    .fetch_optional(db)
    .await?;
    Ok(row.map(|(id, nom, tid)| Ecole { id, nom, tid }))
}

/// L'école ouverte de ce locataire (bouton de la page de connexion). Deux
/// écoles ouvertes sur un même locataire : aucune, on ne choisit pas.
async fn ecole_du_locataire(db: &sqlx::SqlitePool, tid: &str) -> sqlx::Result<Option<Ecole>> {
    let mut rows: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT id, nom, entra_tid FROM organisations
          WHERE entra_tid = ? AND closed_at IS NULL LIMIT 2",
    )
    .bind(tid)
    .fetch_all(db)
    .await?;
    Ok(match rows.pop() {
        Some((id, nom, tid)) if rows.is_empty() => Some(Ecole { id, nom, tid }),
        _ => None,
    })
}

/// Le bouton « Se connecter avec Microsoft » de la page de connexion :
/// Microsoft configuré, et au moins une école ouverte liée à un locataire.
pub async fn bouton_connexion(state: &AppState) -> sqlx::Result<bool> {
    if state.microsoft.is_none() {
        return Ok(false);
    }
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM organisations
                         WHERE entra_tid IS NOT NULL AND closed_at IS NULL)",
    )
    .fetch_one(&state.db)
    .await
}

/// Le bouton Microsoft existe pour cette école.
pub async fn ecole_microsoft(state: &AppState, organisation_id: i64) -> AppResult<bool> {
    Ok(state.microsoft.is_some() && ecole(&state.db, organisation_id).await?.is_some())
}

/// Réglages › Compte : `Some(lié)` pour un compte d'une école qui a
/// Microsoft, `None` sinon (pas de carte).
pub async fn etat_liaison(
    state: &AppState,
    user: &super::session::User,
) -> AppResult<Option<bool>> {
    let Some(organisation) = user.organisation_id else {
        return Ok(None);
    };
    if !ecole_microsoft(state, organisation).await? {
        return Ok(None);
    }
    let lie: bool = sqlx::query_scalar("SELECT entra_oid IS NOT NULL FROM users WHERE id = ?")
        .bind(user.id)
        .fetch_one(&state.db)
        .await?;
    Ok(Some(lie))
}

/// « Microsoft seul » est actif pour cette école.
pub async fn microsoft_seul(db: &sqlx::SqlitePool, organisation_id: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT microsoft_seul <> 0 AND entra_tid IS NOT NULL FROM organisations WHERE id = ?",
    )
    .bind(organisation_id)
    .fetch_optional(db)
    .await
    .map(|seul: Option<bool>| seul.unwrap_or(false))
}

async fn domaines(db: &sqlx::SqlitePool, organisation_id: i64) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar("SELECT domaine FROM organisation_domaines WHERE organisation_id = ?")
        .bind(organisation_id)
        .fetch_all(db)
        .await
}

/// Une page qui porte un bouton Microsoft : son formulaire part chez Microsoft
/// par une redirection, que la CSP doit laisser passer. Elle ne vaut que pour
/// un document chargé en entier, pas pour une page posée par htmx.
pub fn avec_depart(state: &AppState, mut page: Response) -> Response {
    if let Some(microsoft) = &state.microsoft
        && let Ok(url) = url::Url::parse(&microsoft.authority)
        && let Ok(value) = HeaderValue::from_str(&web::headers::csp_with_form_origin(
            &url.origin().ascii_serialization(),
        ))
    {
        page.headers_mut()
            .insert(header::CONTENT_SECURITY_POLICY, value);
    }
    page
}

/// Part chez Microsoft : le flux va en session, le navigateur chez Microsoft.
async fn partir(
    state: &AppState,
    session: &Session,
    organisation_id: Option<i64>,
    lier: Option<i64>,
    partage: bool,
) -> AppResult<Response> {
    let Some(microsoft) = &state.microsoft else {
        return Err(AppError::NotFound);
    };
    let reconnecter = super::reconnexion_demandee(session).await?;
    let (url, flux) = microsoft.depart(organisation_id, lier, reconnecter, partage);
    session.insert(FLUX, flux).await?;
    Ok(see_other(&url))
}

/// `POST /auth/microsoft` (page de connexion) : un seul bouton, l'élève
/// choisit son compte chez Microsoft, l'école se trouve au retour.
pub async fn depart_connexion(
    State(state): State<AppState>,
    session: Session,
    axum::Form(choix): axum::Form<Choix>,
) -> AppResult<Response> {
    partir(&state, &session, None, None, choix.coche()).await
}

/// `POST /rejoindre/<jeton>/microsoft` : l'école est celle du lien.
pub async fn depart_rejoindre(
    State(state): State<AppState>,
    session: Session,
    Path(jeton): Path<String>,
    axum::Form(choix): axum::Form<Choix>,
) -> AppResult<Response> {
    let lien = organisations::lien_trouver(&state.db, &jeton, crate::time::now())
        .await?
        .ok_or(AppError::NotFound)?;
    let ecole = ecole(&state.db, lien.organisation_id)
        .await?
        .ok_or(AppError::NotFound)?;
    partir(&state, &session, Some(ecole.id), None, choix.coche()).await
}

/// `POST /settings/microsoft/lier` : un compte d'école connecté par mot de
/// passe lie son compte Microsoft. Le retour vérifie tout.
pub async fn depart_liaison(
    ctx: Ctx,
    State(state): State<AppState>,
    session: Session,
) -> AppResult<Response> {
    let organisation = ctx.user.organisation_id.ok_or(AppError::NotFound)?;
    let ecole = ecole(&state.db, organisation)
        .await?
        .ok_or(AppError::NotFound)?;
    // La session ne change pas : partagée, elle le reste.
    partir(&state, &session, Some(ecole.id), Some(ctx.user.id), false).await
}

#[derive(Deserialize)]
pub struct RetourQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

/// Le code d'erreur du retour, pour les journaux : un code connu
/// (OAuth 2.0 et OpenID Connect), sinon « autre ». Jamais le texte reçu tel
/// quel (il vient du navigateur).
fn code_connu(error: &str) -> &'static str {
    const CONNUS: [&str; 13] = [
        "access_denied",
        "consent_required",
        "interaction_required",
        "login_required",
        "account_selection_required",
        "invalid_request",
        "invalid_client",
        "invalid_grant",
        "invalid_scope",
        "unauthorized_client",
        "unsupported_response_type",
        "server_error",
        "temporarily_unavailable",
    ];
    CONNUS
        .into_iter()
        .find(|code| *code == error)
        .unwrap_or("autre")
}

/// `GET /auth/microsoft/callback`
pub async fn retour(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<RetourQuery>,
) -> AppResult<Response> {
    let Some(microsoft) = &state.microsoft else {
        return Err(AppError::NotFound);
    };
    // Le flux est à usage unique : on le retire de la session quoi qu'il arrive.
    let flux = session.remove::<Flux>(FLUX).await?;
    if flux.as_ref().is_some_and(|flux| flux.partage) {
        session.insert(COCHEE, true).await?;
    }
    if let Some(error) = query.error.as_deref() {
        let consentement = matches!(error, "access_denied" | "consent_required")
            || query
                .error_description
                .as_deref()
                .is_some_and(|d| d.contains("AADSTS65001"));
        tracing::warn!(code = code_connu(error), "retour Microsoft en erreur");
        if consentement {
            return Ok(message(
                StatusCode::OK,
                "Autorisation de l'école",
                ECOLE_DOIT_AUTORISER,
                true,
            ));
        }
        return Ok(see_other(ECHEC));
    }
    let (Some(flux), Some(code), Some(rendu)) = (flux, query.code, query.state) else {
        return Ok(see_other(ECHEC));
    };
    if rendu != flux.state || crate::time::now() - flux.cree_le > FLUX_SECONDES {
        tracing::warn!("retour Microsoft : state inattendu ou flux expiré");
        return Ok(see_other(ECHEC));
    }
    let lu = microsoft
        .echanger(&flux, code)
        .await
        .and_then(|(jeton, acces)| {
            let tid =
                tid_annonce(&jeton).map_err(|e| anyhow!("jeton d'identité invalide : {e}"))?;
            Ok((jeton, acces, tid))
        });
    let (jeton, acces, tid) = match lu {
        Ok(lu) => lu,
        Err(error) => {
            tracing::warn!(
                error = format!("{error:#}"),
                "échec de la connexion Microsoft"
            );
            return Ok(see_other(ECHEC));
        }
    };
    // Le `tid` (non vérifié) désigne l'école : celle du flux s'il en attend
    // une, sinon la seule école ouverte de ce locataire. Elle est relue :
    // fermée ou locataire changé entre-temps, refus.
    let ecole = match (flux.organisation_id, &tid) {
        (_, None) => None,
        (Some(id), Some(tid)) => ecole(&state.db, id).await?.filter(|e| &e.tid == tid),
        (None, Some(tid)) => ecole_du_locataire(&state.db, tid).await?,
    };
    let Some(ecole) = ecole else {
        tracing::warn!(
            code = Refus::Locataire.code(),
            "connexion Microsoft refusée"
        );
        return Ok(see_other(REFUS));
    };
    let claims = match microsoft.verifier(&jeton, &ecole.tid, &flux.nonce).await {
        Ok(claims) => claims,
        Err(error) => {
            tracing::warn!(
                error = format!("{error:#}"),
                "échec de la connexion Microsoft"
            );
            return Ok(see_other(ECHEC));
        }
    };
    let domaines = domaines(&state.db, ecole.id).await?;
    let identite = match verifier_identite(&claims, &microsoft.authority, &ecole.tid, &domaines) {
        Ok(identite) => identite,
        Err(refus) => {
            tracing::warn!(code = refus.code(), "connexion Microsoft refusée");
            return Ok(see_other(REFUS));
        }
    };

    let connecte_le = claims.auth_time().map(|le| le.timestamp());

    if let Some(compte) = flux.lier {
        return lier(&state, &session, &ecole, compte, &identite).await;
    }

    // Compte déjà lié : par (tid, oid), jamais par l'adresse.
    let lie: Option<(i64, Option<i64>, String)> = sqlx::query_as(
        "SELECT id, organisation_id, email FROM users WHERE entra_tid = ? AND entra_oid = ?",
    )
    .bind(&identite.tid)
    .bind(&identite.oid)
    .fetch_optional(&state.db)
    .await?;
    if let Some((user_id, organisation_id, email)) = lie {
        if organisation_id != Some(ecole.id) || !state.adresse_permise(&email).await? {
            tracing::warn!(code = "compte", "connexion Microsoft refusée");
            return Ok(see_other(REFUS));
        }
        // Profil encore vide : pré-rempli (sans jamais bloquer la connexion).
        let complete = match profil_externe::a_completer(&state.db, user_id).await {
            Ok(true) => {
                let p = microsoft.profil(&claims, &acces).await;
                let (prenom, nom) = (p.prenom.as_deref(), p.nom.as_deref());
                profil_externe::completer(&state.db, user_id, prenom, nom, p.photo).await
            }
            other => other.map(|_| ()),
        };
        if let Err(error) = complete {
            tracing::warn!(error = %error, "profil Microsoft non pré-rempli");
        }
        sign_in(&state, &session, user_id, flux.partage).await?;
        dater(&session, connecte_le).await?;
        session.insert(PAR_MICROSOFT, true).await?;
        tracing::info!("connexion Microsoft");
        return Ok(see_other(&super::after_sign_in(&session).await?));
    }

    // Une adresse qui a déjà un compte : jamais de rattachement automatique.
    let existe: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE email = ?)")
        .bind(&identite.email)
        .fetch_one(&state.db)
        .await?;
    if existe {
        return Ok(message(
            StatusCode::OK,
            "Compte existant",
            EXISTE_DEJA,
            true,
        ));
    }
    let now = crate::time::now();
    if crate::empreintes::refusee(&mut *state.db.acquire().await?, &identite.email, now).await? {
        return Ok(message(
            StatusCode::OK,
            crate::empreintes::TITRE,
            crate::empreintes::REFUS,
            false,
        ));
    }
    session
        .insert(
            ATTENTE,
            Attente {
                organisation_id: ecole.id,
                identite,
                cree_le: crate::time::now(),
                connecte_le,
                profil: microsoft.profil(&claims, &acces).await,
                partage: flux.partage,
            },
        )
        .await?;
    Ok(see_other("/auth/microsoft/creer"))
}

/// Liaison depuis les Réglages : la preuve est la session ouverte par mot de
/// passe, pas l'adresse. Même organisation, compte pas encore lié, couple
/// libre, et l'adresse du jeton est celle du compte.
async fn lier(
    state: &AppState,
    session: &Session,
    ecole: &Ecole,
    compte: i64,
    identite: &Identite,
) -> AppResult<Response> {
    if session::compte(state, session).await?.map(|c| c.user.id) != Some(compte) {
        return Ok(see_other(ECHEC));
    }
    if crate::signalements::suspendu(&state.db, compte).await? {
        return Ok(see_other(crate::signalements::SUSPENDU));
    }
    let user: Option<(Option<i64>, String, bool)> = sqlx::query_as(
        "SELECT organisation_id, email, entra_oid IS NOT NULL FROM users WHERE id = ?",
    )
    .bind(compte)
    .fetch_optional(&state.db)
    .await?;
    let erreur = match user {
        Some((organisation, _, _)) if organisation != Some(ecole.id) => {
            Some("Ce compte Microsoft n'est pas celui de ton école.")
        }
        Some((_, _, true)) => Some("Un compte Microsoft est déjà lié à ton compte."),
        Some((_, email, _))
            if organisations::adresse_canonique(&email).as_deref()
                != Some(identite.email.as_str()) =>
        {
            Some("Ce compte Microsoft n'a pas la même adresse e-mail que ton compte Survol.")
        }
        Some(_) => None,
        None => return Err(AppError::NotFound),
    };
    if let Some(erreur) = erreur {
        set_flash(session, "error", erreur).await?;
        return Ok(see_other("/settings/compte"));
    }
    let fait = sqlx::query(
        "UPDATE users SET entra_tid = ?, entra_oid = ?
          WHERE id = ? AND organisation_id = ? AND entra_oid IS NULL",
    )
    .bind(&identite.tid)
    .bind(&identite.oid)
    .bind(compte)
    .bind(ecole.id)
    .execute(&state.db)
    .await;
    match fait {
        Ok(done) if done.rows_affected() == 1 => {
            session.insert(PAR_MICROSOFT, true).await?;
            tracing::info!("compte Microsoft lié");
            if let Some(app) = crate::appli::connexion::suite(session).await? {
                return Ok(see_other(app));
            }
            set_flash(session, "ok", "Compte Microsoft lié").await?;
        }
        Ok(_) => {
            set_flash(
                session,
                "error",
                "Un compte Microsoft est déjà lié à ton compte.",
            )
            .await?
        }
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            set_flash(
                session,
                "error",
                "Ce compte Microsoft est déjà lié à un autre compte Survol.",
            )
            .await?;
        }
        Err(error) => return Err(error.into()),
    }
    Ok(see_other("/settings/compte"))
}

#[derive(Template)]
#[template(path = "microsoft/creer.html")]
struct CreerPage<'a> {
    csrf: &'a str,
    ecole: &'a str,
    email: &'a str,
    /// Nom d'utilisateur proposé, ou celui qui vient d'être saisi.
    username: &'a str,
    /// Le groupe de la classe, où le compte entrera.
    groupe: Option<String>,
    error: Option<&'a str>,
    partage: bool,
}

/// L'identité en attente, si elle a moins de 10 minutes, et le nom de son
/// école (ouverte, au même locataire).
async fn attente(state: &AppState, session: &Session) -> AppResult<(Attente, Ecole)> {
    let attente = session
        .get::<Attente>(ATTENTE)
        .await?
        .filter(|a| crate::time::now() - a.cree_le <= FLUX_SECONDES)
        .ok_or(AppError::NotFound)?;
    let ecole = ecole(&state.db, attente.organisation_id)
        .await?
        .filter(|e| e.tid == attente.identite.tid)
        .ok_or(AppError::NotFound)?;
    Ok((attente, ecole))
}

/// Prénom et nom donnés par Microsoft (vides s'il n'en donne pas) : le nom
/// d'utilisateur proposé en vient, jamais de l'adresse.
fn prenom_nom(attente: &Attente) -> (&str, &str) {
    (
        attente.profil.prenom.as_deref().unwrap_or_default(),
        attente.profil.nom.as_deref().unwrap_or_default(),
    )
}

/// `GET /auth/microsoft/creer`
pub async fn creer_page(State(state): State<AppState>, session: Session) -> AppResult<Response> {
    let (attente, ecole) = attente(&state, &session).await?;
    let csrf = super::csrf_anonyme(&session).await?;
    let (prenom, nom) = prenom_nom(&attente);
    let username = crate::noms::proposer_ecole(&state.db, prenom, nom).await?;
    Ok(prive(
        StatusCode::OK,
        web::html(CreerPage {
            csrf: &csrf,
            ecole: &ecole.nom,
            email: &attente.identite.email,
            username: &username,
            groupe: organisations::groupe_nom(&state.db, ecole.id).await?,
            error: None,
            partage: attente.partage,
        }),
    ))
}

#[derive(Deserialize)]
pub struct CreerForm {
    /// Nom d'utilisateur ; vide : celui qu'on propose (prénom.nom, jamais l'adresse).
    #[serde(default)]
    username: String,
    adulte: Option<String>,
    cgu: Option<String>,
    partage: Option<String>,
}

/// `POST /auth/microsoft/creer` : le compte naît comme par le lien
/// (`rejoindre::confirmer`), sans mot de passe, avec (`tid`, `oid`).
pub async fn creer(
    State(state): State<AppState>,
    session: Session,
    axum::Form(form): axum::Form<CreerForm>,
) -> AppResult<Response> {
    let (attente, ecole) = attente(&state, &session).await?;
    if state.config.from_env.allowed_emails {
        return Err(AppError::Unavailable(
            "Les inscriptions ne sont pas ouvertes sur ce serveur.".into(),
        ));
    }
    let (prenom, nom_civil) = prenom_nom(&attente);
    let nom =
        crate::noms::a_la_creation_ecole(&state.db, &form.username, prenom, nom_civil).await?;
    let erreur = if form.adulte.is_none() || form.cgu.is_none() {
        Some("Coche les deux cases pour continuer.")
    } else {
        nom.as_ref().err().copied()
    };
    if let Some(error) = erreur {
        let csrf = super::csrf_anonyme(&session).await?;
        return Ok(prive(
            StatusCode::BAD_REQUEST,
            web::html(CreerPage {
                csrf: &csrf,
                ecole: &ecole.nom,
                email: &attente.identite.email,
                username: &form.username,
                groupe: organisations::groupe_nom(&state.db, ecole.id).await?,
                error: Some(error),
                partage: form.partage.is_some(),
            }),
        ));
    }
    let nom = nom.expect("un refus du nom a déjà renvoyé la page");
    let Identite { tid, oid, email } = &attente.identite;
    let now = crate::time::now();
    // La page « Créer ton compte » a pu s'ouvrir avant la suppression. Lu
    // hors de la transaction : une lecture avant sa première écriture la
    // ferait échouer (« database is locked ») quand toute une classe s'inscrit.
    if crate::empreintes::refusee(&mut *state.db.acquire().await?, email, now).await? {
        return Ok(message(
            StatusCode::OK,
            crate::empreintes::TITRE,
            crate::empreintes::REFUS,
            false,
        ));
    }
    let mut tx = state.db.begin().await?;
    // Écriture d'abord : la transaction prend le verrou tout de suite, deux
    // créations simultanées ne comptent pas la même dernière place. Le
    // déclencheur de 0056 refuse un `tid` qui n'est plus celui de l'école.
    let insert = sqlx::query(
        // `session_epoch` au hasard : voir `auth::set_password`.
        "INSERT INTO users (email, created_at, session_epoch, organisation_id,
                            adult_confirmed_at, terms_accepted_at, entra_tid, entra_oid)
         VALUES (?, ?, 1 + abs(random() % 1000000000000), ?, ?, ?, ?, ?)",
    )
    .bind(email)
    .bind(now)
    .bind(ecole.id)
    .bind(now)
    .bind(now)
    .bind(tid)
    .bind(oid)
    .execute(&mut *tx)
    .await;
    let user = match insert {
        Ok(done) => done.last_insert_rowid(),
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            return Ok(message(
                StatusCode::OK,
                "Compte existant",
                "Ce compte existe déjà : connecte-toi.",
                true,
            ));
        }
        Err(error) => return Err(error.into()),
    };
    // Relu sous le verrou : école ouverte, domaine toujours accepté, place.
    let (ouverte, plein): (bool, bool) = sqlx::query_as(
        "SELECT closed_at IS NULL AND entra_tid IS ?,
                (SELECT count(*) FROM users u WHERE u.organisation_id = o.id) > o.max_comptes
           FROM organisations o WHERE o.id = ?",
    )
    .bind(tid)
    .bind(ecole.id)
    .fetch_one(&mut *tx)
    .await?;
    if !ouverte || !organisations::domaine_accepte(&mut *tx, ecole.id, email).await? {
        // La transaction s'annule : rien n'est créé.
        return Err(AppError::NotFound);
    }
    if plein {
        return Ok(message(StatusCode::OK, "Essai complet", COMPLET, false));
    }
    // Pris à l'instant par un autre compte : la transaction s'annule.
    if !crate::noms::poser_a_la_creation(&mut tx, user, &nom, &form.username).await? {
        // La page se refait sur d'autres connexions : celle-ci se libère d'abord.
        tx.rollback().await?;
        let csrf = super::csrf_anonyme(&session).await?;
        return Ok(prive(
            StatusCode::BAD_REQUEST,
            web::html(CreerPage {
                csrf: &csrf,
                ecole: &ecole.nom,
                email,
                username: &form.username,
                groupe: organisations::groupe_nom(&state.db, ecole.id).await?,
                error: Some(crate::noms::REFUS),
                partage: form.partage.is_some(),
            }),
        ));
    }
    crate::files::quota::write_cap(
        &mut tx,
        user,
        email,
        None,
        Some(organisations::QUOTA_OCTETS),
    )
    .await?;
    crate::instance::allow(&mut *tx, email, None).await?;
    tx.commit().await?;
    organisations::entrer_dans_le_groupe(&state.db, ecole.id, user).await;
    session.remove::<Attente>(ATTENTE).await?;
    let ProfilRecu { prenom, nom, photo } = attente.profil;
    if let Err(error) =
        profil_externe::completer(&state.db, user, prenom.as_deref(), nom.as_deref(), photo).await
    {
        tracing::warn!(error = %error, "profil Microsoft non pré-rempli");
    }

    tracing::info!("compte créé par Microsoft");
    sign_in(&state, &session, user, form.partage.is_some()).await?;
    dater(&session, attente.connecte_le).await?;
    session.insert(PAR_MICROSOFT, true).await?;
    Ok(see_other(&super::after_sign_in(&session).await?))
}

/// `GET /auth/microsoft/consentement` : retour de l'`adminconsent`. Une
/// page fixe, qui ne lit aucun paramètre (`tenant` peut être forgé).
pub async fn consentement() -> Response {
    message(
        StatusCode::OK,
        "Autorisation enregistrée",
        "Si tu viens d'accepter pour ton école, les comptes de l'école peuvent maintenant se connecter à Survol avec Microsoft.",
        false,
    )
}

/// Le message d'une connexion par mot de passe refusée par « Microsoft seul ».
pub const MOT_DE_PASSE_REFUSE: &str = UTILISE_MICROSOFT;
/// Le message de `/rejoindre` par e-mail quand l'école est « Microsoft seul ».
pub const EMAIL_REFUSE: &str =
    "Ton école utilise la connexion Microsoft : utilise le bouton « Se connecter avec Microsoft ».";

/// Les seules adresses d'un compte pas encore lié sous « Microsoft seul ».
pub const LIAISON_SEULE: [&str; 2] = ["/microsoft/lier", "/settings/microsoft/lier"];

/// « Microsoft seul » s'applique à ce compte : `Some(lié)`. `None` sinon.
pub async fn regle_seul(db: &sqlx::SqlitePool, user_id: i64) -> sqlx::Result<Option<bool>> {
    sqlx::query_scalar(
        "SELECT u.entra_oid IS NOT NULL FROM users u JOIN organisations o ON o.id = u.organisation_id
          WHERE u.id = ? AND o.microsoft_seul <> 0 AND o.entra_tid IS NOT NULL",
    )
    .bind(user_id)
    .fetch_optional(db)
    .await
}

#[derive(Template)]
#[template(path = "microsoft/lier.html")]
struct LierPage<'a> {
    csrf: &'a str,
    email: &'a str,
}

/// `GET /microsoft/lier` : sous « Microsoft seul », un compte connecté par
/// mot de passe et pas encore lié ne voit que cette page.
///
/// La carte « Compte Microsoft » des Réglages y mène aussi : cette page-ci est
/// chargée en entier (voir [`avec_depart`]).
pub async fn liaison_page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    let page = web::html(LierPage {
        csrf: &ctx.csrf,
        email: &ctx.user.email,
    });
    Ok(prive(StatusCode::OK, avec_depart(&state, page)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration as Delta, Utc};
    use openidconnect::{
        Audience, EndUserEmail, EndUserUsername, StandardClaims, SubjectIdentifier,
    };

    const AUTORITE: &str = "https://login.microsoftonline.com";
    const TID: &str = "11111111-2222-3333-4444-555555555555";

    fn claims(
        tid: Option<&str>,
        iss_tid: &str,
        preferred: Option<&str>,
        email: Option<&str>,
        extra: EntraClaims,
    ) -> EntraIdTokenClaims {
        let mut standard = StandardClaims::new(SubjectIdentifier::new("sub".into()));
        if let Some(p) = preferred {
            standard = standard.set_preferred_username(Some(EndUserUsername::new(p.into())));
        }
        if let Some(e) = email {
            standard = standard.set_email(Some(EndUserEmail::new(e.into())));
        }
        IdTokenClaims::new(
            IssuerUrl::new(format!("{AUTORITE}/{iss_tid}/v2.0")).unwrap(),
            vec![Audience::new("client".into())],
            Utc::now() + Delta::minutes(5),
            Utc::now(),
            standard,
            EntraClaims {
                tid: tid.map(String::from),
                ..extra
            },
        )
    }

    fn membre() -> EntraClaims {
        EntraClaims {
            tid: None,
            oid: Some("oid-1".into()),
            acct: Some(0),
            idp: None,
        }
    }

    fn verifier(c: &EntraIdTokenClaims) -> Result<Identite, Refus> {
        verifier_identite(c, AUTORITE, TID, &["ecole.test".to_string()])
    }

    #[test]
    fn un_membre_de_l_ecole_passe() {
        let c = claims(Some(TID), TID, Some("Eleve+x@Ecole.test"), None, membre());
        assert_eq!(
            verifier(&c),
            Ok(Identite {
                tid: TID.into(),
                oid: "oid-1".into(),
                email: "eleve@ecole.test".into(),
            })
        );
        // `email` est préféré à `preferred_username` quand il est là.
        let c = claims(
            Some(TID),
            TID,
            Some("e1@ecole.test"),
            Some("prenom.nom@ecole.test"),
            membre(),
        );
        assert_eq!(verifier(&c).unwrap().email, "prenom.nom@ecole.test");
        // `idp` égal à l'émetteur : un membre.
        let c = claims(
            Some(TID),
            TID,
            Some("e@ecole.test"),
            None,
            EntraClaims {
                idp: Some(format!("{AUTORITE}/{TID}/v2.0")),
                ..membre()
            },
        );
        assert!(verifier(&c).is_ok());
    }

    #[test]
    fn locataire_et_emetteur() {
        let autre = "99999999-2222-3333-4444-555555555555";
        let ok = Some("e@ecole.test");
        assert_eq!(
            verifier(&claims(None, TID, ok, None, membre())),
            Err(Refus::Locataire)
        );
        assert_eq!(
            verifier(&claims(Some(autre), TID, ok, None, membre())),
            Err(Refus::Locataire)
        );
        assert_eq!(
            verifier(&claims(Some(TID), autre, ok, None, membre())),
            Err(Refus::Emetteur)
        );
        let sans_oid = EntraClaims {
            oid: Some(" ".into()),
            ..membre()
        };
        assert_eq!(
            verifier(&claims(Some(TID), TID, ok, None, sans_oid)),
            Err(Refus::Oid)
        );
    }

    #[test]
    fn invites_refuses() {
        let ok = Some("e@ecole.test");
        for extra in [
            EntraClaims {
                acct: Some(1),
                ..membre()
            },
            EntraClaims {
                acct: None,
                ..membre()
            },
            EntraClaims {
                idp: Some("https://sts.windows.net/autre/".into()),
                ..membre()
            },
        ] {
            assert_eq!(
                verifier(&claims(Some(TID), TID, ok, None, extra)),
                Err(Refus::Invite)
            );
        }
        let ext = Some("perso_gmail.com#ext#@ecole.test");
        assert_eq!(
            verifier(&claims(Some(TID), TID, ext, None, membre())),
            Err(Refus::Invite)
        );
    }

    #[test]
    fn domaine_exact() {
        for adresse in [
            "x@ecole.test.pirate.com",
            "x@mon-ecole.test",
            "x@sous.ecole.test",
            "pas une adresse",
            // « K » Kelvin : refusé avant toute mise en minuscules.
            "\u{212A}@ecole.test",
        ] {
            let c = claims(Some(TID), TID, Some(adresse), None, membre());
            assert_eq!(verifier(&c), Err(Refus::Domaine), "{adresse}");
        }
        // Les deux doivent être de l'école.
        let c = claims(
            Some(TID),
            TID,
            Some("e@ecole.test"),
            Some("e@pirate.test"),
            membre(),
        );
        assert_eq!(verifier(&c), Err(Refus::Domaine));
        let c = claims(
            Some(TID),
            TID,
            Some("e@pirate.test"),
            Some("e@ecole.test"),
            membre(),
        );
        assert_eq!(verifier(&c), Err(Refus::Domaine));
        let c = claims(Some(TID), TID, None, None, membre());
        assert_eq!(verifier(&c), Err(Refus::SansAdresse));
    }

    #[test]
    fn codes_d_erreur_journalises() {
        assert_eq!(code_connu("access_denied"), "access_denied");
        assert_eq!(code_connu("server_error"), "server_error");
        for brut in ["", "x", "access_denied\nINFO faux", "ACCESS_DENIED"] {
            assert_eq!(code_connu(brut), "autre", "{brut:?}");
        }
    }

    /// La crate refuse pour la bonne raison : émetteur d'un autre locataire,
    /// nonce d'un autre départ (et contrôle positif).
    #[test]
    fn la_crate_refuse_l_emetteur_et_le_nonce() {
        use openidconnect::core::{
            CoreJsonWebKeySet, CoreResponseType, CoreRsaPrivateSigningKey,
            CoreSubjectIdentifierType,
        };
        use openidconnect::{
            EmptyAdditionalProviderMetadata, JsonWebKeyId, JsonWebKeySetUrl, PrivateSigningKey,
            ResponseTypes,
        };
        use rsa::pkcs1::EncodeRsaPrivateKey;
        let pem = rsa::RsaPrivateKey::new(&mut rsa::rand_core::OsRng, 2048)
            .unwrap()
            .to_pkcs1_pem(rsa::pkcs1::LineEnding::LF)
            .unwrap();
        let cle =
            CoreRsaPrivateSigningKey::from_pem(&pem, Some(JsonWebKeyId::new("k".into()))).unwrap();
        let ms = MicrosoftOidc::new(
            &MicrosoftConfig {
                client_id: "client".into(),
                client_secret: "secret".into(),
                authority: AUTORITE.into(),
                graph: "https://graph.test".into(),
            },
            "https://survol.test",
        )
        .unwrap();
        let emetteur = format!("{AUTORITE}/{TID}/v2.0");
        let meta = CoreProviderMetadata::new(
            IssuerUrl::new(emetteur.clone()).unwrap(),
            AuthUrl::new(format!("{AUTORITE}/{TID}/oauth2/v2.0/authorize")).unwrap(),
            JsonWebKeySetUrl::new(format!("{AUTORITE}/{TID}/discovery/v2.0/keys")).unwrap(),
            vec![ResponseTypes::new(vec![CoreResponseType::Code])],
            vec![CoreSubjectIdentifierType::Pairwise],
            vec![CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256],
            EmptyAdditionalProviderMetadata {},
        )
        .set_jwks(CoreJsonWebKeySet::new(vec![cle.as_verification_key()]));
        let signer = |iss_tid: &str, nonce: &str| -> EntraIdToken {
            let c = claims(Some(TID), iss_tid, Some("e@ecole.test"), None, membre())
                .set_nonce(Some(Nonce::new(nonce.into())));
            IdToken::new(
                c,
                &cle,
                CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256,
                None,
                None,
            )
            .unwrap()
        };
        assert!(
            ms.verifier_avec(meta.clone(), &signer(TID, "n"), "n")
                .is_ok()
        );
        let autre = "99999999-2222-3333-4444-555555555555";
        assert!(matches!(
            ms.verifier_avec(meta.clone(), &signer(autre, "n"), "n"),
            Err(ClaimsVerificationError::InvalidIssuer(_))
        ));
        assert!(matches!(
            ms.verifier_avec(meta, &signer(TID, "ancien"), "n"),
            Err(ClaimsVerificationError::InvalidNonce(_))
        ));
    }

    #[test]
    fn identifiants_de_locataire() {
        assert!(organisations::tid_valable(TID));
        assert!(organisations::tid_valable(
            organisations::TID_COMPTES_PERSONNELS
        ));
        for faux in [
            "",
            "common",
            "organizations",
            "11111111-2222-3333-4444-55555555555",
            "11111111-2222-3333-4444-5555555555555",
            "1111111122223333-4444-555555555555",
            "11111111-2222-3333-4444-55555555555G",
            "AAAAAAAA-2222-3333-4444-555555555555",
            "11111111-2222-3333-4444-555555555555/../x",
        ] {
            assert!(!organisations::tid_valable(faux), "{faux}");
        }
    }
}
