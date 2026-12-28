//! « Mot de passe oublié » : un lien à usage unique envoyé par courriel.
//!
//! 1. `GET /mot-de-passe-oublie` : le formulaire (une adresse).
//! 2. `POST /mot-de-passe-oublie` : la réponse est la même, qu'un compte
//!    existe ou non ; le courriel part en tâche de fond, après la réponse,
//!    pour que le délai ne dise rien non plus. Les plafonds par adresse
//!    (1 par 10 minutes, 3 par jour) et global sont ceux de `courrier_envois`.
//!    Les demandes elles-mêmes sont comptées par adresse tapée et par adresse
//!    IP (`AppState::oublis`), avant de savoir si un compte existe.
//! 3. `GET /mot-de-passe/nouveau?t=` : vérifie le jeton **sans le consommer**
//!    (les messageries ouvrent les liens avant la personne).
//! 4. `POST /mot-de-passe/nouveau` : consomme le jeton (genre `reinit`, 1 heure,
//!    seule son empreinte est en base) et change le mot de passe dans la même
//!    transaction ; toutes les sessions et tous les jetons d'accès du compte
//!    sont fermés, la personne
//!    reçoit une session neuve.

use askama::Template;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Deserialize;
use tower_sessions::Session;

use crate::AppState;
use crate::auth::session::sign_in;
use crate::auth::{password, ratelimit};
use crate::courrier::jetons::{self, Genre};
use crate::rejoindre::{lien_mort, message, prive};
use crate::time;
use crate::web::{self, AppError, AppResult, see_other};

const NEUTRE: &str = "Si un compte existe pour cette adresse, un e-mail vient de partir (lien valable 1 heure). Pense à regarder tes courriers indésirables.";

#[derive(Template)]
#[template(path = "reinit/demande.html")]
struct DemandePage<'a> {
    csrf: &'a str,
}

#[derive(Template)]
#[template(path = "reinit/nouveau.html")]
struct NouveauPage<'a> {
    csrf: &'a str,
    email: &'a str,
    jeton: &'a str,
    error: Option<&'a str>,
    partage: bool,
}

/// `GET /mot-de-passe-oublie`.
pub async fn demande_page(session: Session) -> AppResult<Response> {
    let csrf = crate::auth::csrf_anonyme(&session).await?;
    Ok(prive(
        StatusCode::OK,
        web::html(DemandePage { csrf: &csrf }),
    ))
}

#[derive(Deserialize)]
pub struct DemandeForm {
    email: String,
    /// Le champ piège : une personne ne le voit pas.
    #[serde(default)]
    site: String,
}

/// `POST /mot-de-passe-oublie`.
pub async fn demander(
    State(state): State<AppState>,
    parts: axum::http::request::Parts,
    axum::Form(form): axum::Form<DemandeForm>,
) -> AppResult<Response> {
    let email = form.email.trim().to_lowercase();
    let ip = ratelimit::adresse(&parts.headers, &parts.extensions);
    if let Err(attente) = state.oublis.essai(ip, &email) {
        return Ok(ratelimit::trop_d_essais(attente));
    }
    if form.site.trim().is_empty() {
        let now = time::now();
        tokio::spawn(async move { envoyer(&state, &email, now).await });
    }
    Ok(message(
        StatusCode::OK,
        "Vérifie ta boîte mail",
        NEUTRE,
        false,
    ))
}

/// Cherche le compte et envoie le lien ; rien ne ressort de cette tâche.
async fn envoyer(state: &AppState, email: &str, now: i64) {
    let user = sqlx::query_scalar::<_, i64>("SELECT id FROM users WHERE email = ?")
        .bind(email)
        .fetch_optional(&state.db)
        .await;
    let Ok(Some(user)) = user else { return };
    // Un compte suspendu aussi : il se connecte pour partir avec ses données.
    if !matches!(state.adresse_permise(email).await, Ok(true)) {
        return;
    }
    // « Microsoft seul » : un compte lié n'a pas de mot de passe à retrouver.
    // Rien ne part, et la réponse reste la même que pour une adresse inconnue.
    if !matches!(
        crate::auth::microsoft::regle_seul(&state.db, user).await,
        Ok(None | Some(false))
    ) {
        return;
    }
    let result = crate::courrier::envoyer_reinit(
        &state.courrier,
        &state.db,
        &state.config.base_url,
        now,
        email,
        user,
    )
    .await;
    if let Err(error) = result {
        // Jamais l'adresse : seulement le code court.
        tracing::warn!(
            code = error.code(),
            "mot de passe oublié : courriel non envoyé"
        );
    }
}

