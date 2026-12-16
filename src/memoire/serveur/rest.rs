//! L'API REST de la mémoire, pour les hooks de Claude Code et pour dashu.
//! Réponses en JSON (les DTO de `modele`), sauf `/api/contexte` (texte
//! brut) et les fichiers.
//!
//! | Route | Portée |
//! | --- | --- |
//! | `GET /api/notes`, `/api/notes/{slug}`, `/api/graphe`, `/api/vault.zip` | lecture, ou `service` (son locataire) |
//! | `GET /api/contexte` | lecture, `principal` seulement |
//! | `GET /api/runs`, `/api/runs/{id}`, `/api/runs/{id}/fichiers/{nom}` | lecture, `principal` seulement |
//! | `GET /api/quota`, `/api/quota/historique`, `/api/historique` | lecture, `principal` seulement |
//! | `POST /api/locataire` | `service` seulement : crée l'espace du locataire de l'en-tête, sans effet s'il existe |
//! | `DELETE /api/locataire` | `service` seulement : supprime l'espace entier du locataire de l'en-tête (dossier, index), sans effet s'il n'existe plus |
//! | `POST /api/runs`, `POST /api/quota`, `POST /api/usage` | journal, `principal` seulement |
//!
//! Un jeton d'un autre locataire reçoit 404 sur les routes « `principal` seulement ».
//!
//! L'identifiant d'un run (`AAAA-MM-JJ/HHMMSS-agent`) contient une barre :
//! il s'écrit tel quel dans l'adresse (`/api/runs/2026-12-08/101500-explore`)
//! ou encodé (`/api/runs/2026-12-08%2F101500-explore`).

// Les gestionnaires rendent une réponse HTTP dans les deux cas (succès ou
// refus) : l'erreur est une `Response`, grosse par nature, rendue aussitôt.
#![allow(clippy::result_large_err)]

use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{Extension, Path, Query, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;

use super::espace::Espace;
use super::{Jeton, Service};
use crate::export::zip::{ZipWriter, dos_time};
use crate::mcp::rpc::http_error;
use crate::memoire::index::{self, Recherche};
use crate::memoire::modele::{HISTORIQUE_JOURS_MAX, QuotaReleve, RUN_TAILLE_MAX, Scope};
use crate::memoire::usage::DepotUsage;
use crate::memoire::{quota, runs};

type Etat = State<Arc<Service>>;
type Reponse = Result<Response, Response>;

pub fn routes() -> Router<Arc<Service>> {
    Router::new()
        .route("/api/notes", get(notes))
        .route("/api/notes/{slug}", get(note))
        .route("/api/graphe", get(graphe))
        .route("/api/contexte", get(contexte))
        .route("/api/runs", get(liste_runs).post(depot_run))
        .route("/api/runs/{id}", get(run))
        .route("/api/runs/{id}/{nom}", get(run_en_deux))
        .route("/api/runs/{id}/fichiers/{fichier}", get(fichier))
        .route(
            "/api/runs/{id}/{nom}/fichiers/{fichier}",
            get(fichier_en_deux),
        )
        .route("/api/quota", get(etat_quota).post(releve_quota))
        .route("/api/quota/historique", get(historique_quota))
        .route("/api/usage", post(depot_usage))
        .route("/api/vault.zip", get(vault_zip))
        .route("/api/historique", get(historique))
        .route(
            "/api/locataire",
            post(creer_locataire).delete(supprimer_locataire),
        )
}

fn interne(error: impl std::fmt::Display) -> Response {
    tracing::error!("erreur interne : {error}");
    http_error(StatusCode::INTERNAL_SERVER_ERROR, "erreur interne")
}

fn introuvable(quoi: &str) -> Response {
    http_error(StatusCode::NOT_FOUND, quoi)
}

fn vrai(v: &Option<String>) -> bool {
    matches!(v.as_deref(), Some("1" | "true" | "oui" | "yes"))
}

#[derive(Deserialize)]
struct FiltreNotes {
    q: Option<String>,
    #[serde(rename = "type")]
    note_type: Option<String>,
    tag: Option<String>,
    archived: Option<String>,
}

async fn notes(
    State(s): Etat,
    Extension(j): Extension<Jeton>,
    Query(f): Query<FiltreNotes>,
) -> Reponse {
    j.exiger_notes(Scope::Lecture)?;
    let e = s.espace_lecture(&j).await?;
    let note_type = match f.note_type.as_deref().filter(|t| !t.is_empty()) {
        Some(t) => Some(
            t.parse()
                .map_err(|m: String| http_error(StatusCode::BAD_REQUEST, &m))?,
        ),
        None => None,
    };
    let r = Recherche {
        query: f.q,
        note_type,
        tags: f.tag.into_iter().filter(|t| !t.is_empty()).collect(),
        archived: vrai(&f.archived),
        limit: 10_000,
        snippet: true,
        ..Default::default()
    };
    let found = index::chercher(&e.pool, &r).await.map_err(interne)?;
    let list: Vec<_> = found.iter().map(|n| n.resume()).collect();
    Ok(Json(list).into_response())
}

async fn note(State(s): Etat, Extension(j): Extension<Jeton>, Path(slug): Path<String>) -> Reponse {
    j.exiger_notes(Scope::Lecture)?;
    match s
        .espace_lecture(&j)
        .await?
        .note_complete(&slug)
        .await
        .map_err(interne)?
    {
        Some(note) => Ok(Json(note).into_response()),
        None => Err(introuvable("note inconnue")),
    }
}

async fn graphe(State(s): Etat, Extension(j): Extension<Jeton>) -> Reponse {
    j.exiger_notes(Scope::Lecture)?;
    let e = s.espace_lecture(&j).await?;
    Ok(Json(index::graphe(&e.pool).await.map_err(interne)?).into_response())
}

#[derive(Deserialize)]
struct ParamsContexte {
    budget: Option<usize>,
    query: Option<String>,
}

async fn contexte(
    State(s): Etat,
    Extension(j): Extension<Jeton>,
    Query(p): Query<ParamsContexte>,
) -> Reponse {
    let e = s.reserve(&j)?;
    j.exiger(Scope::Lecture)?;
    let texte = e
        .contexte(p.query.as_deref(), p.budget)
        .await
        .map_err(interne)?;
    Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], texte).into_response())
}

