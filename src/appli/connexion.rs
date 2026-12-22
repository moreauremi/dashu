//! La connexion de l'app iPhone (ios/ARCHITECTURE.md § 2.1). L'app ouvre
//! `/app/connexion` dans le navigateur du système ; la personne se connecte
//! comme sur le site, touche « Continuer », et l'app reçoit un code.
//!
//! Même principe qu'OAuth (code, PKCE S256, `etat`), mais sans client ni
//! ressource : rien ici ne se croise avec le connecteur de Claude.

use askama::Template;
use axum::extract::{FromRequestParts, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use serde::{Deserialize, Serialize};
use tower_sessions::Session;

use super::jetons;
use crate::AppState;
use crate::auth::microsoft::PAR_MICROSOFT;
use crate::auth::session::{AFTER_LOGIN, Ctx, EPOCH, SIGNED_IN_AT};
use crate::oauth::challenge_valid;
use crate::rejoindre::{message, prive};
use crate::settings::appareils::device_label;
use crate::settings::suppression::recently_signed_in;
use crate::time;
use crate::web::{self, AppError, AppResult, see_other};

/// Où l'app attend le code. Une constante : aucune adresse de retour n'est
/// jamais lue dans une requête.
const RETOUR: &str = "dev.survol.app:";
/// La demande en cours, dans la session, sous sa propre clé.
const DEMANDE: &str = "app_connexion";
const DEMANDE_SECONDES: i64 = 600;
const PAGE: &str = "/app/connexion";

/// Ce que l'app demande. La session ne fait que ramener à la page après la
/// connexion ; c'est le formulaire, revérifié, qui décide.
#[derive(Clone, Serialize, Deserialize)]
struct Demande {
    defi: String,
    etat: String,
    /// `essai` (Xcode) ou `store`.
    canal: String,
    #[serde(default)]
    le: i64,
    /// L'app veut une vraie reconnexion, avant de supprimer un compte sans mot
    /// de passe. Rien ne s'y fie : la suppression regarde l'heure de connexion.
    #[serde(default)]
    reconfirmer: bool,
}

impl Demande {
    /// 400 si l'app n'a pas pu l'écrire. `etat` repart dans une adresse :
    /// seulement des caractères qui s'y écrivent tels quels.
    fn verifiee(mut self) -> AppResult<Self> {
        let etat_valable = (8..=200).contains(&self.etat.len())
            && self
                .etat
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
        if !challenge_valid(&self.defi)
            || !etat_valable
            || !matches!(self.canal.as_str(), "essai" | "store")
        {
            return Err(AppError::BadRequest(
                "Demande de connexion illisible : recommence depuis l'app.".into(),
            ));
        }
        self.le = time::now();
        Ok(self)
    }
}

async fn en_cours(session: &Session) -> AppResult<Option<Demande>> {
    Ok(session
        .get::<Demande>(DEMANDE)
        .await?
        .filter(|d| time::now() - d.le < DEMANDE_SECONDES))
}

/// La page à rouvrir après une connexion, quand l'app attend la réponse.
pub(crate) async fn suite(session: &Session) -> AppResult<Option<&'static str>> {
    Ok(en_cours(session).await?.map(|_| PAGE))
}

/// Pour la page de connexion : l'app attend, et la version de l'App Store ne
/// montre pas Google (règle 4.8 d'Apple).
pub(crate) async fn canal(session: &Session) -> AppResult<Option<String>> {
    Ok(en_cours(session).await?.map(|d| d.canal))
}

/// L'app attend une reconnexion : Microsoft doit redemander le mot de passe.
pub(crate) async fn reconfirmer(session: &Session) -> AppResult<bool> {
    Ok(en_cours(session).await?.is_some_and(|d| d.reconfirmer))
}

#[derive(Template)]
#[template(path = "appli/connexion.html")]
struct PageConnexion<'a> {
    csrf: &'a str,
    email: &'a str,
    compte: i64,
    demande: &'a Demande,
    /// Connexion trop ancienne pour confirmer : « Se reconnecter ».
    reconnecter: bool,
}

fn page(ctx: &Ctx, demande: &Demande, reconnecter: bool) -> Response {
    let mut response = prive(
        StatusCode::OK,
        web::html(PageConnexion {
            csrf: &ctx.csrf,
            email: &ctx.user.email,
            compte: ctx.user.id,
            demande,
            reconnecter,
        }),
    );
    // La réponse du formulaire repart vers l'app : la CSP doit la nommer.
    if let Ok(csp) = HeaderValue::from_str(&web::headers::csp_with_form_action(RETOUR)) {
        response
            .headers_mut()
            .insert(header::CONTENT_SECURITY_POLICY, csp);
    }
    response
}

fn agent(parts: &Parts) -> &str {
    parts
        .headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
}

/// Ce qui ferme la page à tout le monde. Un ordinateur n'a pas l'app : une
/// demande qui y arrive vient d'un lien piégé.
fn ferme(state: &AppState, parts: &Parts) -> Option<Response> {
    if !state.config.app_ios {
        return Some(message(
            StatusCode::SERVICE_UNAVAILABLE,
            "App fermée pour l'instant",
            "La connexion depuis l'app est fermée pour l'instant. Réessaie plus tard.",
            false,
        ));
    }
    ["Windows", "Android", "Linux", "CrOS"]
        .iter()
        .any(|systeme| agent(parts).contains(systeme))
        .then(|| {
            message(
                StatusCode::FORBIDDEN,
                "Ouvre l'app sur ton iPhone",
                "Cette page ne sert qu'à l'app iPhone de Survol. Si quelqu'un t'a envoyé ce lien, ferme cette page.",
                false,
            )
        })
}