#[derive(Deserialize)]
pub struct JetonQuery {
    t: String,
}

/// `GET /mot-de-passe/nouveau?t=` : ne consomme rien. 404 si le jeton n'est
/// pas valable (inconnu, utilisé, expiré, d'un autre genre).
pub async fn nouveau_page(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<JetonQuery>,
) -> AppResult<Response> {
    let Some(verifie) = jetons::verifier(&state.db, Genre::Reinit, &query.t, time::now()).await?
    else {
        return lien_mort(&state, &session).await;
    };
    let csrf = crate::auth::csrf_anonyme(&session).await?;
    Ok(prive(
        StatusCode::OK,
        web::html(NouveauPage {
            csrf: &csrf,
            email: &verifie.email,
            jeton: &query.t,
            error: None,
            partage: false,
        }),
    ))
}

#[derive(Deserialize)]
pub struct NouveauForm {
    t: String,
    password: String,
    password2: String,
    /// « Ordinateur partagé » (`auth::partage`).
    partage: Option<String>,
}

/// `POST /mot-de-passe/nouveau`.
pub async fn nouveau(
    State(state): State<AppState>,
    session: Session,
    axum::Form(form): axum::Form<NouveauForm>,
) -> AppResult<Response> {
    let now = time::now();
    let verifie = jetons::verifier(&state.db, Genre::Reinit, &form.t, now)
        .await?
        .ok_or(AppError::NotFound)?;
    let erreur = if form.password.chars().count() < password::MIN_LENGTH {
        Some("Le mot de passe doit faire au moins 12 caractères.")
    } else if form.password != form.password2 {
        Some("Les deux mots de passe ne correspondent pas.")
    } else {
        None
    };
    if let Some(error) = erreur {
        // Le jeton n'est pas touché : la personne corrige et renvoie.
        let csrf = crate::auth::csrf_anonyme(&session).await?;
        return Ok(prive(
            StatusCode::BAD_REQUEST,
            web::html(NouveauPage {
                csrf: &csrf,
                email: &verifie.email,
                jeton: &form.t,
                error: Some(error),
                partage: form.partage.is_some(),
            }),
        ));
    }
    let hash = password::hash(form.password).await?;

    let mut tx = state.db.begin().await?;
    // Écriture d'abord : deux envois simultanés du même jeton, un seul passe.
    let Some(verifie) = jetons::consommer(&mut *tx, Genre::Reinit, &form.t, now).await? else {
        return Err(AppError::NotFound);
    };
    let user = verifie.user_id.ok_or(AppError::NotFound)?;
    // Nouvelle génération (au hasard, voir `auth::set_password`) : toute
    // session ouverte avant ne vaut plus rien ; leurs lignes sont effacées.
    let fait = sqlx::query(
        "UPDATE users SET password_hash = ?, session_epoch = 1 + abs(random() % 1000000000000)
          WHERE id = ?",
    )
    .bind(&hash)
    .bind(user)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if fait != 1 {
        return Err(AppError::NotFound);
    }
    sqlx::query(
        "DELETE FROM sessions WHERE id IN (SELECT session_id FROM user_sessions WHERE user_id = ?)",
    )
    .bind(user)
    .execute(&mut *tx)
    .await?;
    // Les connecteurs (Claude, applications) tiennent par leurs jetons, pas
    // par la session : on les révoque aussi.
    sqlx::query("DELETE FROM access_tokens WHERE user_id = ?")
        .bind(user)
        .execute(&mut *tx)
        .await?;
    crate::oauth::retirer_autorisations(&mut tx, user).await?;
    crate::appli::jetons::retirer_tout(&mut tx, user).await?;
    crate::push::oublier(&mut *tx, user).await?;
    tx.commit().await?;

    tracing::info!("mot de passe changé par le lien reçu par courriel");
    sign_in(&state, &session, user, form.partage.is_some()).await?;
    let app = crate::appli::connexion::suite(&session).await?;
    Ok(see_other(app.unwrap_or("/")))
}
