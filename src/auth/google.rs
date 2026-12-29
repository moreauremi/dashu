//! Connexion Google : OpenID Connect, flux « authorization code » avec PKCE.
//!
//! Déroulé :
//!   1. `/auth/google` : on génère `state`, `nonce` et le secret PKCE, on les
//!      garde en session, et on envoie le navigateur chez Google.
//!   2. Google renvoie le navigateur sur `/auth/google/callback?code=…&state=…`.
//!   3. On vérifie que `state` est celui de la session (la réponse correspond
//!      bien à une demande partie de ce navigateur), on échange le code contre
//!      un jeton d'identité en prouvant qu'on détient le secret PKCE, puis on
//!      vérifie la signature du jeton et son `nonce`.
//!   4. L'email vérifié par Google désigne le compte dashu.

use std::sync::Arc;

use anyhow::{Context, anyhow, bail};
use axum::extract::{Query, State};
use axum::response::Response;
use openidconnect::core::{
    CoreAuthPrompt, CoreAuthenticationFlow, CoreClient, CoreProviderMetadata,
};
use openidconnect::{
    AuthorizationCode, ClientId, ClientSecret, CsrfToken, IssuerUrl, Nonce, PkceCodeChallenge,
    PkceCodeVerifier, RedirectUrl, Scope, TokenResponse, reqwest,
};
use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;
use tower_sessions::Session;

use super::partage::{COCHEE, Choix};
use super::profil_externe;
use super::session::{Compte, compte, dater, set_flash, sign_in};
use crate::AppState;
use crate::config::GoogleConfig;
use crate::web::{AppError, AppResult, see_other};

const ISSUER: &str = "https://accounts.google.com";
const FLOW_KEY: &str = "oidc";

pub struct GoogleOidc {
    client_id: ClientId,
    client_secret: ClientSecret,
    redirect_url: RedirectUrl,
    http: reqwest::Client,
    /// Configuration publique de Google (adresses, clés de signature),
    /// téléchargée à la première connexion puis gardée en mémoire.
    metadata: OnceCell<CoreProviderMetadata>,
}

/// Ce qu'on garde en session entre le départ chez Google et le retour.
#[derive(Serialize, Deserialize)]
struct Flow {
    state: String,
    nonce: String,
    pkce_verifier: String,
    /// « Ordinateur partagé », coché au départ.
    #[serde(default)]
    partage: bool,
}

/// Identité renvoyée par Google, une fois le jeton vérifié.
pub struct GoogleIdentity {
    /// Identifiant stable du compte Google (ne change pas si l'email change).
    pub sub: String,
    pub email: String,
    /// `given_name`, `family_name`, `picture` (portée `profile`), s'ils sont là.
    pub prenom: Option<String>,
    pub nom: Option<String>,
    pub photo: Option<String>,
    /// `auth_time`, si Google le donne (voir `session::dater`).
    pub connecte_le: Option<i64>,
}

