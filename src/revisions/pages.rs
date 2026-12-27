//! Les pages de Révisions : l'accueil (paquets et fiches à revoir), un paquet,
//! l'import, la séance du jour. Les règles et la base sont dans `super`.
//!
//! Aucune page n'a de garde de module : un module coupé répond 404 par le
//! middleware. Les pages (GET) passent par `registry::guard` pour l'outil
//! masqué dans l'espace ; les écritures n'en ont pas besoin. Tout identifiant
//! reçu est revérifié contre `space_access` par `super` : un identifiant
//! interdit répond comme un identifiant inconnu (404).

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::NaiveDate;
use serde::Deserialize;

use super::{
    CarteSeance, PAR_SEANCE, Paquet, aujourdhui, importer, place_du_jour, prochaine_echeance,
    repondre, seance,
};
use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::registry;
use crate::spaces::{Space, SpaceTag};
use crate::time;
use crate::web::{self, AppError, AppResult, see_other};

/// « 1 fiche », « 12 fiches ».
fn fiches(n: i64) -> String {
    format!("{n} fiche{}", if n > 1 { "s" } else { "" })
}

/// Début des adresses de l'espace de la requête : `/e/ecole`.
fn base(ctx: &Ctx) -> String {
    format!("/e/{}", ctx.active.slug)
}

fn jour_de(texte: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(texte, "%Y-%m-%d").ok()
}

/// « demain », « le 3 janv. » ; « à revoir » si l'échéance est passée ou
/// d'aujourd'hui.
fn quand(echeance: &str, aujourdhui: NaiveDate) -> String {
    match jour_de(echeance) {
        Some(j) if j == aujourdhui + chrono::Duration::days(1) => "demain".to_string(),
        Some(j) if j > aujourdhui => format!("le {}", time::date_short(j)),
        _ => "à revoir".to_string(),
    }
}

// ---------------------------------------------------------------------
// Accueil
// ---------------------------------------------------------------------

struct LignePaquet {
    id: i64,
    nom: String,
    resume: String,
    tag: Option<SpaceTag>,
}

#[derive(Template)]
#[template(path = "revisions/accueil.html")]
struct AccueilPage {
    shell: Shell,
    sous_titre: String,
    a_revoir: i64,
    /// Ce qu'on dit quand il n'y a rien à revoir (prochaine échéance).
    vide: String,
    paquets: Vec<LignePaquet>,
    spaces: Vec<Space>,
    space_id: i64,
}

fn resume(p: &Paquet) -> String {
    if p.total == 0 {
        return "Vide".to_string();
    }
    match p.dues + p.nouvelles {
        0 => format!("{} · à jour", fiches(p.total)),
        n => format!("{} · {n} à revoir", fiches(p.total)),
    }
}

/// `GET /revisions`
pub async fn home(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    if let Some(back) = registry::guard(&ctx, "revisions").await? {
        return Ok(back);
    }
    let jour = aujourdhui();
    // Tous les espaces du compte, quel que soit l'espace actif : un paquet
    // créé dans Perso se voit et se révise aussi depuis École.
    let scope = None;
    let paquets = super::paquets(&state.db, ctx.user.id, scope, jour).await?;
    let place = place_du_jour(&state.db, ctx.user.id, jour).await?;
    let dues: i64 = paquets.iter().map(|p| p.dues).sum();
    let nouvelles: i64 = paquets.iter().map(|p| p.nouvelles).sum();
    let a_revoir = dues + nouvelles.min(place);
    let vide = if a_revoir > 0 || paquets.is_empty() {
        String::new()
    } else {
        match prochaine_echeance(&state.db, ctx.user.id, scope, jour).await? {
            Some((j, n)) => format!(
                "Prochaine séance {} : {}.",
                if (j - jour).num_days() == 1 {
                    "demain".to_string()
                } else {
                    format!("le {}", time::date_short(j))
                },
                fiches(n)
            ),
            None => "Rien à revoir aujourd'hui.".to_string(),
        }
    };
    let sous_titre = if a_revoir > 0 {
        format!("{a_revoir} à revoir")
    } else {
        "Rien à revoir".to_string()
    };
    Ok(web::html(AccueilPage {
        sous_titre,
        a_revoir,
        vide,
        paquets: paquets
            .iter()
            .map(|p| LignePaquet {
                id: p.id,
                nom: p.nom.clone(),
                resume: resume(p),
                // Chaque paquet dit son espace, y compris l'espace actif.
                tag: ctx.space_by_id(p.space_id).map(|s| SpaceTag {
                    name: s.name.clone(),
                    color: s.color.clone(),
                }),
            })
            .collect(),
        spaces: ctx.spaces.clone(),
        space_id: ctx.active.id,
        shell: ctx.shell("revisions").await?,
    }))
}