/// La session de la personne, ou la redirection vers la connexion, qui
/// ramènera ici.
async fn connecte(
    state: &AppState,
    session: &Session,
    parts: &mut Parts,
    demande: &Demande,
) -> AppResult<Result<Ctx, Response>> {
    let garder = async || -> AppResult<()> {
        // Session anonyme : elle expire vite (voir `csrf_anonyme`).
        crate::auth::csrf_anonyme(session).await?;
        session.insert(DEMANDE, demande).await?;
        Ok(())
    };
    garder().await?;
    let ctx = match Ctx::from_request_parts(parts, state).await {
        Ok(ctx) => ctx,
        Err(refus) => {
            // `Ctx` a pu vider une session morte, ou retenir l'adresse de la
            // page : la demande suffit.
            garder().await?;
            session.remove::<String>(AFTER_LOGIN).await?;
            return Ok(Err(refus));
        }
    };
    if let Some(ecole) = ctx.user.organisation_id
        && !super::ouverte(&state.db, ecole).await?
    {
        return Ok(Err(message(
            StatusCode::FORBIDDEN,
            "Pas encore pour ton école",
            "L'app iPhone n'est pas encore ouverte aux comptes de ton école. Survol marche dans Safari.",
            false,
        )));
    }
    Ok(Ok(ctx))
}

#[derive(Deserialize)]
pub struct Parametres {
    defi: Option<String>,
    etat: Option<String>,
    canal: Option<String>,
    /// Présent : la session ouverte ne suffit pas, il faut se reconnecter.
    reauth: Option<String>,
}

/// `GET /app/connexion?defi&etat&canal[&reauth=1]`, puis `/app/connexion` au
/// retour de la connexion. La page n'est jamais sautée.
pub async fn ouvrir(
    State(state): State<AppState>,
    session: Session,
    Query(p): Query<Parametres>,
    mut parts: Parts,
) -> AppResult<Response> {
    if let Some(refus) = ferme(&state, &parts) {
        return Ok(refus);
    }
    let demande = if p.defi.is_some() || p.etat.is_some() || p.canal.is_some() {
        Demande {
            defi: p.defi.unwrap_or_default(),
            etat: p.etat.unwrap_or_default(),
            canal: p.canal.unwrap_or_default(),
            le: 0,
            reconfirmer: p.reauth.is_some(),
        }
        .verifiee()?
    } else {
        en_cours(&session).await?.ok_or_else(|| {
            AppError::BadRequest("Aucune connexion en cours : recommence depuis l'app.".into())
        })?
    };
    Ok(
        match connecte(&state, &session, &mut parts, &demande).await? {
            Ok(ctx) => {
                // Un lien ne déconnecte personne : la page propose, le bouton agit.
                let connecte_le = session.get::<i64>(SIGNED_IN_AT).await?;
                page(
                    &ctx,
                    &demande,
                    demande.reconfirmer && !recently_signed_in(connecte_le, time::now()),
                )
            }
            Err(refus) => refus,
        },
    )
}

#[derive(Deserialize)]
pub struct Accord {
    defi: String,
    etat: String,
    canal: String,
    /// Le compte montré par la page.
    compte: i64,
    action: String,
}

/// `POST /app/connexion` : « Continuer », « Changer de compte » ou « Se
/// reconnecter ».
pub async fn accorder(
    State(state): State<AppState>,
    session: Session,
    mut parts: Parts,
    axum::Form(form): axum::Form<Accord>,
) -> AppResult<Response> {
    if let Some(refus) = ferme(&state, &parts) {
        return Ok(refus);
    }
    let demande = Demande {
        defi: form.defi,
        etat: form.etat,
        canal: form.canal,
        le: 0,
        reconfirmer: form.action == "reconnecter",
    }
    .verifiee()?;
    if matches!(form.action.as_str(), "changer" | "reconnecter") {
        session.flush().await?;
        crate::auth::csrf_anonyme(&session).await?;
        session.insert(DEMANDE, &demande).await?;
        return Ok(see_other("/login"));
    }
    let ctx = match connecte(&state, &session, &mut parts, &demande).await? {
        Ok(ctx) => ctx,
        Err(refus) => return Ok(refus),
    };
    // Un autre onglet a changé de compte entre-temps : la page est remontrée.
    if form.action != "continuer" || form.compte != ctx.user.id {
        return Ok(page(&ctx, &demande, false));
    }
    let appareil = device_label(agent(&parts));
    let nom = format!(
        "App Survol · {}",
        appareil.split(" · ").next().unwrap_or("iPhone")
    );
    let code = jetons::donner_code(
        &state.db,
        &jetons::Accord {
            compte: ctx.user.id,
            nom: &nom,
            defi: &demande.defi,
            // L'heure de la connexion au site, pas celle de « Continuer » : une
            // session vieille de vingt jours ne vaut pas une reconnexion.
            connecte_le: session.get::<i64>(SIGNED_IN_AT).await?.unwrap_or(0),
            session_epoch: session.get::<i64>(EPOCH).await?.unwrap_or(0),
            par_microsoft: session.get::<bool>(PAR_MICROSOFT).await?.unwrap_or(false),
        },
    )
    .await?;
    session.remove::<Demande>(DEMANDE).await?;
    Ok(prive(
        StatusCode::SEE_OTHER,
        see_other(&format!(
            "{RETOUR}/retour?code={code}&etat={}",
            demande.etat
        )),
    ))
}
