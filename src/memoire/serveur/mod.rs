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
//! * par adresse, `ECHECS_MAX` échecs d'authentification par minute : au-delà,
//!   429 pour tout (sauf `/health`) jusqu'à la fin de la minute, jetons
//!   valides compris. Derrière `tailscale serve`, tout arrive de 127.0.0.1 :
//!   l'adresse retenue est alors la dernière de `X-Forwarded-For` ;
//! * les journaux gardent le nom du jeton et la route ou l'outil, jamais le
//!   jeton ni le contenu.
//!
//! Le serveur MCP est dans `mcp`, les opérations sur les notes dans `notes`,
//! les routes REST dans `rest`, l'espace de chaque locataire dans `espace`.

pub mod espace;
pub mod limites;
pub mod mcp;
pub mod notes;
pub mod rest;

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, DefaultBodyLimit, Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use tokio::sync::Mutex;
use tower_governor::GovernorError;
use tower_governor::GovernorLayer;
use tower_governor::governor::GovernorConfigBuilder;
use tower_governor::key_extractor::KeyExtractor;

use self::espace::{Espace, Ouverts};
use super::index;
use super::locataire::Locataire;
use super::modele::{PORT_DEFAUT, RESCAN_SECONDES, RUNS_QUOTA_OCTETS, RUNS_RETENTION_JOURS, Scope};
use super::quota::{self, GardeComptes};
use super::runs;
use super::vault::Vault;
use super::vecteurs::fond::{self, EncodeurInjecte};
use crate::mcp::rpc::http_error;

/// 1 Mo par requête (sauf le dépôt d'un run).
pub const CORPS_MAX_REQUETE: usize = 1024 * 1024;
/// Appels d'un coup par jeton, avant la limite d'un par seconde.
pub const RAFALE: u32 = 60;
/// Échecs d'authentification tolérés par adresse et par minute.
pub const ECHECS_MAX: u32 = 20;

/// Réglage du service.
#[derive(Clone, Debug)]
pub struct ServiceConfig {
    /// L'index SQLite (créé s'il manque).
    pub database_url: String,
    /// Le vault : `<vault>/<type>/<slug>.md`.
    pub vault: PathBuf,
    /// Les runs : `<runs>/<AAAA-MM-JJ>/<HHMMSS>-<agent>/`.
    pub runs: PathBuf,
    /// Le dossier qui contient `comptes/<locataire>/` (`MEMOIRE_RACINE`) ;
    /// par défaut, le dossier du vault.
    pub racine: PathBuf,
    /// Intervalle du balayage du vault.
    pub rescan: Duration,
    /// Lancer le balayage périodique et la rétention quotidienne.
    pub taches_de_fond: bool,
    /// Appels d'un coup par jeton (limite de débit).
    pub rafale: u32,
    /// Les comptes permis (`MEMOIRE_COMPTES`) ; sans, quatre comptes
    /// distincts au plus (voir `quota::GardeComptes`).
    pub comptes: Option<Vec<String>>,
    /// Échecs d'authentification tolérés par adresse et par minute, avant
    /// de répondre 429 à tout (voir `Echecs`).
    pub echecs_max: u32,
    /// Dossier du modèle de vecteurs (`MEMOIRE_MODELE`) ; sans lui, ou sans
    /// l'option `vecteurs`, aucun vecteur ne se calcule.
    pub modele: Option<PathBuf>,
    /// Un encodeur déjà prêt, à la place du dossier (tests).
    pub encodeur: Option<EncodeurInjecte>,
    /// Attente de la tâche des vecteurs quand il n'y a rien à calculer.
    pub vecteurs_pause: Duration,
    /// Quotas des locataires autres que `principal` (défauts de la SPEC ; les tests les baissent).
    pub quotas: limites::Quotas,
}