#[derive(Deserialize)]
pub struct NouveauPaquet {
    nom: String,
    space_id: i64,
}

/// `POST /revisions/paquets`
pub async fn creer_paquet(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<NouveauPaquet>,
) -> AppResult<Response> {
    let id = super::creer_paquet(&state.db, ctx.user.id, form.space_id, &form.nom).await?;
    ctx.flash_ok("Paquet créé").await?;
    Ok(see_other(&format!("/revisions/paquets/{id}")))
}

// ---------------------------------------------------------------------
// Un paquet
// ---------------------------------------------------------------------

struct LigneCarte {
    id: i64,
    question: String,
    reponse: String,
    etat: String,
}

#[derive(Template)]
#[template(path = "revisions/paquet.html")]
struct PaquetPage {
    shell: Shell,
    id: i64,
    nom: String,
    espace: String,
    total: String,
    cartes: Vec<LigneCarte>,
    spaces: Vec<Space>,
    space_id: i64,
    /// Peut déplacer et supprimer le paquet (son créateur, ou le propriétaire de l'espace).
    peut_gerer: bool,
    /// « Ajouter une fiche » reste déplié après un ajout : on en saisit plusieurs à la suite.
    ajout: bool,
    retour: String,
}

#[derive(Deserialize)]
pub struct PaquetQuery {
    ajout: Option<String>,
}

/// `GET /revisions/paquets/{id}`
pub async fn paquet(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<PaquetQuery>,
) -> AppResult<Response> {
    let base_paquet = super::paquet_de(&state.db, ctx.user.id, id).await?;
    let cartes = super::cartes_du_paquet(&state.db, ctx.user.id, id).await?;
    let jour = aujourdhui();
    let espace = ctx
        .space_by_id(base_paquet.space_id)
        .map(|s| s.name.clone())
        .unwrap_or_default();
    Ok(web::html(PaquetPage {
        id,
        nom: base_paquet.nom,
        espace,
        total: fiches(i64::try_from(cartes.len()).unwrap_or(i64::MAX)),
        cartes: cartes
            .into_iter()
            .map(|c| LigneCarte {
                etat: match (c.etape, c.echeance.as_deref()) {
                    (Some(0), _) => "à revoir".to_string(),
                    (Some(n), Some(e)) => format!("étape {n} · {}", quand(e, jour)),
                    _ => "nouvelle".to_string(),
                },
                id: c.id,
                question: c.question,
                reponse: c.reponse,
            })
            .collect(),
        spaces: ctx.spaces.clone(),
        space_id: base_paquet.space_id,
        peut_gerer: base_paquet.gerable == 1,
        ajout: query.ajout.is_some(),
        retour: format!("{}/revisions", base(&ctx)),
        shell: ctx.shell("revisions").await?,
    }))
}

#[derive(Deserialize)]
pub struct Nom {
    nom: String,
}

/// `POST /revisions/paquets/{id}` : renommer.
pub async fn renommer(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<Nom>,
) -> AppResult<Response> {
    super::renommer_paquet(&state.db, ctx.user.id, id, &form.nom).await?;
    ctx.flash_ok("Paquet renommé").await?;
    Ok(see_other(&format!("/revisions/paquets/{id}")))
}

#[derive(Deserialize)]
pub struct Deplacement {
    space_id: i64,
}

/// `POST /revisions/paquets/{id}/deplacer` : vers un autre espace du compte.
pub async fn deplacer(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<Deplacement>,
) -> AppResult<Response> {
    super::deplacer_paquet(&state.db, ctx.user.id, id, form.space_id).await?;
    ctx.flash_ok("Paquet déplacé").await?;
    Ok(see_other(&format!("/revisions/paquets/{id}")))
}

