//! Authentification : identifiants, Google, sessions, anti-bruteforce.
//!
//! Il n'y a pas de page d'inscription. dashu est un outil personnel : un
//! compte naît soit à la première connexion Google d'un email autorisé (Google
//! prouve que l'adresse appartient bien au visiteur), soit en ligne de
//! commande sur le serveur (`dashu set-password <email>`). Un formulaire
//! d'inscription public, sans vérification d'email, laisserait n'importe qui
//! connaissant une adresse autorisée créer le compte à la place de son
//! propriétaire.

pub mod google;
pub mod microsoft;
pub mod partage;
pub mod password;
mod profil_externe;
pub mod ratelimit;
pub mod session;
pub mod tokens;

use askama::Template;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use tower_sessions::cookie::time::Duration;
use tower_sessions::{Expiry, Session};

use crate::AppState;
use crate::web::{self, AppError, AppResult, csrf, see_other};
use session::{ANONYMOUS_HOURS, sign_in};

/// Un seul message, que l'email existe ou non, que le mot de passe soit faux
/// ou que l'adresse ne soit pas autorisée : le formulaire ne révèle rien.
const BAD_CREDENTIALS: &str = "E-mail ou mot de passe incorrect.";

/// Après la fin d'une session sur un ordinateur partagé : ce que Survol ne peut pas
/// effacer lui-même.
const SORTI: &str = "Tu es déconnecté de Survol. Déconnecte-toi aussi de Google ou Microsoft si tu es passé par là. L'historique, tes téléchargements et un mot de passe gardé par le navigateur restent sur cet ordinateur.";

/// L'adresse de l'instance publique, celle dont survol.dev reçoit les demandes d'invitation.
const INSTANCE_PUBLIQUE: &str = "https://app.survol.dev";

#[derive(Template)]
#[template(path = "login.html")]
struct LoginPage<'a> {
    csrf: &'a str,
    email: &'a str,
    error: Option<&'a str>,
    /// Message d'information (compte supprimé).
    notice: Option<&'a str>,
    google_enabled: bool,
    /// Le bouton « Se connecter avec Microsoft » (`microsoft::bouton_connexion`).
    microsoft_enabled: bool,
    /// Application qui attend une autorisation (OAuth) : la page le dit.
    oauth_client: Option<String>,
    /// L'app iPhone attend la connexion : la page le dit.
    app: bool,
    /// Le lien « Demander une invitation » vers survol.dev : l'instance publique
    /// seulement, et jamais dans l'app iPhone.
    demande_invitation: bool,
    /// « Ordinateur partagé » reste coché après un mot de passe refusé, un retour
    /// raté de Google ou Microsoft, ou « Se reconnecter ».
    partage: bool,
}

/// Reconnexion demandée par une page qui veut une connexion récente
/// (`settings::suppression::recently_signed_in`), dans la session.
const RECONNEXION: &str = "reconnexion";

#[derive(Serialize, Deserialize)]
struct Reconnexion {
    /// Le compte qui l'a demandée : un autre ne revient pas sur sa page.
    compte: i64,
    page: String,
}

/// Une page du site ou l'app attend une vraie reconnexion : Microsoft doit
/// redemander le mot de passe.
pub(crate) async fn reconnexion_demandee(session: &Session) -> AppResult<bool> {
    Ok(session.get::<Reconnexion>(RECONNEXION).await?.is_some()
        || crate::appli::connexion::reconfirmer(session).await?)
}

#[derive(Deserialize)]
pub struct ReconnexionForm {
    page: String,
}

/// `POST /settings/reconnexion` : « Se reconnecter », pour un compte sans mot de
/// passe. Ferme la session ; la connexion ramène à la page de départ.
pub async fn reconnecter(
    ctx: session::Ctx,
    axum::Form(form): axum::Form<ReconnexionForm>,
) -> AppResult<Response> {
    let page = match form.page.as_str() {
        "suppression" => crate::settings::suppression::OWN,
        "mot-de-passe" => "/settings/compte",
        _ => return Err(AppError::BadRequest("Page inconnue.".into())),
    };
    let demande = Reconnexion {
        compte: ctx.user.id,
        page: page.into(),
    };
    let partage = partage::est_partagee(&ctx.session).await?;
    ctx.session.flush().await?;
    csrf_anonyme(&ctx.session).await?;
    if partage {
        ctx.session.insert(partage::COCHEE, true).await?;
    }
    ctx.session.insert(RECONNEXION, demande).await?;
    Ok(see_other("/login"))
}

