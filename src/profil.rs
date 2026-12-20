//! Fenêtre de profil de la première connexion (tableau de bord).
//!
//! Elle s'ouvre sur le tableau de bord tant que le compte n'a pas de nom
//! d'utilisateur, et une fois pour chaque compte qui n'a pas encore vu la
//! visite guidée (un compte créé par lien d'école ou par Microsoft a déjà son
//! nom, mais pas ses prénom, nom et photo). La visite guidée ne part
//! qu'ensuite (`Ctx::shell`). Le nom d'utilisateur est obligatoire ; le reste
//! est facultatif. L'enregistrement réutilise les fonctions des Réglages.
//!
//! « Profil déjà rempli » vit dans la session, pas dans la base : un compte
//! qui se reconnecte avant d'avoir terminé la visite revoit la fenêtre, déjà
//! remplie, d'un clic. Pas de migration pour cela.

use axum::extract::State;
use axum::response::Response;
use serde::Deserialize;
use sqlx::SqlitePool;
use tower_sessions::Session;

use crate::AppState;
use crate::auth::session::Ctx;
use crate::settings::profile::{NAME_MAX_CHARS, clean, remove_avatar, store_names};
use crate::web::{AppResult, see_other};
use crate::{dashboard, noms};

/// Clé de session : la fenêtre a été remplie.
const VU: &str = "profil_vu";

/// Le compte doit remplir la fenêtre : pas de nom d'utilisateur, ou visite
/// guidée à venir et fenêtre pas encore remplie. Jamais dans la démo statique.
pub async fn a_remplir(
    db: &SqlitePool,
    session: &Session,
    user: i64,
    visite_a_voir: bool,
) -> AppResult<bool> {
    if crate::DEMO {
        return Ok(false);
    }
    if visite_a_voir && !session.get::<bool>(VU).await?.unwrap_or(false) {
        return Ok(true);
    }
    Ok(noms::reglages(db, user).await?.0.is_none())
}

/// Ce que la personne vient d'envoyer.
#[derive(Deserialize)]
pub struct Saisie {
    first_name: String,
    last_name: String,
    username: String,
}

/// Ce que montre le gabarit (`dashboard/page.html`).
pub struct Fenetre {
    pub first_name: String,
    pub last_name: String,
    pub username: String,
    /// Compte d'une école : « camarades », sinon « proches ».
    pub ecole: bool,
    pub max: usize,
    /// Le compte a été pré-rempli par ce fournisseur (`auth::profil_externe`).
    pub fournisseur: Option<&'static str>,
    pub erreur_noms: Option<String>,
    pub erreur_nom: Option<String>,
}

/// La saisie à remettre dans les champs, avec le refus à montrer s'il y en a un.
pub struct Reprise {
    saisie: Saisie,
    sur_les_noms: bool,
    message: Option<String>,
}

/// Le fournisseur qui a rempli le profil, si quelque chose en est resté :
/// tentative faite (`profil_externe_le`) et prénom, nom ou photo présents.
/// Microsoft si le compte y est lié, sinon Google (seule autre connexion).
async fn fournisseur(db: &SqlitePool, user: i64) -> sqlx::Result<Option<&'static str>> {
    let ligne: Option<(bool, bool)> = sqlx::query_as(
        "SELECT profil_externe_le IS NOT NULL
                AND (first_name != '' OR last_name != '' OR avatar IS NOT NULL),
                entra_oid IS NOT NULL
           FROM users WHERE id = ?",
    )
    .bind(user)
    .fetch_optional(db)
    .await?;
    Ok(match ligne {
        Some((true, true)) => Some("Microsoft"),
        Some((true, false)) => Some("Google"),
        _ => None,
    })
}

/// La fenêtre à montrer sur ce tableau de bord, s'il faut la montrer.
pub async fn fenetre(
    db: &SqlitePool,
    ctx: &Ctx,
    reprise: Option<Reprise>,
) -> AppResult<Option<Fenetre>> {
    if !a_remplir(db, &ctx.session, ctx.user.id, ctx.user.visite_a_voir).await? {
        return Ok(None);
    }
    let ecole = ctx.user.organisation_id.is_some();
    let fournisseur = fournisseur(db, ctx.user.id).await?;
    if let Some(Reprise {
        saisie,
        sur_les_noms,
        message,
    }) = reprise
    {
        let (erreur_noms, erreur_nom) = match (message, sur_les_noms) {
            (Some(message), true) => (Some(message), None),
            (message, _) => (None, message),
        };
        return Ok(Some(Fenetre {
            first_name: saisie.first_name,
            last_name: saisie.last_name,
            username: saisie.username.trim_start_matches('@').to_string(),
            ecole,
            max: NAME_MAX_CHARS,
            fournisseur,
            erreur_noms,
            erreur_nom,
        }));
    }
    let username = match noms::reglages(db, ctx.user.id).await?.0 {
        Some(nom) => nom,
        None if ecole => {
            noms::proposer_ecole(db, &ctx.user.first_name, &ctx.user.last_name).await?
        }
        None => noms::proposer(db, &ctx.user.email).await?,
    };
    Ok(Some(Fenetre {
        first_name: ctx.user.first_name.clone(),
        last_name: ctx.user.last_name.clone(),
        username,
        ecole,
        max: NAME_MAX_CHARS,
        fournisseur,
        erreur_noms: None,
        erreur_nom: None,
    }))
}

/// `POST /profil/premiere` : le nom d'utilisateur d'abord (un refus n'écrit
/// rien), puis les prénom et nom. Succès : retour au tableau de bord, où la
/// visite guidée peut partir. Refus : le tableau de bord, fenêtre rouverte.
pub async fn premiere(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(saisie): axum::Form<Saisie>,
) -> AppResult<Response> {
    let refus = |saisie, sur_les_noms, message| Reprise {
        saisie,
        sur_les_noms,
        message: Some(message),
    };
    let (first, last) = match (clean(&saisie.first_name), clean(&saisie.last_name)) {
        (Ok(first), Ok(last)) => (first, last),
        (Err(message), _) | (_, Err(message)) => {
            return dashboard::rendre(ctx, &state, Some(refus(saisie, true, message))).await;
        }
    };
    if let Err(message) = noms::choisir(&state.db, ctx.user.id, &saisie.username).await? {
        return dashboard::rendre(ctx, &state, Some(refus(saisie, false, message))).await;
    }
    store_names(&state.db, ctx.user.id, &first, &last).await?;
    ctx.session.insert(VU, true).await?;
    Ok(see_other("/"))
}

/// `POST /profil/photo/retirer` : « Retirer » la photo (celle d'un fournisseur
/// peut arriver sans que la personne l'ait choisie). Même suppression que les
/// Réglages ; la fenêtre revient avec ce qui était tapé.
pub async fn retirer_photo(
    mut ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(saisie): axum::Form<Saisie>,
) -> AppResult<Response> {
    remove_avatar(&state.db, ctx.user.id).await?;
    // Le compte a été lu avant : la page ne doit plus montrer la photo.
    ctx.user.has_avatar = false;
    let reprise = Reprise {
        saisie,
        sur_les_noms: false,
        message: None,
    };
    dashboard::rendre(ctx, &state, Some(reprise)).await
}