/// `POST /revisions/paquets/{id}/supprimer`
pub async fn supprimer(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    super::supprimer_paquet(&state.db, ctx.user.id, id).await?;
    ctx.flash_ok("Paquet supprimé").await?;
    Ok(see_other(&format!("{}/revisions", base(&ctx))))
}

#[derive(Deserialize)]
pub struct Fiche {
    question: String,
    reponse: String,
}

/// `POST /revisions/paquets/{id}/cartes` : ajouter une fiche.
pub async fn ajouter_carte(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<Fiche>,
) -> AppResult<Response> {
    super::ajouter_carte(&state.db, ctx.user.id, id, &form.question, &form.reponse).await?;
    ctx.flash_ok("Fiche ajoutée").await?;
    Ok(see_other(&format!("/revisions/paquets/{id}?ajout=1")))
}

/// `POST /revisions/cartes/{id}` : modifier une fiche.
pub async fn modifier_carte(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<Fiche>,
) -> AppResult<Response> {
    let carte = super::carte_de(&state.db, ctx.user.id, id).await?;
    super::modifier_carte(&state.db, ctx.user.id, id, &form.question, &form.reponse).await?;
    ctx.flash_ok("Fiche enregistrée").await?;
    Ok(see_other(&format!(
        "/revisions/paquets/{}",
        carte.paquet_id
    )))
}

/// `POST /revisions/cartes/{id}/supprimer`
pub async fn supprimer_carte(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let carte = super::carte_de(&state.db, ctx.user.id, id).await?;
    super::supprimer_carte(&state.db, ctx.user.id, id).await?;
    ctx.flash_ok("Fiche supprimée").await?;
    Ok(see_other(&format!(
        "/revisions/paquets/{}",
        carte.paquet_id
    )))
}

// ---------------------------------------------------------------------
// Import et export
// ---------------------------------------------------------------------

#[derive(Template)]
#[template(path = "revisions/importer.html")]
struct ImporterPage {
    shell: Shell,
    id: i64,
    nom: String,
    texte: String,
    erreur: Option<String>,
}

async fn page_import(
    ctx: &Ctx,
    state: &AppState,
    id: i64,
    texte: String,
    erreur: Option<String>,
) -> AppResult<Response> {
    let paquet = super::paquet_de(&state.db, ctx.user.id, id).await?;
    Ok(web::html(ImporterPage {
        id,
        nom: paquet.nom,
        texte,
        erreur,
        shell: ctx.shell("revisions").await?,
    }))
}

/// `GET /revisions/paquets/{id}/importer`
pub async fn importer_page(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    page_import(&ctx, &state, id, String::new(), None).await
}

#[derive(Deserialize)]
pub struct Texte {
    #[serde(default)]
    texte: String,
}

/// `POST /revisions/paquets/{id}/importer` : tout ou rien. Un refus remontre
/// le formulaire avec le texte collé et les lignes refusées.
pub async fn importer_envoi(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<Texte>,
) -> AppResult<Response> {
    match importer(&state.db, ctx.user.id, id, &form.texte).await {
        Ok(fait) => {
            let doublons = match fait.doublons {
                0 => String::new(),
                1 => " (1 doublon ignoré)".to_string(),
                n => format!(" ({n} doublons ignorés)"),
            };
            ctx.flash_ok(format!(
                "{} importée{}{doublons}",
                fiches(i64::try_from(fait.creees).unwrap_or(i64::MAX)),
                if fait.creees > 1 { "s" } else { "" }
            ))
            .await?;
            Ok(see_other(&format!("/revisions/paquets/{id}")))
        }
        Err(AppError::BadRequest(message)) => {
            let page = page_import(&ctx, &state, id, form.texte, Some(message)).await?;
            Ok((StatusCode::BAD_REQUEST, page).into_response())
        }
        Err(e) => Err(e),
    }
}

/// `GET /revisions/paquets/{id}/export.csv`
pub async fn exporter(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let (nom, csv) = super::exporter(&state.db, ctx.user.id, id).await?;
    Ok(crate::notes::export::download(
        csv.into_bytes(),
        "text/csv; charset=utf-8",
        &crate::notes::export::file_name(&nom, "csv"),
    ))
}