/// Où aller après une connexion réussie : la page de l'app iPhone si elle
/// attend (`crate::appli::connexion`), la page « Autoriser » si une
/// application attend une autorisation (OAuth, voir `crate::oauth`), celle qui a
/// demandé une reconnexion ([`reconnecter`]), sinon le dashboard. L'autorisation en attente est gardée dans la session, que
/// la connexion conserve.
pub async fn after_sign_in(session: &Session) -> AppResult<String> {
    let partage = partage::est_partagee(session).await?;
    // La page demandée avant la connexion (session expirée), gardée par
    // `Ctx` : on y revient, espace compris (`/e/ecole/notes`). Pas sur un
    // ordinateur partagé : la demande peut venir d'une autre personne.
    let wanted = session
        .remove::<String>(session::AFTER_LOGIN)
        .await?
        .filter(|path| crate::web::local_path(Some(path)) == path.as_str());
    let wanted = wanted.filter(|_| !partage);
    let reconnexion = session.remove::<Reconnexion>(RECONNEXION).await?;
    if let Some(app) = crate::appli::connexion::suite(session).await? {
        return Ok(app.to_string());
    }
    if let Some(demande) = reconnexion
        && session.get::<i64>(session::USER_ID).await? == Some(demande.compte)
    {
        return Ok(demande.page);
    }
    Ok(
        if session
            .get::<crate::oauth::Pending>(crate::oauth::PENDING)
            .await?
            .is_some_and(|p| p.en_cours())
        {
            "/oauth/authorize".to_string()
        } else {
            wanted.unwrap_or_else(|| "/".to_string())
        },
    )
}

#[derive(Deserialize)]
pub struct LoginQuery {
    /// Code d'erreur posé par le retour de Google.
    e: Option<String>,
    /// `supprime` : le compte vient d'être supprimé (`settings::suppression`).
    /// `sorti` : fin d'une session sur un ordinateur partagé ([`logout`], et
    /// app.js quand elle finit toute seule).
    compte: Option<String>,
}

/// `GET /login`
pub async fn login_page(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<LoginQuery>,
) -> AppResult<Response> {
    if session::compte(&state, &session).await?.is_some() {
        return Ok(see_other("/"));
    }
    let error = match query.e.as_deref() {
        // Le visiteur a prouvé à Google que ce compte est le sien : lui dire
        // qu'il n'a pas accès ne révèle rien sur les autres adresses.
        Some("refuse") => Some("Ce compte Google n'a pas accès à Survol."),
        // Compte suspendu puis supprimé ; l'adresse est prouvée aussi.
        Some("adresse") => Some(crate::empreintes::REFUS),
        Some("google") => Some("La connexion avec Google n'a pas abouti. Réessaie."),
        Some("microsoft") => Some("La connexion avec Microsoft n'a pas abouti. Réessaie."),
        // Comme pour Google : le visiteur a prouvé que ce compte est le sien.
        Some("microsoft-refuse") => Some("Ce compte Microsoft n'a pas accès à Survol."),
        _ => None,
    };
    let notice = match query.compte.as_deref() {
        Some("supprime") => Some(
            "Ton compte est supprimé. Il disparaît aussi des sauvegardes au plus tard dans 30 jours.",
        ),
        Some("sorti") => {
            // La connexion suivante commence à l'Accueil.
            session.remove::<String>(session::AFTER_LOGIN).await?;
            Some(SORTI)
        }
        _ => None,
    };
    let partage = session.get::<bool>(partage::COCHEE).await?.unwrap_or(false);
    render_login(&state, &session, "", error, notice, partage, StatusCode::OK).await
}

/// Le jeton CSRF d'une page de formulaire sans compte connecté : il vit dans
/// une session anonyme, qui expire vite.
pub async fn csrf_anonyme(session: &Session) -> AppResult<String> {
    if session.get::<String>(csrf::SESSION_KEY).await?.is_none() {
        session.set_expiry(Some(Expiry::OnInactivity(Duration::hours(ANONYMOUS_HOURS))));
    }
    csrf::token(session).await
}

async fn render_login(
    state: &AppState,
    session: &Session,
    email: &str,
    error: Option<&str>,
    notice: Option<&str>,
    partage: bool,
    status: StatusCode,
) -> AppResult<Response> {
    let csrf = csrf_anonyme(session).await?;
    let oauth_client = session
        .get::<crate::oauth::Pending>(crate::oauth::PENDING)
        .await?
        .map(|p| p.client_name().to_string());
    let canal = crate::appli::connexion::canal(session).await?;
    let microsoft_enabled = microsoft::bouton_connexion(state).await?;
    let page = LoginPage {
        csrf: &csrf,
        email,
        error,
        notice,
        google_enabled: state.google.is_some() && canal.as_deref() != Some("store"),
        microsoft_enabled,
        oauth_client,
        app: canal.is_some(),
        demande_invitation: canal.is_none() && state.config.base_url == INSTANCE_PUBLIQUE,
        partage,
    };
    let mut response = web::html(page);
    if microsoft_enabled {
        response = microsoft::avec_depart(state, response);
    }
    Ok((status, response).into_response())
}