impl GoogleOidc {
    pub fn new(config: &GoogleConfig, base_url: &str) -> anyhow::Result<Arc<Self>> {
        let http = reqwest::ClientBuilder::new()
            // Suivre les redirections exposerait à des attaques SSRF.
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(10))
            .build()?;
        Ok(Arc::new(Self {
            client_id: ClientId::new(config.client_id.clone()),
            client_secret: ClientSecret::new(config.client_secret.clone()),
            redirect_url: RedirectUrl::new(format!("{base_url}/auth/google/callback"))
                .context("BASE_URL invalide")?,
            http,
            metadata: OnceCell::new(),
        }))
    }

    /// Un faux Google, pour les tests : ni variable ni route n'y mène.
    pub fn metadonnees_d_essai(&self, metadata: CoreProviderMetadata) {
        let _ = self.metadata.set(metadata);
    }

    async fn metadata(&self) -> anyhow::Result<&CoreProviderMetadata> {
        self.metadata
            .get_or_try_init(|| async {
                CoreProviderMetadata::discover_async(
                    IssuerUrl::new(ISSUER.to_string())?,
                    &self.http,
                )
                .await
                .map_err(|e| anyhow!("découverte OpenID Connect : {e}"))
            })
            .await
    }

    /// Étape 1 : URL de Google vers laquelle envoyer le navigateur.
    async fn start(&self, partage: bool) -> anyhow::Result<(String, Flow)> {
        let client = CoreClient::from_provider_metadata(
            self.metadata().await?.clone(),
            self.client_id.clone(),
            Some(self.client_secret.clone()),
        )
        .set_redirect_uri(self.redirect_url.clone());

        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let (url, state, nonce) = client
            .authorize_url(
                CoreAuthenticationFlow::AuthorizationCode,
                CsrfToken::new_random,
                Nonce::new_random,
            )
            .add_scope(Scope::new("email".to_string()))
            // Prénom, nom et photo, pour pré-remplir le profil.
            .add_scope(Scope::new("profile".to_string()))
            .set_pkce_challenge(challenge)
            // Google demande quel compte ouvrir, comme Microsoft.
            .add_prompt(CoreAuthPrompt::SelectAccount)
            .url();

        let flow = Flow {
            state: state.secret().clone(),
            nonce: nonce.secret().clone(),
            pkce_verifier: verifier.secret().clone(),
            partage,
        };
        Ok((url.to_string(), flow))
    }

    /// Étape 3 : échange le code contre un jeton d'identité et le vérifie.
    async fn finish(&self, flow: Flow, code: String) -> anyhow::Result<GoogleIdentity> {
        let client = CoreClient::from_provider_metadata(
            self.metadata().await?.clone(),
            self.client_id.clone(),
            Some(self.client_secret.clone()),
        )
        .set_redirect_uri(self.redirect_url.clone());

        let tokens = client
            .exchange_code(AuthorizationCode::new(code))
            .map_err(|e| anyhow!("configuration OpenID Connect : {e}"))?
            .set_pkce_verifier(PkceCodeVerifier::new(flow.pkce_verifier))
            .request_async(&self.http)
            .await
            .map_err(|e| anyhow!("échange du code : {e}"))?;

        let id_token = tokens
            .id_token()
            .context("Google n'a pas renvoyé de jeton d'identité")?;
        // Vérifie la signature (clés publiques de Google), l'émetteur, le
        // destinataire (notre client ID), l'expiration et le nonce.
        let claims = id_token
            .claims(&client.id_token_verifier(), &Nonce::new(flow.nonce))
            .map_err(|e| anyhow!("jeton d'identité invalide : {e}"))?;

        let email = claims
            .email()
            .context("Google n'a pas renvoyé d'email")?
            .as_str()
            .to_lowercase();
        if claims.email_verified() != Some(true) {
            bail!("email Google non vérifié");
        }
        let texte = |claim: Option<String>| claim.filter(|v| !v.is_empty());
        Ok(GoogleIdentity {
            sub: claims.subject().as_str().to_string(),
            email,
            prenom: texte(
                claims
                    .given_name()
                    .and_then(|n| n.get(None))
                    .map(|n| n.as_str().to_owned()),
            ),
            nom: texte(
                claims
                    .family_name()
                    .and_then(|n| n.get(None))
                    .map(|n| n.as_str().to_owned()),
            ),
            photo: texte(
                claims
                    .picture()
                    .and_then(|p| p.get(None))
                    .map(|p| p.as_str().to_owned()),
            ),
            connecte_le: claims.auth_time().map(|le| le.timestamp()),
        })
    }
}

/// `GET /auth/google`
pub async fn start(
    State(state): State<AppState>,
    session: Session,
    axum::Form(choix): axum::Form<Choix>,
) -> AppResult<Response> {
    let Some(google) = &state.google else {
        return Err(AppError::NotFound);
    };
    match google.start(choix.coche()).await {
        Ok((url, flow)) => {
            session.insert(FLOW_KEY, flow).await?;
            Ok(see_other(&url))
        }
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "connexion Google impossible");
            Ok(see_other("/login?e=google"))
        }
    }
}

#[derive(Deserialize)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
}

