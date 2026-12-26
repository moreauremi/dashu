//! « Mon école » : l'annuaire des comptes d'une même école (lot A de la spec
//! annuaire-messagerie).
//!
//! L'école ne se lit jamais dans un formulaire : c'est celle du compte, relue
//! en base par `Ctx` à chaque requête. Fermé par défaut (`annuaire_ecole`) :
//! sans l'ouverture par la console, ou hors d'une école, toute la famille
//! `/mon-ecole…` répond 404. Rien d'autre que le nom, le `@nom` et, si la
//! personne l'a coché, la photo : jamais l'adresse.

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::commands::fold;
use crate::web::{self, AppError, AppResult, see_other};

/// Personnes par page.
const PAR_PAGE: i64 = 30;
/// Sous ce nombre de signes, la recherche est ignorée.
const RECHERCHE_MIN: usize = 2;

/// L'annuaire de cette école est-il ouvert ? (Faux pour une école clôturée.)
pub async fn ouvert(db: &SqlitePool, organisation: i64) -> sqlx::Result<bool> {
    let ouvert: Option<bool> = sqlx::query_scalar(
        "SELECT annuaire_ecole FROM organisations WHERE id = ? AND closed_at IS NULL",
    )
    .bind(organisation)
    .fetch_optional(db)
    .await?;
    Ok(ouvert.unwrap_or(false))
}

/// Ouvre ou ferme l'annuaire d'une école (console).
pub async fn regler(db: &SqlitePool, organisation: i64, on: bool) -> anyhow::Result<()> {
    let fait = sqlx::query("UPDATE organisations SET annuaire_ecole = ? WHERE id = ?")
        .bind(on)
        .bind(organisation)
        .execute(db)
        .await?
        .rows_affected();
    anyhow::ensure!(fait == 1, "aucune organisation n° {organisation}");
    Ok(())
}

/// Garde de la famille `/mon-ecole…` : l'école du compte, sinon 404.
fn garde(ctx: &Ctx) -> AppResult<i64> {
    match ctx.user.organisation_id {
        Some(ecole) if ctx.annuaire => Ok(ecole),
        _ => Err(AppError::NotFound),
    }
}

/// « Montrer ma photo dans l'annuaire de mon école » (Réglages › Compte).
pub async fn regler_photo(db: &SqlitePool, user: i64, oui: bool) -> sqlx::Result<()> {
    sqlx::query("UPDATE users SET annuaire_photo = ? WHERE id = ?")
        .bind(oui)
        .bind(user)
        .execute(db)
        .await?;
    Ok(())
}

/// La case photo du compte (page Compte).
pub async fn photo_montree(db: &SqlitePool, user: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT annuaire_photo FROM users WHERE id = ?")
        .bind(user)
        .fetch_one(db)
        .await
}

struct Personne {
    id: i64,
    nom: String,
    arobase: String,
    initiales: String,
    couleur: String,
    photo: bool,
    admin: bool,
}

#[derive(Deserialize)]
pub struct Recherche {
    q: Option<String>,
    page: Option<i64>,
}

struct Liste {
    personnes: Vec<Personne>,
    q: String,
    page: i64,
    suivante: bool,
    /// Mes espaces (propriétaire, hors Perso) : de quoi inviter.
    espaces: Vec<(i64, String)>,
    /// La messagerie est ouverte : « Écrire ».
    messages: bool,
    signalement: bool,
}

async fn lister(ctx: &Ctx, db: &SqlitePool, ecole: i64, form: Recherche) -> AppResult<Liste> {
    // « @nom » se cherche comme « nom ». Minuscules sans accents, des deux côtés.
    let q = fold(form.q.unwrap_or_default().trim().trim_start_matches('@'));
    let q = if q.chars().count() < RECHERCHE_MIN {
        String::new()
    } else {
        q
    };
    let page = form.page.unwrap_or(1).clamp(1, 1_000);
    // L'école et le compte viennent de `Ctx`, jamais de la requête. Les non
    // trouvables, les sans-nom et soi-même ne sortent pas.
    // raccourci : toute l'école est lue (sans les photos) puis triée et
    // découpée ici, car SQLite ne range pas « Émilie » avec les E ; à revoir
    // au-delà de quelques milliers de comptes par école.
    let rows: Vec<(i64, String, String, String, String, bool, bool)> = sqlx::query_as(
        "SELECT u.id, u.first_name, u.last_name, u.username, u.avatar_color,
                u.annuaire_photo = 1 AND u.avatar IS NOT NULL, u.org_admin
           FROM users u
          WHERE u.organisation_id = ?1 AND u.id != ?2
            AND u.trouvable = 1 AND u.username IS NOT NULL
            AND u.suspended_at IS NULL
            AND u.id NOT IN (SELECT autre_id FROM blocages_mutuels WHERE user_id = ?2)",
    )
    .bind(ecole)
    .bind(ctx.user.id)
    .fetch_all(db)
    .await?;
    let mut rows: Vec<_> = rows
        .into_iter()
        .filter(|(_, prenom, nom, username, ..)| {
            q.is_empty()
                || [prenom, nom, username]
                    .iter()
                    .any(|t| fold(t).starts_with(&q))
        })
        .map(|ligne| (fold(&ligne.1), fold(&ligne.2), ligne))
        .collect();
    rows.sort_by(|a, b| (&a.0, &a.1, &a.2.3).cmp(&(&b.0, &b.1, &b.2.3)));
    let debut = ((page - 1) * PAR_PAGE) as usize;
    let suivante = rows.len() > debut + PAR_PAGE as usize;
    let personnes = rows
        .into_iter()
        .skip(debut)
        .take(PAR_PAGE as usize)
        .map(
            |(_, _, (id, prenom, nom, username, couleur, photo, admin))| {
                let initiale = |s: &str| s.trim().chars().next();
                let initiales: String = [initiale(&prenom), initiale(&nom)]
                    .into_iter()
                    .flatten()
                    .collect::<String>()
                    .to_uppercase();
                let complet = format!("{prenom} {nom}").trim().to_string();
                Personne {
                    id,
                    // Sans prénom ni nom : le `@nom`, jamais l'adresse.
                    nom: if complet.is_empty() {
                        format!("@{username}")
                    } else {
                        complet
                    },
                    initiales: if initiales.is_empty() {
                        username.chars().take(1).collect::<String>().to_uppercase()
                    } else {
                        initiales
                    },
                    arobase: format!("@{username}"),
                    couleur,
                    photo,
                    admin,
                }
            },
        )
        .collect();
    let espaces = ctx
        .spaces
        .iter()
        .filter(|s| s.owner_id == ctx.user.id && !s.is_overview())
        .map(|s| (s.id, s.name.clone()))
        .collect();
    Ok(Liste {
        personnes,
        q,
        page,
        suivante,
        espaces,
        messages: ctx.messages.is_some(),
        signalement: ctx.signalement,
    })
}

