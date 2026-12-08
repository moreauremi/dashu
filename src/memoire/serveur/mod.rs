//! Le serveur HTTP de la mémoire (`dashu memoire`).
//!
//! Il démarre sans aucune variable de dashu : `DATABASE_URL` (l'index),
//! `MEMOIRE_VAULT` et `MEMOIRE_RUNS`, avec leurs valeurs par défaut. Il
//! écoute sur `127.0.0.1:3100`, adresse fixe : `tailscale serve` le publie en
//! HTTPS sur le tailnet.
//!
//! Sécurité, pour toutes les routes :
//! * un en-tête `Origin` : 403 (une page web ne peut pas appeler la
//!   mémoire ; ni les hooks, ni Claude Code, ni dashu n'en envoient) ;
//! * sauf `/health`, un jeton `Bearer mem_…` (empreinte SHA-256 en base) :
//!   sans jeton, inconnu ou révoqué, 401 ; portée insuffisante, 403 ;
//! * 1 Mo par requête, sauf `POST /api/runs` (`RUN_TAILLE_MAX`, puis 413) ;
//! * par jeton, 60 appels d'un coup puis un par seconde (tower_governor) ;
//! * les journaux gardent le nom du jeton et la route ou l'outil, jamais le
//!   jeton ni le contenu.
//!
//! Le serveur MCP est dans `mcp`, les opérations sur les notes dans `notes`,
//! les routes REST dans `rest`.

pub mod mcp;
pub mod notes;
pub mod rest;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use sqlx::SqlitePool;
use tokio::sync::Mutex;
use tower_governor::GovernorError;
use tower_governor::GovernorLayer;
use tower_governor::governor::GovernorConfigBuilder;
use tower_governor::key_extractor::KeyExtractor;

use super::index;
use super::modele::{PORT_DEFAUT, RESCAN_SECONDES, RUNS_QUOTA_OCTETS, RUNS_RETENTION_JOURS, Scope};
use super::runs;
use super::vault::Vault;
use crate::mcp::rpc::http_error;

/// 1 Mo par requête (sauf le dépôt d'un run).
pub const CORPS_MAX_REQUETE: usize = 1024 * 1024;
/// Appels d'un coup par jeton, avant la limite d'un par seconde.
pub const RAFALE: u32 = 60;

/// Réglage du service.
#[derive(Clone, Debug)]
pub struct ServiceConfig {
    /// L'index SQLite (créé s'il manque).
    pub database_url: String,
    /// Le vault : `<vault>/<type>/<slug>.md`.
    pub vault: PathBuf,
    /// Les runs : `<runs>/<AAAA-MM-JJ>/<HHMMSS>-<agent>/`.
    pub runs: PathBuf,
    /// Intervalle du balayage du vault.
    pub rescan: Duration,
    /// Lancer le balayage périodique et la rétention quotidienne.
    pub taches_de_fond: bool,
    /// Appels d'un coup par jeton (limite de débit).
    pub rafale: u32,
}

impl ServiceConfig {
    /// Réglage de production, avec les chemins donnés.
    pub fn new(
        database_url: impl Into<String>,
        vault: impl Into<PathBuf>,
        runs: impl Into<PathBuf>,
    ) -> Self {
        ServiceConfig {
            database_url: database_url.into(),
            vault: vault.into(),
            runs: runs.into(),
            rescan: Duration::from_secs(RESCAN_SECONDES),
            taches_de_fond: true,
            rafale: RAFALE,
        }
    }

    /// Depuis l'environnement (`/etc/memoire/memoire.env`), avec les valeurs
    /// par défaut de la SPEC.
    pub fn from_env() -> Self {
        let var = |name: &str, default: &str| {
            std::env::var(name)
                .ok()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| default.to_string())
        };
        ServiceConfig::new(
            var("DATABASE_URL", "sqlite:///var/lib/memoire/index.db"),
            var("MEMOIRE_VAULT", "/srv/memoire/vault"),
            var("MEMOIRE_RUNS", "/srv/memoire/runs"),
        )
    }
}