/// `GET /auth/google/callback`
pub async fn callback(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<CallbackQuery>,
) -> AppResult<Response> {
    let Some(google) = &state.google else {
        return Err(AppError::NotFound);
    };
    // Même adresse de retour pour relier Google Agenda (déjà déclarée chez
    // Google) : si le `state` est celui d'une connexion de l'agenda, elle
    // s'en occupe.
    if let Some(response) = crate::calendar::google::finish_link(
        &state,
        &session,
        query.code.as_deref(),
        query.state.as_deref(),
    )
    .await?
    {
        return Ok(response);
    }
    // Le flux est à usage unique : on le retire de la session quoi qu'il arrive.
    let flow = session.remove::<Flow>(FLOW_KEY).await?;
    if flow.as_ref().is_some_and(|flow| flow.partage) {
        session.insert(COCHEE, true).await?;
    }
    let (Some(flow), Some(code), Some(returned_state)) = (flow, query.code, query.state) else {
        return Ok(see_other("/login?e=google"));
    };
    if returned_state != flow.state {
        tracing::warn!("retour Google avec un paramètre state inattendu");
        return Ok(see_other("/login?e=google"));
    }

    let partage = flow.partage;
    let identity = match google.finish(flow, code).await {
        Ok(identity) => identity,
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "échec de la connexion Google");
            return Ok(see_other("/login?e=google"));
        }
    };

    // Invitation : le jeton gardé en session crée le compte si Google a
    // vérifié l'adresse invitée (usage unique, retiré de la session quoi
    // qu'il arrive).
    if let Some(jeton) = session.remove::<String>(crate::parrainage::SESSION).await?
        && !state.config.from_env.allowed_emails
        && let Err(error) = crate::parrainage::inscrire_google(
            &state.db,
            state.config.stripe.is_some(),
            &jeton,
            &identity.email,
            &identity.sub,
        )
        .await
    {
        tracing::warn!(error = %error, "invitation : compte Google non créé");
    }
    // Inscription fermée : même refus qu'un mauvais mot de passe.
    if !state.adresse_permise(&identity.email).await? {
        tracing::warn!("connexion Google refusée : email hors de ALLOWED_EMAILS");
        return Ok(see_other(refus(&state.db, &identity.email).await?));
    }

    // Liaison demandée depuis les réglages par un utilisateur déjà connecté :
    // le compte Google doit porter la même adresse que le compte dashu. On le
    // vérifie avant toute écriture, pour ne pas créer un second compte.
    if let Some(Compte { user, .. }) = compte(&state, &session).await? {
        if user.organisation_id.is_some() {
            set_flash(&session, "error", GOOGLE_ORGANISATION).await?;
        } else if user.email.eq_ignore_ascii_case(&identity.email) {
            sqlx::query!(
                "UPDATE users SET google_sub = ? WHERE id = ?",
                identity.sub,
                user.id
            )
            .execute(&state.db)
            .await?;
            set_flash(&session, "ok", "Compte Google lié").await?;
        } else {
            set_flash(
                &session,
                "error",
                "Ce compte Google n'a pas la même adresse e-mail que ton compte Survol.",
            )
            .await?;
        }
        return Ok(see_other("/settings/compte"));
    }

    // Compte d'organisation : même refus qu'une adresse hors liste. Adresse
    // d'un compte suspendu puis supprimé : elle est prouvée, on le dit.
    let Some(user_id) = find_or_create_user(&state.db, &identity).await? else {
        tracing::warn!("connexion Google refusée : aucun compte ouvert");
        return Ok(see_other(refus(&state.db, &identity.email).await?));
    };
    if let Err(error) = completer_profil(&state.db, &google.http, user_id, &identity).await {
        tracing::warn!(error = %error, "profil Google non pré-rempli");
    }
    sign_in(&state, &session, user_id, partage).await?;
    dater(&session, identity.connecte_le).await?;
    Ok(see_other(&super::after_sign_in(&session).await?))
}

/// Où mène un refus, l'adresse étant prouvée par Google.
async fn refus(db: &sqlx::SqlitePool, email: &str) -> AppResult<&'static str> {
    let mut db = db.acquire().await?;
    Ok(
        if crate::empreintes::refusee(&mut db, email, crate::time::now()).await? {
            "/login?e=adresse"
        } else {
            "/login?e=refuse"
        },
    )
}