#[derive(Deserialize)]
struct FiltreRuns {
    compte: Option<String>,
    statut: Option<String>,
    avant: Option<i64>,
    q: Option<String>,
}

async fn liste_runs(
    State(s): Etat,
    Extension(j): Extension<Jeton>,
    Query(f): Query<FiltreRuns>,
) -> Reponse {
    let e = s.reserve(&j)?;
    j.exiger(Scope::Lecture)?;
    let list = runs::lister(
        &e.pool,
        f.compte.as_deref().filter(|c| !c.is_empty()),
        f.statut.as_deref().filter(|c| !c.is_empty()),
        f.avant,
        f.q.as_deref(),
    )
    .await
    .map_err(interne)?;
    Ok(Json(list).into_response())
}

async fn detail_run(s: &Service, e: &Espace, id: &str) -> Reponse {
    match runs::detail(&e.pool, &s.runs, id).await.map_err(interne)? {
        Some(run) => Ok(Json(run).into_response()),
        None => Err(introuvable("run inconnu")),
    }
}

async fn run(State(s): Etat, Extension(j): Extension<Jeton>, Path(id): Path<String>) -> Reponse {
    let e = s.reserve(&j)?;
    j.exiger(Scope::Lecture)?;
    detail_run(&s, e, &id).await
}

async fn run_en_deux(
    State(s): Etat,
    Extension(j): Extension<Jeton>,
    Path((jour, nom)): Path<(String, String)>,
) -> Reponse {
    let e = s.reserve(&j)?;
    j.exiger(Scope::Lecture)?;
    detail_run(&s, e, &format!("{jour}/{nom}")).await
}

fn type_mime(nom: &str) -> &'static str {
    match nom.rsplit('.').next() {
        Some("png") => "image/png",
        Some("jpg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("md") => "text/markdown; charset=utf-8",
        Some("jsonl") => "application/x-ndjson",
        _ => "application/octet-stream",
    }
}