// ---------------------------------------------------------------------
// Séance
// ---------------------------------------------------------------------

#[derive(Template)]
#[template(path = "revisions/seance.html")]
struct SeancePage {
    shell: Shell,
    sous_titre: String,
    retour: String,
    carte: Option<CarteSeance>,
    /// Les 50 fiches sont faites et il en reste : « Continuer ? ».
    pause: bool,
    fait: usize,
    /// Le bilan quand il n'y a plus rien à montrer.
    titre_fin: String,
    suite_fin: String,
    aucun_paquet: bool,
}

#[derive(Deserialize)]
pub struct SeanceQuery {
    /// Fiches déjà faites dans cette séance (le serveur ne retient rien).
    #[serde(default)]
    fait: usize,
}

/// `GET /revisions/seance` : une fiche à la fois. `fait` compte les fiches de
/// la séance pour proposer une pause à 50.
pub async fn seance_page(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(query): Query<SeanceQuery>,
) -> AppResult<Response> {
    if let Some(back) = registry::guard(&ctx, "revisions").await? {
        return Ok(back);
    }
    let jour = aujourdhui();
    let scope = None; // comme l'accueil : la séance reprend tous les espaces
    let s = seance(&state.db, ctx.user.id, scope, jour).await?;
    let pause = query.fait >= PAR_SEANCE && !s.file.is_empty();
    let carte = if pause { None } else { s.file.first().cloned() };
    let fini = !pause && carte.is_none();
    let mut titre_fin = String::new();
    let mut suite_fin = String::new();
    let mut aucun_paquet = false;
    if fini {
        aucun_paquet = super::paquets(&state.db, ctx.user.id, scope, jour)
            .await?
            .is_empty();
        titre_fin = if query.fait > 0 {
            "Terminé pour aujourd'hui".to_string()
        } else {
            "Rien à revoir aujourd'hui".to_string()
        };
        if query.fait > 0 {
            suite_fin = format!(
                "{} revue{}.",
                fiches(i64::try_from(query.fait).unwrap_or(i64::MAX)),
                if query.fait > 1 { "s" } else { "" }
            );
        }
        if let Some((j, n)) = prochaine_echeance(&state.db, ctx.user.id, scope, jour).await? {
            let quand = if (j - jour).num_days() == 1 {
                "demain".to_string()
            } else {
                format!("le {}", time::date_short(j))
            };
            suite_fin = format!("{suite_fin} Prochaine séance {quand} : {}.", fiches(n))
                .trim()
                .to_string();
        }
    }
    let reste = s.a_revoir();
    Ok(web::html(SeancePage {
        sous_titre: if reste > 0 {
            format!("{reste} à revoir")
        } else {
            String::new()
        },
        retour: format!("{}/revisions", base(&ctx)),
        carte,
        pause,
        fait: query.fait,
        titre_fin,
        suite_fin,
        aucun_paquet,
        shell: ctx.shell("revisions").await?,
    }))
}

#[derive(Deserialize)]
pub struct ReponseForm {
    /// `1` : « Je savais » ; `0` : « À revoir ».
    sait: String,
    /// `derniere_reponse_a` que l'écran affichait (0 : jamais répondue).
    #[serde(default)]
    vu: i64,
    #[serde(default)]
    fait: usize,
}

/// `POST /revisions/cartes/{id}/reponse` : enregistre et renvoie la fiche
/// suivante. Un double appui ne fait avancer la fiche qu'une fois.
pub async fn repondre_page(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<ReponseForm>,
) -> AppResult<Response> {
    let sait = match form.sait.as_str() {
        "1" => true,
        "0" => false,
        _ => return Err(AppError::BadRequest("Réponse inconnue.".into())),
    };
    let compte = repondre(
        &state.db,
        ctx.user.id,
        id,
        sait,
        form.vu,
        aujourdhui(),
        time::now(),
    )
    .await?;
    let fait = if compte {
        form.fait.saturating_add(1)
    } else {
        form.fait
    };
    Ok(see_other(&format!(
        "{}/revisions/seance?fait={fait}",
        base(&ctx)
    )))
}