/// Prénom, nom et photo de Google, tant que le compte n'a rien de tout cela
/// (voir `profil_externe`). La photo n'est cherchée que sur un hôte de Google.
async fn completer_profil(
    db: &sqlx::SqlitePool,
    http: &reqwest::Client,
    user: i64,
    identity: &GoogleIdentity,
) -> sqlx::Result<()> {
    if !profil_externe::a_completer(db, user).await? {
        return Ok(());
    }
    let photo = match identity.photo.as_deref().map(profil_externe::url_google) {
        Some(Some(url)) => profil_externe::photo_ou_rien(http, "google", url, None).await,
        Some(None) => {
            tracing::warn!(
                fournisseur = "google",
                code = "hote",
                "photo du fournisseur ignorée"
            );
            None
        }
        None => None,
    };
    profil_externe::completer(
        db,
        user,
        identity.prenom.as_deref(),
        identity.nom.as_deref(),
        photo,
    )
    .await
}

/// Refus de lier Google à un compte d'organisation (réglages).
const GOOGLE_ORGANISATION: &str =
    "La connexion avec Google n'est pas proposée pour un compte d'école : garde ton mot de passe.";

/// Retrouve le compte dashu d'une identité Google, ou le crée. `None` pour
/// un compte d'organisation : un seul chemin d'authentification pour eux, le
/// mot de passe (ni liaison par l'adresse, ni connexion par Google) ; `None`
/// aussi pour une adresse qui ne peut pas ouvrir de compte (`empreintes`).
///
/// L'ordre compte : d'abord par identifiant Google (compte déjà lié), puis
/// par email vérifié (premier passage par Google d'un compte créé avec un mot
/// de passe : on le lie), sinon création.
async fn find_or_create_user(
    db: &sqlx::SqlitePool,
    identity: &GoogleIdentity,
) -> AppResult<Option<i64>> {
    if let Some(found) = sqlx::query!(
        r#"SELECT id AS "id!", organisation_id IS NOT NULL AS "organisation!: bool"
           FROM users WHERE google_sub = ?"#,
        identity.sub
    )
    .fetch_optional(db)
    .await?
    {
        return Ok((!found.organisation).then_some(found.id));
    }

    if let Some(found) = sqlx::query!(
        r#"SELECT id AS "id!", organisation_id IS NOT NULL AS "organisation!: bool"
           FROM users WHERE email = ?"#,
        identity.email
    )
    .fetch_optional(db)
    .await?
    {
        if found.organisation {
            return Ok(None);
        }
        sqlx::query!(
            "UPDATE users SET google_sub = ? WHERE id = ?",
            identity.sub,
            found.id
        )
        .execute(db)
        .await?;
        return Ok(Some(found.id));
    }

    let now = crate::time::now();
    if crate::empreintes::refusee(&mut *db.acquire().await?, &identity.email, now).await? {
        return Ok(None);
    }
    let id = sqlx::query!(
        // `session_epoch` au hasard : voir `auth::set_password`.
        "INSERT INTO users (email, google_sub, created_at, session_epoch)
         VALUES (?, ?, ?, 1 + abs(random() % 1000000000000))",
        identity.email,
        identity.sub,
        now
    )
    .execute(db)
    .await?
    .last_insert_rowid();
    Ok(Some(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pas_de_google_pour_un_compte_d_organisation() {
        let path = std::env::temp_dir().join(format!("dashu-google-org-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = crate::db::connect(&format!("sqlite://{}", path.display()))
            .await
            .unwrap();
        for sql in [
            "INSERT INTO organisations (id, nom, created_at) VALUES (1, 'École', 0)",
            "INSERT INTO users (email, created_at, organisation_id) VALUES ('eleve@ecole.test', 0, 1)",
            "INSERT INTO users (email, created_at) VALUES ('perso@example.test', 0)",
        ] {
            sqlx::query(sql).execute(&db).await.unwrap();
        }
        let identity = |email: &str, sub: &str| GoogleIdentity {
            sub: sub.into(),
            email: email.into(),
            prenom: None,
            nom: None,
            photo: None,
            connecte_le: None,
        };
        let linked = |email: &'static str| {
            sqlx::query_scalar::<_, Option<String>>("SELECT google_sub FROM users WHERE email = ?")
                .bind(email)
                .fetch_one(&db)
        };

        // Par l'adresse : refusé, et rien n'est lié.
        let found = find_or_create_user(&db, &identity("eleve@ecole.test", "g1"))
            .await
            .unwrap();
        assert_eq!(found, None);
        assert_eq!(linked("eleve@ecole.test").await.unwrap(), None);
        // Par un identifiant Google déjà posé : refusé aussi.
        sqlx::query("UPDATE users SET google_sub = 'g2' WHERE email = 'eleve@ecole.test'")
            .execute(&db)
            .await
            .unwrap();
        let found = find_or_create_user(&db, &identity("autre@example.test", "g2"))
            .await
            .unwrap();
        assert_eq!(found, None);
        // Sans organisation : lié comme avant.
        let found = find_or_create_user(&db, &identity("perso@example.test", "g3"))
            .await
            .unwrap();
        assert!(found.is_some());
        assert_eq!(
            linked("perso@example.test").await.unwrap().as_deref(),
            Some("g3")
        );

        // Compte suspendu puis supprimé : pas de nouveau compte, sauf pour une
        // autre adresse.
        crate::notes::cle::installer(crate::notes::cle::CleNotes::depuis_octets([7; 32])).unwrap();
        let now = crate::time::now();
        sqlx::query("UPDATE users SET suspended_at = ? WHERE email = 'perso@example.test'")
            .bind(now)
            .execute(&db)
            .await
            .unwrap();
        let mut conn = db.acquire().await.unwrap();
        crate::empreintes::garder(&mut conn, found.unwrap(), "perso@example.test", now)
            .await
            .unwrap();
        drop(conn);
        sqlx::query("DELETE FROM users WHERE email = 'perso@example.test'")
            .execute(&db)
            .await
            .unwrap();
        let revenir = find_or_create_user(&db, &identity("perso@example.test", "g3")).await;
        assert_eq!(revenir.unwrap(), None);
        assert_eq!(
            refus(&db, "perso@example.test").await.unwrap(),
            "/login?e=adresse"
        );
        let autre = find_or_create_user(&db, &identity("autre@example.test", "g4")).await;
        assert!(autre.unwrap().is_some());
        assert_eq!(
            refus(&db, "inconnu@example.test").await.unwrap(),
            "/login?e=refuse"
        );

        db.close().await;
        let _ = std::fs::remove_file(&path);
    }

    /// Création par Google : prénom et nom posés ; une photo hors des hôtes
    /// de Google n'est pas cherchée, le compte est créé sans elle ; ce que la
    /// personne retire ensuite ne revient pas.
    #[tokio::test]
    async fn profil_pre_rempli_sans_rien_ecraser() {
        let path =
            std::env::temp_dir().join(format!("dashu-google-profil-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = crate::db::connect(&format!("sqlite://{}", path.display()))
            .await
            .unwrap();
        let http = reqwest::Client::new();
        let identity = GoogleIdentity {
            sub: "g-profil".into(),
            email: "lea@example.test".into(),
            prenom: Some("Léa".into()),
            nom: Some("Martin".into()),
            // Un hôte local : refusé avant toute requête.
            photo: Some("http://127.0.0.1:9/photo.png".into()),
            connecte_le: None,
        };
        let user = find_or_create_user(&db, &identity).await.unwrap().unwrap();
        completer_profil(&db, &http, user, &identity).await.unwrap();
        let ligne = || {
            sqlx::query_as::<_, (String, String, Option<Vec<u8>>)>(
                "SELECT first_name, last_name, avatar FROM users WHERE id = ?",
            )
            .bind(user)
            .fetch_one(&db)
        };
        assert_eq!(
            ligne().await.unwrap(),
            ("Léa".into(), "Martin".into(), None)
        );
        // Retirés par la personne : ils ne reviennent pas.
        sqlx::query("UPDATE users SET first_name = '', last_name = '' WHERE id = ?")
            .bind(user)
            .execute(&db)
            .await
            .unwrap();
        completer_profil(&db, &http, user, &identity).await.unwrap();
        assert_eq!(ligne().await.unwrap(), (String::new(), String::new(), None));

        db.close().await;
        let _ = std::fs::remove_file(&path);
    }
}