/// L'état partagé du service.
pub struct Service {
    pub pool: SqlitePool,
    pub vault: Vault,
    pub runs: PathBuf,
    config: ServiceConfig,
    /// Une écriture (ou un balayage) à la fois : le vault et l'index restent
    /// d'accord.
    verrou: Mutex<()>,
}

impl Service {
    /// Ouvre l'index (migrations comprises), crée les dossiers, met l'index
    /// à jour d'après le vault et applique la rétention des runs.
    pub async fn ouvrir(config: ServiceConfig) -> anyhow::Result<Arc<Service>> {
        let pool = index::ouvrir(&config.database_url).await?;
        let vault = Vault::new(&config.vault);
        vault.preparer().await?;
        tokio::fs::create_dir_all(&config.runs).await?;
        let service = Arc::new(Service {
            pool,
            vault,
            runs: config.runs.clone(),
            config,
            verrou: Mutex::new(()),
        });
        let bilan = service.balayer().await?;
        tracing::info!(
            indexees = bilan.indexees,
            retirees = bilan.retirees,
            "vault balayé"
        );
        service
            .retention(crate::time::now(), RUNS_RETENTION_JOURS, RUNS_QUOTA_OCTETS)
            .await?;
        Ok(service)
    }

    /// Réindexe ce qui a changé dans le vault hors du service.
    pub async fn balayer(&self) -> anyhow::Result<index::Bilan> {
        let _garde = self.verrou.lock().await;
        index::synchroniser(&self.pool, &self.vault, false, crate::time::now()).await
    }

    /// Rétention des runs (voir `runs::retention`).
    pub async fn retention(&self, now: i64, jours: i64, plafond: u64) -> anyhow::Result<usize> {
        runs::retention(&self.pool, &self.runs, now, jours, plafond).await
    }

    /// Le balayage toutes les `rescan`, la rétention toutes les 24 h.
    pub fn lancer_taches_de_fond(self: &Arc<Self>) {
        let service = Arc::downgrade(self);
        let periode = self.config.rescan;
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(periode);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            tick.tick().await;
            loop {
                tick.tick().await;
                let Some(service) = service.upgrade() else {
                    break;
                };
                match service.balayer().await {
                    Ok(b) if b.indexees + b.retirees > 0 => {
                        tracing::info!(
                            indexees = b.indexees,
                            retirees = b.retirees,
                            "vault balayé"
                        );
                    }
                    Ok(_) => {}
                    Err(error) => tracing::warn!("balayage du vault : {error:#}"),
                }
            }
        });
        let service = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(24 * 3600));
            tick.tick().await;
            loop {
                tick.tick().await;
                let Some(service) = service.upgrade() else {
                    break;
                };
                if let Err(error) = service
                    .retention(crate::time::now(), RUNS_RETENTION_JOURS, RUNS_QUOTA_OCTETS)
                    .await
                {
                    tracing::warn!("rétention des runs : {error:#}");
                }
            }
        });
    }

    /// Le routeur complet du service.
    pub fn router(self: &Arc<Self>) -> Router {
        let limite = Arc::new(
            GovernorConfigBuilder::default()
                .period(Duration::from_secs(1))
                .burst_size(self.config.rafale.max(1))
                .key_extractor(CleJeton)
                .finish()
                .expect("configuration du limiteur valide"),
        );
        let limiter = limite.limiter().clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(300));
            loop {
                tick.tick().await;
                limiter.retain_recent();
            }
        });
        let api = rest::routes()
            .merge(mcp::routes())
            .layer(GovernorLayer::new(limite).error_handler(trop_d_appels));
        Router::new()
            .route("/health", get(|| async { "ok" }))
            .merge(api)
            .layer(middleware::from_fn_with_state(self.clone(), garde))
            .layer(DefaultBodyLimit::max(CORPS_MAX_REQUETE))
            .with_state(self.clone())
    }
}