async fn servir_fichier(s: &Service, e: &Espace, id: &str, nom: &str) -> Reponse {
    let Some(path) = runs::fichier(&e.pool, &s.runs, id, nom)
        .await
        .map_err(interne)?
    else {
        return Err(introuvable("fichier inconnu"));
    };
    let file = match tokio::fs::File::open(&path).await {
        Ok(file) => file,
        Err(_) => return Err(introuvable("fichier inconnu")),
    };
    let mut response = Body::from_stream(tokio_util::io::ReaderStream::new(file)).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(type_mime(nom)),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox"),
    );
    // `nom` est validé (minuscules, chiffres, `.`, `-`, `_`).
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{nom}\"")) {
        headers.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(response)
}

async fn fichier(
    State(s): Etat,
    Extension(j): Extension<Jeton>,
    Path((id, nom)): Path<(String, String)>,
) -> Reponse {
    let e = s.reserve(&j)?;
    j.exiger(Scope::Lecture)?;
    servir_fichier(&s, e, &id, &nom).await
}

async fn fichier_en_deux(
    State(s): Etat,
    Extension(j): Extension<Jeton>,
    Path((jour, run, nom)): Path<(String, String, String)>,
) -> Reponse {
    let e = s.reserve(&j)?;
    j.exiger(Scope::Lecture)?;
    servir_fichier(&s, e, &format!("{jour}/{run}"), &nom).await
}

/// `POST /api/runs` : le corps est lu au fil de l'eau (voir `runs`).
async fn depot_run(State(s): Etat, Extension(j): Extension<Jeton>, req: Request) -> Reponse {
    let e = s.reserve(&j)?;
    j.exiger(Scope::Journal)?;
    let annonce = req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    if annonce.is_some_and(|n| n > RUN_TAILLE_MAX) {
        return Err(trop_gros());
    }
    match runs::recevoir(
        &e.pool,
        &s.runs,
        req.into_body(),
        crate::time::now(),
        &s.comptes,
    )
    .await
    {
        Ok(run) => {
            tracing::info!(jeton = j.nom, run = run.id, "run déposé");
            Ok((StatusCode::CREATED, Json(run)).into_response())
        }
        Err(runs::ErreurRun::TropGros) => Err(trop_gros()),
        Err(runs::ErreurRun::Invalide(m)) => Err(http_error(StatusCode::BAD_REQUEST, &m)),
        Err(runs::ErreurRun::Interne(e)) => Err(interne(format!("{e:#}"))),
    }
}