impl ServiceConfig {
    /// Réglage de production, avec les chemins donnés.
    pub fn new(
        database_url: impl Into<String>,
        vault: impl Into<PathBuf>,
        runs: impl Into<PathBuf>,
    ) -> Self {
        let vault = vault.into();
        ServiceConfig {
            database_url: database_url.into(),
            racine: vault.parent().map_or_else(PathBuf::new, PathBuf::from),
            vault,
            runs: runs.into(),
            rescan: Duration::from_secs(RESCAN_SECONDES),
            taches_de_fond: true,
            rafale: RAFALE,
            comptes: None,
            echecs_max: ECHECS_MAX,
            modele: None,
            encodeur: None,
            vecteurs_pause: Duration::from_secs(10),
            quotas: limites::Quotas::default(),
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
        let mut config = ServiceConfig::new(
            var("DATABASE_URL", "sqlite:///var/lib/memoire/index.db"),
            var("MEMOIRE_VAULT", "/srv/memoire/vault"),
            var("MEMOIRE_RUNS", "/srv/memoire/runs"),
        );
        if let Ok(racine) = std::env::var("MEMOIRE_RACINE")
            && !racine.trim().is_empty()
        {
            config.racine = PathBuf::from(racine);
        }
        config.comptes =
            GardeComptes::depuis_texte(std::env::var("MEMOIRE_COMPTES").ok().as_deref());
        config.modele = Some(var("MEMOIRE_MODELE", ""))
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        config
    }
}

/// L'état partagé du service.
pub struct Service {
    /// L'espace de `principal`. Une route de notes passe par `espace(&jeton)`,
    /// une route réservée par `reserve(&jeton)` : jamais par ce champ (un test
    /// de ce module le vérifie).
    pub principal: Arc<Espace>,
    /// Les runs de `principal` (aucun run chez les autres locataires).
    pub runs: PathBuf,
    /// Les comptes qui peuvent déposer un relevé ou un run.
    pub comptes: GardeComptes,
    echecs: Echecs,
    limiteur: limites::Limiteur,
    config: ServiceConfig,
    /// Les espaces des autres locataires, ouverts à la demande (voir `espace`).
    ouverts: Ouverts,
    /// L'encodeur des vecteurs et la révision de son modèle, une fois chargé
    /// par la tâche de fond (`vecteurs::fond`) ; les requêtes encodent leur
    /// question avec lui (un seul exemplaire des poids en mémoire). Vide :
    /// recherche par mots seule.
    pub(crate) encodeur: espace::Encodeur,
}

impl Service {
    /// Ouvre l'index (migrations comprises), crée les dossiers, met l'index
    /// à jour d'après le vault et applique la rétention des runs.
    pub async fn ouvrir(config: ServiceConfig) -> anyhow::Result<Arc<Service>> {
        let pool = index::ouvrir(&config.database_url).await?;
        let vault = Vault::new(&config.vault);
        vault.preparer().await?;
        tokio::fs::create_dir_all(&config.runs).await?;
        let encodeur = espace::Encodeur::default();
        let service = Arc::new(Service {
            principal: Espace::principal(pool, vault, encodeur.clone()),
            runs: config.runs.clone(),
            comptes: GardeComptes::new(config.comptes.clone()),
            echecs: Echecs::new(config.echecs_max),
            limiteur: limites::Limiteur::default(),
            config,
            ouverts: Mutex::new(HashMap::new()),
            encodeur,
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
        runs::rattraper_recherche(&service.principal.pool, &service.runs).await?;
        let notes = super::vecteurs::stockage::rattraper_notes(&service.principal.pool).await?;
        if notes > 0 {
            tracing::info!(notes, "morceaux des notes d'avant la recherche vectorielle");
        }
        Ok(service)
    }

    pub fn config(&self) -> &ServiceConfig {
        &self.config
    }

    /// Lance le calcul des vecteurs en tâche de fond, si un encodeur est
    /// configuré (voir `vecteurs::fond`).
    pub fn lancer_vecteurs(self: &Arc<Self>) {
        fond::lancer(
            self,
            self.config.modele.clone(),
            self.config.encodeur.clone(),
        );
    }

    /// Réindexe ce qui a changé dans le vault hors du service.
    pub async fn balayer(&self) -> anyhow::Result<index::Bilan> {
        let e = &self.principal;
        let _garde = e.verrou.lock().await;
        index::synchroniser(&e.pool, &e.vault, false, crate::time::now()).await
    }

    /// Rétention des runs (voir `runs::retention`).
    pub async fn retention(&self, now: i64, jours: i64, plafond: u64) -> anyhow::Result<usize> {
        quota::purger_releves(&self.principal.pool, now, jours).await?;
        runs::retention(&self.principal.pool, &self.runs, now, jours, plafond).await
    }

    /// Calcule l'usage des runs reçus avant la migration 0002 (voir
    /// `runs::rattraper_usage`).
    pub async fn rattraper_usage(&self) -> anyhow::Result<usize> {
        runs::rattraper_usage(&self.principal.pool, &self.runs).await
    }

    /// Le calcul des vecteurs, le balayage toutes les `rescan`, la rétention toutes les 24 h, et une
    /// fois au démarrage le rattrapage de l'usage des runs.
    pub fn lancer_taches_de_fond(self: &Arc<Self>) {
        self.lancer_vecteurs();
        let service = Arc::downgrade(self);
        tokio::spawn(async move {
            if let Some(service) = service.upgrade()
                && let Err(error) = service.rattraper_usage().await
            {
                tracing::warn!("rattrapage de l'usage des runs : {error:#}");
            }
        });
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
    // L'adresse du pair sert à limiter les échecs d'authentification.
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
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
    /// Le locataire où ce jeton agit : celui de la colonne `tokens.locataire`,
    /// ou, pour la portée `service`, celui de l'en-tête `X-Memoire-Locataire`.
    pub locataire: Locataire,
}

/// L'en-tête que la portée `service` doit porter, et que les autres refusent.
const EN_TETE_LOCATAIRE: &str = "x-memoire-locataire";

impl Jeton {
    /// Comme `exiger`, pour une route de notes : la portée `service` y a
    /// droit (lire et, par MCP, écrire chez son locataire), jamais ailleurs.
    #[allow(clippy::result_large_err)]
    pub fn exiger_notes(&self, besoin: Scope) -> Result<(), Response> {
        if self.scope == Scope::Service {
            Ok(())
        } else {
            self.exiger(besoin)
        }
    }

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
    let adresse = adresse_client(&req);
    if service.echecs.bloque(&adresse) {
        return trop_d_echecs();
    }
    let Some(presente) = bearer(req.headers()) else {
        service.echecs.noter(&adresse);
        return non_autorise();
    };
    match index::authentifier(&service.principal.pool, presente, crate::time::now()).await {
        Ok(Some((nom, scope, colonne))) => {
            let locataire = match locataire_de_la_requete(req.headers(), scope, colonne) {
                Ok(l) => l,
                Err(refus) => return refus,
            };
            tracing::debug!(jeton = %nom, locataire = locataire.as_str(), "jeton accepté");
            let jeton = Jeton {
                nom,
                scope,
                locataire,
            };
            // Un locataire sans dossier : 403 partout, même pour `tools/list`,
            // sauf sa création par la portée `service`.
            // La suppression aussi (idempotente : un second appel n'a plus de dossier).
            let creation = scope == Scope::Service
                && matches!(*req.method(), Method::POST | Method::DELETE)
                && req.uri().path() == "/api/locataire";
            if !creation && let Err(refus) = service.espace(&jeton).await {
                return refus;
            }
            req.extensions_mut().insert(jeton);
            next.run(req).await
        }
        Ok(None) => {
            service.echecs.noter(&adresse);
            non_autorise()
        }
        Err(error) => {
            tracing::error!("authentification : {error}");
            http_error(StatusCode::INTERNAL_SERVER_ERROR, "erreur interne")
        }
    }
}

/// Le locataire d'un appel. Portée `service` : l'en-tête est obligatoire et
/// validé (400 sinon), `principal` est refusé (403), avec le même message
/// dans les deux cas pour ne rien révéler des locataires. Autre portée :
/// le locataire de la colonne, et l'en-tête est refusé (400).
#[allow(clippy::result_large_err)]
fn locataire_de_la_requete(
    headers: &axum::http::HeaderMap,
    scope: Scope,
    colonne: Locataire,
) -> Result<Locataire, Response> {
    const MESSAGE: &str = espace::REFUS_LOCATAIRE;
    let mut valeurs = headers.get_all(EN_TETE_LOCATAIRE).iter();
    let (premiere, autre) = (valeurs.next(), valeurs.next());
    if scope != Scope::Service {
        return match premiere {
            None => Ok(colonne),
            Some(_) => Err(http_error(StatusCode::BAD_REQUEST, MESSAGE)),
        };
    }
    let locataire = match (premiere, autre) {
        (Some(v), None) => v.to_str().ok().and_then(|v| Locataire::valider(v).ok()),
        _ => None,
    };
    match locataire {
        None => Err(http_error(StatusCode::BAD_REQUEST, MESSAGE)),
        Some(l) if l.as_str() == Locataire::PRINCIPAL => {
            Err(http_error(StatusCode::FORBIDDEN, MESSAGE))
        }
        Some(l) => Ok(l),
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

/// L'adresse du client : celle du pair ; si le pair est le serveur lui-même
/// (`tailscale serve` relaie depuis 127.0.0.1), la dernière adresse de
/// `X-Forwarded-For`, que le relais ajoute. Sans adresse de pair (tests
/// sans socket) : une clé unique.
fn adresse_client(req: &Request) -> String {
    let Some(pair) = req.extensions().get::<ConnectInfo<SocketAddr>>() else {
        return "inconnue".into();
    };
    let ip = pair.0.ip();
    if ip.is_loopback()
        && let Some(relayee) = req
            .headers()
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit(',').next())
            .and_then(|v| v.trim().parse::<IpAddr>().ok())
    {
        return relayee.to_string();
    }
    ip.to_string()
}

/// Les échecs d'authentification, par adresse, sur une fenêtre fixe d'une
/// minute. Une adresse qui atteint le maximum est bloquée jusqu'à la fin de
/// sa fenêtre : deviner un jeton est ainsi très lent, et une inondation de
/// jetons faux ne charge pas la base.
pub struct Echecs {
    max: u32,
    table: std::sync::Mutex<HashMap<String, (u32, Instant)>>,
}

const FENETRE_ECHECS: Duration = Duration::from_secs(60);

impl Echecs {
    fn new(max: u32) -> Self {
        Echecs {
            max: max.max(1),
            table: std::sync::Mutex::new(HashMap::new()),
        }
    }

    fn bloque(&self, adresse: &str) -> bool {
        let table = self.table.lock().unwrap_or_else(|e| e.into_inner());
        table
            .get(adresse)
            .is_some_and(|(n, debut)| *n >= self.max && debut.elapsed() < FENETRE_ECHECS)
    }

    fn noter(&self, adresse: &str) {
        let mut table = self.table.lock().unwrap_or_else(|e| e.into_inner());
        if table.len() > 10_000 {
            table.retain(|_, (_, debut)| debut.elapsed() < FENETRE_ECHECS);
        }
        let entree = table
            .entry(adresse.to_string())
            .or_insert((0, Instant::now()));
        if entree.1.elapsed() >= FENETRE_ECHECS {
            *entree = (0, Instant::now());
        }
        entree.0 += 1;
    }
}

fn trop_d_echecs() -> Response {
    let mut response = http_error(
        StatusCode::TOO_MANY_REQUESTS,
        "trop d'échecs d'authentification : réessaie dans une minute",
    );
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, header::HeaderValue::from_static("60"));
    response
}

/// Un compteur par jeton et par locataire (empreinte, jamais le jeton) : les
/// comptes de dashu partagent le jeton `service`, un locataire ne doit pas
/// vider le seau des autres. `garde`, placée avant le limiteur, a posé `Jeton`.
#[derive(Clone, Copy, Debug)]
struct CleJeton;

impl KeyExtractor for CleJeton {
    type Key = String;

    fn extract<T>(&self, request: &axum::http::Request<T>) -> Result<String, GovernorError> {
        let jeton =
            bearer(request.headers()).map_or_else(|| "anonyme".to_string(), index::hash_jeton);
        Ok(match request.extensions().get::<Jeton>() {
            Some(j) => format!("{jeton}/{}", j.locataire.as_str()),
            None => jeton,
        })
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