#[derive(Template)]
#[template(path = "mon_ecole/page.html")]
struct Page {
    shell: Shell,
    nom: String,
    liste: Liste,
}

#[derive(Template)]
#[template(path = "mon_ecole/_liste.html")]
struct Fragment {
    liste: Liste,
}

/// `GET /mon-ecole`
pub async fn page(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(form): Query<Recherche>,
) -> AppResult<Response> {
    let ecole = garde(&ctx)?;
    let nom: String = sqlx::query_scalar("SELECT nom FROM organisations WHERE id = ?")
        .bind(ecole)
        .fetch_one(&state.db)
        .await?;
    let liste = lister(&ctx, &state.db, ecole, form).await?;
    Ok(web::html(Page {
        nom,
        liste,
        shell: ctx.shell("mon-ecole").await?,
    }))
}

/// `GET /mon-ecole/liste?q=` : la liste seule (recherche à la frappe).
pub async fn fragment(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(form): Query<Recherche>,
) -> AppResult<Response> {
    let ecole = garde(&ctx)?;
    let liste = lister(&ctx, &state.db, ecole, form).await?;
    Ok(web::html(Fragment { liste }))
}

/// `GET /mon-ecole/photo/{id}` : la photo d'un camarade, seulement s'il l'a
/// cochée, s'il est dans l'annuaire et dans la même école. Sinon 404, sans
/// dire laquelle de ces conditions manque.
pub async fn photo(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let ecole = garde(&ctx)?;
    let jpeg = sqlx::query_scalar::<_, Option<Vec<u8>>>(
        "SELECT avatar FROM users
          WHERE id = ? AND organisation_id = ? AND trouvable = 1
            AND username IS NOT NULL AND annuaire_photo = 1 AND suspended_at IS NULL
            AND id NOT IN (SELECT autre_id FROM blocages_mutuels WHERE user_id = ?)",
    )
    .bind(id)
    .bind(ecole)
    .bind(ctx.user.id)
    .fetch_optional(&state.db)
    .await?
    .flatten();
    let jpeg = jpeg.ok_or(AppError::NotFound)?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            // Revalidée à chaque affichage : une photo décochée ne reste pas
            // dans le navigateur des camarades.
            (header::CACHE_CONTROL, "private, no-cache"),
        ],
        jpeg,
    )
        .into_response())
}

#[derive(Deserialize)]
pub struct InviterForm {
    space: i64,
    membre: String,
}

/// `POST /mon-ecole/inviter` : l'invitation d'espace existante, depuis la
/// liste. Même règles (propriétaire, même école, `@nom` trouvable, plafonds).
pub async fn inviter(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<InviterForm>,
) -> AppResult<Response> {
    garde(&ctx)?;
    crate::spaces::invite(
        ctx,
        State(state),
        Path(form.space),
        axum::Form(crate::spaces::InviteForm {
            membre: form.membre,
            ..Default::default()
        }),
    )
    .await
}

#[derive(Deserialize)]
pub struct PhotoForm {
    /// Case cochée : présente ; décochée : absente.
    photo: Option<String>,
}

/// `POST /settings/profil/annuaire-photo`
pub async fn enregistrer_photo(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<PhotoForm>,
) -> AppResult<Response> {
    // Toujours permis à un compte d'école, même fermée : on retire son accord
    // quand on veut. La photo, elle, n'est servie que si l'annuaire est ouvert.
    if ctx.user.organisation_id.is_none() {
        return Err(AppError::NotFound);
    }
    let oui = form.photo.is_some();
    regler_photo(&state.db, ctx.user.id, oui).await?;
    ctx.flash_ok(if oui {
        "Ta photo est visible dans l'annuaire de ton école"
    } else {
        "Ta photo n'est plus visible dans l'annuaire de ton école"
    })
    .await?;
    Ok(see_other("/settings/compte"))
}