/// `POST /api/usage` : l'usage déjà compté d'une conversation principale
/// (voir `usage::DepotUsage`). Valide tout, additionne, répond 204.
async fn depot_usage(State(s): Etat, Extension(j): Extension<Jeton>, body: Bytes) -> Reponse {
    let e = s.reserve(&j)?;
    j.exiger(Scope::Journal)?;
    let depot: DepotUsage = serde_json::from_slice(&body).map_err(|e| {
        http_error(
            StatusCode::BAD_REQUEST,
            &format!("dépôt d'usage illisible : {e}"),
        )
    })?;
    match runs::deposer_usage(&e.pool, &s.comptes, &depot, crate::time::now()).await {
        Ok(()) => {
            tracing::info!(jeton = j.nom, "usage de la conversation principale déposé");
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        Err(runs::ErreurRun::Invalide(m)) => Err(http_error(StatusCode::BAD_REQUEST, &m)),
        Err(runs::ErreurRun::TropGros) => Err(trop_gros()),
        Err(runs::ErreurRun::Interne(e)) => Err(interne(format!("{e:#}"))),
    }
}

/// 1er janvier 2100 : au-delà, une date est une erreur.
const DATE_MAX: i64 = 4_102_444_800;

#[derive(Deserialize)]
struct ParamsPeriode {
    depuis: Option<String>,
    jusqua: Option<String>,
}

#[derive(Deserialize)]
struct ParamsHistorique {
    depuis: Option<String>,
    jusqua: Option<String>,
    compte: Option<String>,
}

/// Valide `depuis` et `jusqua` (secondes Unix, `jusqua` exclu) : par défaut,
/// les `HISTORIQUE_JOURS_MAX` derniers jours ; 400 sinon.
fn periode_demandee(
    depuis: &Option<String>,
    jusqua: &Option<String>,
) -> Result<(i64, i64), Response> {
    let refus = |m: &str| http_error(StatusCode::BAD_REQUEST, m);
    let entier = |v: &Option<String>, nom: &str| -> Result<Option<i64>, Response> {
        match v.as_deref().filter(|v| !v.is_empty()) {
            None => Ok(None),
            Some(v) => v
                .parse::<i64>()
                .ok()
                .filter(|n| (0..=DATE_MAX).contains(n))
                .map(Some)
                .ok_or_else(|| refus(&format!("{nom} : secondes Unix attendues"))),
        }
    };
    let periode = HISTORIQUE_JOURS_MAX * 86_400;
    let jusqua = entier(jusqua, "jusqua")?.unwrap_or_else(|| crate::time::now() + 1);
    let depuis = entier(depuis, "depuis")?.unwrap_or((jusqua - periode).max(0));
    if depuis >= jusqua || jusqua - depuis > periode {
        return Err(refus(&format!(
            "période invalide : depuis < jusqua, {HISTORIQUE_JOURS_MAX} jours au plus"
        )));
    }
    Ok((depuis, jusqua))
}

/// `GET /api/quota/historique?depuis=&jusqua=` : les points de quota par
/// compte et par fenêtre (un par tranche de 5 minutes, 90 jours gardés).
async fn historique_quota(
    State(s): Etat,
    Extension(j): Extension<Jeton>,
    Query(p): Query<ParamsPeriode>,
) -> Reponse {
    let e = s.reserve(&j)?;
    j.exiger(Scope::Lecture)?;
    let (depuis, jusqua) = periode_demandee(&p.depuis, &p.jusqua)?;
    let (points, tronque) = quota::historique(&e.pool, depuis, jusqua)
        .await
        .map_err(interne)?;
    Ok(Json(quota::HistoriqueQuota {
        depuis,
        jusqua,
        points,
        tronque,
    })
    .into_response())
}

/// `GET /api/historique?depuis=&jusqua=&compte=` : l'usage par jour et par
/// étiquettes (voir `runs::historique`). Dates en secondes Unix, `jusqua`
/// exclu ; par défaut, les `HISTORIQUE_JOURS_MAX` derniers jours. Ni tâche,
/// ni rapport, ni transcription.
async fn historique(
    State(s): Etat,
    Extension(j): Extension<Jeton>,
    Query(p): Query<ParamsHistorique>,
) -> Reponse {
    let e = s.reserve(&j)?;
    j.exiger(Scope::Lecture)?;
    let (depuis, jusqua) = periode_demandee(&p.depuis, &p.jusqua)?;
    let refus = |m: &str| http_error(StatusCode::BAD_REQUEST, m);
    let compte = p.compte.as_deref().filter(|c| !c.is_empty());
    if let Some(c) = compte {
        let connu = quota::compte_valide(c)
            && s.comptes
                .autorises
                .as_ref()
                .is_none_or(|liste| liste.iter().any(|a| a == c));
        if !connu {
            return Err(refus("compte inconnu"));
        }
    }
    let h = runs::historique(&e.pool, depuis, jusqua, compte)
        .await
        .map_err(interne)?;
    Ok(Json(h).into_response())
}

fn trop_gros() -> Response {
    http_error(
        StatusCode::PAYLOAD_TOO_LARGE,
        "run trop gros : 50 Mo au plus",
    )
}

async fn etat_quota(State(s): Etat, Extension(j): Extension<Jeton>) -> Reponse {
    let e = s.reserve(&j)?;
    j.exiger(Scope::Lecture)?;
    let v = quota::etat(&e.pool, crate::time::now())
        .await
        .map_err(interne)?;
    Ok(Json(v).into_response())
}

/// `POST /api/quota` : un relevé, ou un tableau de relevés (les deux
/// fenêtres d'un coup). Rend le verdict du gardien.
async fn releve_quota(State(s): Etat, Extension(j): Extension<Jeton>, body: Bytes) -> Reponse {
    let e = s.reserve(&j)?;
    j.exiger(Scope::Journal)?;
    let value: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|_| http_error(StatusCode::BAD_REQUEST, "JSON illisible"))?;
    let releves: Vec<QuotaReleve> = if value.is_array() {
        serde_json::from_value(value)
    } else {
        serde_json::from_value(value).map(|r| vec![r])
    }
    .map_err(|e| http_error(StatusCode::BAD_REQUEST, &format!("relevé illisible : {e}")))?;
    if releves.is_empty() {
        return Err(http_error(StatusCode::BAD_REQUEST, "aucun relevé"));
    }
    for r in &releves {
        quota::valider(r).map_err(|m| http_error(StatusCode::BAD_REQUEST, &m))?;
    }
    // Les comptes permis, puis l'enregistrement, sous le même verrou.
    let comptes: Vec<&str> = releves.iter().map(|r| r.compte.as_str()).collect();
    let _garde = s
        .comptes
        .verifier_tous(&e.pool, &comptes)
        .await
        .map_err(|m| http_error(StatusCode::BAD_REQUEST, &m))?;
    let now = crate::time::now();
    for r in &releves {
        quota::enregistrer(&e.pool, r, now).await.map_err(interne)?;
    }
    let v = quota::etat(&e.pool, now).await.map_err(interne)?;
    Ok(Json(v).into_response())
}