#[derive(Deserialize)]
pub struct LoginForm {
    email: String,
    password: String,
    /// « Ordinateur partagé » : présent seulement si la case est cochée.
    partage: Option<String>,
}

/// `POST /login`
pub async fn login(
    State(state): State<AppState>,
    session: Session,
    parts: axum::http::request::Parts,
    axum::Form(form): axum::Form<LoginForm>,
) -> AppResult<Response> {
    let email = form.email.trim().to_lowercase();
    let partage = form.partage.is_some();
    let ip = ratelimit::adresse(&parts.headers, &parts.extensions);
    if let Err(attente) = state.connexions.essai(ip, &email) {
        return Ok(ratelimit::trop_d_essais(attente));
    }

    let user = sqlx::query!(
        r#"SELECT id AS "id!", password_hash FROM users WHERE email = ?"#,
        email
    )
    .fetch_optional(&state.db)
    .await?;
    let stored_hash = user.as_ref().and_then(|u| u.password_hash.clone());

    // La vérification tourne toujours, même pour un compte inconnu (voir password::verify).
    let password_ok = password::verify(form.password, stored_hash).await;
    let allowed = state.adresse_permise(&email).await?;

    // « Microsoft seul » : vérifié après le mot de passe, pour qu'un mot de
    // passe faux reçoive l'erreur neutre.
    let microsoft_seul = match &user {
        Some(user) if password_ok && allowed => {
            microsoft::regle_seul(&state.db, user.id).await? == Some(true)
        }
        _ => false,
    };
    if microsoft_seul {
        tracing::warn!("connexion par mot de passe refusée : Microsoft seul");
        return render_login(
            &state,
            &session,
            &email,
            Some(microsoft::MOT_DE_PASSE_REFUSE),
            None,
            partage,
            StatusCode::UNAUTHORIZED,
        )
        .await;
    }

    match user {
        Some(user) if password_ok && allowed => {
            sign_in(&state, &session, user.id, partage).await?;
            tracing::info!("connexion par identifiants");
            Ok(see_other(&after_sign_in(&session).await?))
        }
        _ => {
            tracing::warn!("tentative de connexion refusée");
            render_login(
                &state,
                &session,
                &email,
                Some(BAD_CREDENTIALS),
                None,
                partage,
                StatusCode::UNAUTHORIZED,
            )
            .await
        }
    }
}

/// `POST /logout`
pub async fn logout(session: Session) -> AppResult<Response> {
    let suite = if partage::est_partagee(&session).await? {
        "/login?compte=sorti"
    } else {
        "/login"
    };
    // Supprime la session côté serveur et le cookie.
    session.flush().await?;
    // Et ce que le navigateur a gardé en cache : photo, aperçus de fichiers.
    Ok(([("clear-site-data", "\"cache\"")], see_other(suite)).into_response())
}

/// `GET /session` : 204 si la page qui demande (son jeton CSRF, propre à une
/// connexion) est celle de la session en cours, 401 sinon. app.js s'en sert
/// avant de remontrer une page gardée par le navigateur.
pub async fn session_ouverte(ctx: session::Ctx, headers: HeaderMap) -> StatusCode {
    let page = headers.get(csrf::HEADER).map_or(&b""[..], |v| v.as_bytes());
    if csrf::constant_time_eq(page, ctx.csrf.as_bytes()) {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::UNAUTHORIZED
    }
}

/// Crée un compte ou remplace son mot de passe (commande `dashu set-password`).
pub async fn set_password(
    db: &sqlx::SqlitePool,
    email: &str,
    new_password: String,
) -> anyhow::Result<()> {
    if new_password.chars().count() < password::MIN_LENGTH {
        anyhow::bail!(
            "le mot de passe doit faire au moins {} caractères",
            password::MIN_LENGTH
        );
    }
    let email = email.trim().to_lowercase();
    let hash = password::hash(new_password).await?;
    let now = crate::time::now();
    let mut tx = db.begin().await?;
    let user = sqlx::query_scalar!(
        // `session_epoch` tiré au hasard : un identifiant réutilisé après une
        // suppression de compte n'ouvre pas le nouveau compte à une vieille
        // session (voir `settings::suppression`), et un mot de passe remplacé
        // coupe les sessions ouvertes avant.
        r#"INSERT INTO users (email, password_hash, created_at, session_epoch)
         VALUES (?, ?, ?, 1 + abs(random() % 1000000000000))
         ON CONFLICT (email) DO UPDATE SET password_hash = excluded.password_hash,
                                           session_epoch = excluded.session_epoch
         RETURNING id AS "id!""#,
        email,
        hash,
        now
    )
    .fetch_one(&mut *tx)
    .await?;
    crate::oauth::retirer_autorisations(&mut tx, user).await?;
    crate::appli::jetons::retirer_tout(&mut tx, user).await?;
    crate::push::oublier(&mut *tx, user).await?;
    tx.commit().await?;
    Ok(())
}