/// Le service prêt à servir : index ouvert, vault balayé, tâches de fond
/// lancées (si demandé). Pour les tests et pour `serve`.
pub async fn app(config: ServiceConfig) -> anyhow::Result<Router> {
    let taches = config.taches_de_fond;
    let service = Service::ouvrir(config).await?;
    if taches {
        service.lancer_taches_de_fond();
    }
    Ok(service.router())
}

/// Sert sur une adresse déjà ouverte (les tests ouvrent `127.0.0.1:0`).
pub async fn serve_on(
    config: ServiceConfig,
    listener: tokio::net::TcpListener,
) -> anyhow::Result<()> {
    let router = app(config).await?;
    tracing::info!("mémoire en service sur {}", listener.local_addr()?);
    axum::serve(listener, router)
        .with_graceful_shutdown(arret())
        .await?;
    Ok(())
}

/// `dashu memoire` : sur `127.0.0.1:3100`, adresse fixe.
pub async fn serve(config: ServiceConfig) -> anyhow::Result<()> {
    let addr = SocketAddr::from(([127, 0, 0, 1], PORT_DEFAUT));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    serve_on(config, listener).await
}

async fn arret() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = term => {},
    }
}

// ---------------------------------------------------------------------
// Jetons et portées
// ---------------------------------------------------------------------

/// Le jeton de la requête, posé par `garde` dans les extensions.
#[derive(Clone, Debug)]
pub struct Jeton {
    pub nom: String,
    pub scope: Scope,
}

impl Jeton {
    /// 403 si la portée ne suffit pas.
    #[allow(clippy::result_large_err)]
    pub fn exiger(&self, besoin: Scope) -> Result<(), Response> {
        if self.scope.allows(besoin) {
            Ok(())
        } else {
            Err(http_error(
                StatusCode::FORBIDDEN,
                &format!("portée insuffisante : {besoin} demandée"),
            ))
        }
    }
}

fn bearer(headers: &axum::http::HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

/// Origine refusée, puis jeton exigé (sauf `/health`).
async fn garde(State(service): State<Arc<Service>>, mut req: Request, next: Next) -> Response {
    if req.headers().contains_key(header::ORIGIN) {
        return http_error(StatusCode::FORBIDDEN, "origine refusée");
    }
    if req.uri().path() == "/health" {
        return next.run(req).await;
    }
    let Some(presente) = bearer(req.headers()) else {
        return non_autorise();
    };
    match index::authentifier(&service.pool, presente, crate::time::now()).await {
        Ok(Some((nom, scope))) => {
            req.extensions_mut().insert(Jeton { nom, scope });
            next.run(req).await
        }
        Ok(None) => non_autorise(),
        Err(error) => {
            tracing::error!("authentification : {error}");
            http_error(StatusCode::INTERNAL_SERVER_ERROR, "erreur interne")
        }
    }
}

fn non_autorise() -> Response {
    let mut response = http_error(
        StatusCode::UNAUTHORIZED,
        "jeton absent ou invalide (en-tête Authorization: Bearer mem_…)",
    );
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        header::HeaderValue::from_static("Bearer"),
    );
    response
}

/// Un compteur par jeton (son empreinte, jamais le jeton).
#[derive(Clone, Copy, Debug)]
struct CleJeton;

impl KeyExtractor for CleJeton {
    type Key = String;

    fn extract<T>(&self, request: &axum::http::Request<T>) -> Result<String, GovernorError> {
        Ok(bearer(request.headers()).map_or_else(|| "anonyme".to_string(), index::hash_jeton))
    }
}

fn trop_d_appels(error: GovernorError) -> Response {
    let wait = match error {
        GovernorError::TooManyRequests { wait_time, .. } => wait_time,
        _ => 1,
    };
    (
        StatusCode::TOO_MANY_REQUESTS,
        Json(json!({ "error": format!("trop d'appels : réessaie dans {wait} s") })),
    )
        .into_response()
}