fn exiger_service(j: &Jeton) -> Result<(), Response> {
    if j.scope == Scope::Service {
        return Ok(());
    }
    Err(http_error(
        StatusCode::FORBIDDEN,
        "portée insuffisante : service demandée",
    ))
}

/// `POST /api/locataire` : dashu crée l'espace d'un compte à sa première
/// ouverture. Le locataire est celui de l'en-tête, déjà validé par la garde
/// (`principal` refusé) ; idempotent.
async fn creer_locataire(State(s): Etat, Extension(j): Extension<Jeton>) -> Reponse {
    exiger_service(&j)?;
    let cree = super::espace::preparer_locataire(&s.config.racine, &j.locataire)
        .await
        .map_err(interne)?;
    Ok(Json(serde_json::json!({ "cree": cree })).into_response())
}

/// `DELETE /api/locataire` : dashu supprime l'espace d'un compte (compte
/// supprimé, ou « Supprimer ma mémoire »). Irréversible, idempotent.
async fn supprimer_locataire(State(s): Etat, Extension(j): Extension<Jeton>) -> Reponse {
    exiger_service(&j)?;
    let existait = s.supprimer_locataire(&j.locataire).await.map_err(interne)?;
    tracing::info!(
        locataire = j.locataire.as_str(),
        existait,
        "locataire supprimé"
    );
    Ok(Json(serde_json::json!({ "supprime": existait })).into_response())
}

/// `GET /api/vault.zip` : le vault entier, archives comprises, écrit au fil
/// de l'eau.
async fn vault_zip(State(s): Etat, Extension(j): Extension<Jeton>) -> Reponse {
    j.exiger_notes(Scope::Lecture)?;
    let vault = s.espace_lecture(&j).await?.vault.clone();
    let fichiers = vault.tous_les_fichiers().await.map_err(interne)?;
    let (writer, reader) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        let mut zip = ZipWriter::new(writer);
        for (nom, path) in fichiers {
            // Revérifié à l'ouverture : ni lien symbolique, ni sortie du vault.
            if vault.verifier_fichier(&path).await.is_err() {
                continue;
            }
            let Ok(file) = tokio::fs::File::open(&path).await else {
                continue;
            };
            let modifie = file
                .metadata()
                .await
                .ok()
                .and_then(|m| m.modified().ok())
                .map(|t| chrono::DateTime::<chrono::Utc>::from(t).naive_utc())
                .unwrap_or_default();
            if let Err(error) = zip
                .add_reader(&format!("vault/{nom}"), dos_time(modifie), file)
                .await
            {
                tracing::warn!("zip du vault interrompu : {error}");
                return;
            }
        }
        if let Err(error) = zip.finish().await {
            tracing::warn!("zip du vault interrompu : {error}");
        }
    });
    let mut response = Body::from_stream(tokio_util::io::ReaderStream::new(reader)).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"vault.zip\""),
    );
    Ok(response)
}
