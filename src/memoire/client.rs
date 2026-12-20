//! Client du service de la mémoire de Claude (SPEC, « Mémoire de Claude »,
//! étape 5), côté dashu. Sur le modèle de `portfolio::pilot`.
//!
//! Toujours appelé par le serveur de dashu, jamais par le navigateur. En
//! lecture seule : il ne sait faire que des `GET`. Le jeton ne sort d'ici que
//! dans l'en-tête `Authorization` ; il n'est ni journalisé, ni recopié dans
//! une erreur ni dans un `{:?}`. Aucune redirection n'est suivie : le jeton ne
//! part jamais vers une autre adresse que celle réglée.
//!
//! Les réponses sont les DTO de [`super::modele`].

use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use reqwest::StatusCode;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncRead, AsyncWriteExt, ReadBuf};

use super::historique::{RunLeger, Statistiques};
use super::modele::{Graphe, Historique, Note, NoteResume, Run, RunResume};
use super::quota::{HistoriqueQuota, Verdict};
use crate::config::MemoireConfig;

/// Message montré quand le service ne répond pas.
pub const UNREACHABLE: &str = "Mémoire injoignable";

/// Durée de vie du quota en cache (SPEC : 60 secondes), puis d'un échec.
const CACHE_OK: Duration = Duration::from_secs(60);
const CACHE_FAILED: Duration = Duration::from_secs(15);
/// Pages de runs lues au plus pour les statistiques (50 runs par page).
const RUNS_PAGES_MAX: usize = 40;
/// Le vault entier peut peser : un délai plus large que pour une page.
const ZIP_TIMEOUT: Duration = Duration::from_secs(60);
/// Taille maximale d'un fichier qu'on veut bien relayer (zip compris).
const FILE_MAX: usize = 100 * 1024 * 1024;
/// Taille maximale d'une capture d'écran relayée.
const IMAGE_MAX: usize = 20 * 1024 * 1024;

/// Un appel qui n'a pas abouti.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemoireError {
    /// Pas de réponse (service arrêté, réseau, délai dépassé), réponse
    /// illisible ou redirection.
    Unreachable,
    /// Le service ne connaît pas cette note, ce run ou ce fichier (404).
    NotFound,
    /// Le service a répondu une autre erreur : son statut et un message
    /// français, sans secret.
    Refused { status: u16, message: String },
}

impl MemoireError {
    /// Le message à montrer.
    pub fn message(&self) -> String {
        match self {
            Self::Unreachable => format!("{UNREACHABLE} : réessaie dans un instant."),
            Self::NotFound => "Introuvable dans la mémoire.".into(),
            Self::Refused { message, .. } => format!("{UNREACHABLE} : {message}"),
        }
    }
}

/// Filtres de la liste des runs.
#[derive(Debug, Default, Clone)]
pub struct RunFilters<'a> {
    pub compte: Option<&'a str>,
    pub statut: Option<&'a str>,
    /// Secondes Unix : les runs commencés avant cet instant (page suivante).
    pub avant: Option<i64>,
}

/// Un fichier relayé : son type (déjà vérifié par l'appelant) et son contenu.
pub struct Fichier {
    pub content_type: String,
    pub bytes: Vec<u8>,
}

/// Le zip du vault en cours de lecture. Il se lit comme un fichier ; s'il a
/// été arrêté (trop gros, coupé par le service), la fin du flux est une
/// erreur, pas un EOF.
pub struct FluxZip {
    lecteur: tokio::io::DuplexStream,
    echec: Arc<AtomicBool>,
}

impl AsyncRead for FluxZip {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let avant = buf.filled().len();
        let result = Pin::new(&mut self.lecteur).poll_read(cx, buf);
        if matches!(result, Poll::Ready(Ok(()))
            if buf.filled().len() == avant && self.echec.load(Ordering::SeqCst))
        {
            return Poll::Ready(Err(std::io::Error::other("zip du vault interrompu")));
        }
        result
    }
}

/// Le quota en cache : l'heure de lecture, et ce qu'elle a donné.
type Cached = Option<(Instant, Result<Arc<Verdict>, MemoireError>)>;

/// Les statistiques en cache : l'heure de lecture, la période lue
/// (`depuis`, `jusqua`) et ce qu'elle a donné.
type CachedStats = Option<(Instant, i64, i64, Result<Arc<Statistiques>, MemoireError>)>;

/// Le service de la mémoire, tel que dashu le voit.
pub struct Memoire {
    url: String,
    /// Le jeton de cette vue : `MEMOIRE_TOKEN` (lit `principal`) ou, pour la
    /// vue d'un locataire, le jeton `service`.
    token: String,
    /// `MEMOIRE_TOKEN_SERVICE` : seulement sur le client de base.
    service: Option<String>,
    /// Le locataire de cette vue (voir [`Memoire::chez`]) : `None` pour la
    /// mémoire de l'administrateur (`principal`).
    locataire: Option<String>,
    timeout: Duration,
    http: reqwest::Client,
    /// Dernier quota lu. Le verrou est gardé pendant la lecture : deux pages
    /// ouvertes ensemble ne font qu'un appel.
    quota: tokio::sync::Mutex<Cached>,
    /// Dernières statistiques lues, même verrou : une seule lecture à la fois.
    stats: tokio::sync::Mutex<CachedStats>,
}

/// Le jeton n'apparaît jamais dans un `{:?}`.
impl std::fmt::Debug for Memoire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Memoire")
            .field("url", &self.url)
            .field("token", &"<masqué>")
            .field("locataire", &self.locataire)
            .finish()
    }
}

impl Memoire {
    pub fn new(config: &MemoireConfig) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(config.timeout)
            .user_agent(concat!("dashu/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            url: config.url.trim_end_matches('/').to_string(),
            token: config.token.clone(),
            service: config.service_token.clone(),
            locataire: None,
            timeout: config.timeout,
            http,
            quota: tokio::sync::Mutex::new(None),
            stats: tokio::sync::Mutex::new(None),
        })
    }

    /// Le jeton `service` est réglé : l'outil est ouvert à chaque compte.
    pub fn ouverte(&self) -> bool {
        self.service.is_some()
    }

    /// Cette vue est celle d'un locataire (pas de `principal`).
    pub fn est_locataire(&self) -> bool {
        self.locataire.is_some()
    }

    /// La vue d'un locataire : tous ses appels partent avec le jeton `service`
    /// et son en-tête, jamais avec `MEMOIRE_TOKEN`. `None` sans jeton `service`.
    /// `locataire` vient de la table `memoire_locataires`, jamais d'une requête.
    pub fn chez(&self, locataire: &str) -> Option<Memoire> {
        Some(Memoire {
            url: self.url.clone(),
            token: self.service.clone()?,
            service: None,
            locataire: Some(locataire.to_string()),
            timeout: self.timeout,
            http: self.http.clone(),
            quota: tokio::sync::Mutex::new(None),
            stats: tokio::sync::Mutex::new(None),
        })
    }

    /// `POST /api/locataire` : crée l'espace d'un locataire (sans effet s'il
    /// existe). Jeton `service` seulement.
    pub async fn creer_locataire(&self, locataire: &str) -> Result<(), MemoireError> {
        self.cycle_de_vie(reqwest::Method::POST, locataire).await
    }

    /// `DELETE /api/locataire` : supprime l'espace entier d'un locataire
    /// (irréversible, sans effet s'il n'existe plus). Jeton `service` seulement.
    pub async fn supprimer_locataire(&self, locataire: &str) -> Result<(), MemoireError> {
        self.cycle_de_vie(reqwest::Method::DELETE, locataire).await
    }

    async fn cycle_de_vie(
        &self,
        methode: reqwest::Method,
        locataire: &str,
    ) -> Result<(), MemoireError> {
        let Some(service) = &self.service else {
            return Err(MemoireError::Unreachable);
        };
        let response = self
            .http
            .request(methode.clone(), format!("{}/api/locataire", self.url))
            .bearer_auth(service)
            .header("X-Memoire-Locataire", locataire)
            .timeout(self.timeout)
            .send()
            .await
            .map_err(|error| {
                tracing::warn!(erreur = %error.without_url(), "mémoire : {methode} du locataire impossible");
                MemoireError::Unreachable
            })?;
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        tracing::warn!(
            status = status.as_u16(),
            "mémoire : {methode} du locataire refusé"
        );
        Err(MemoireError::Refused {
            status: status.as_u16(),
            message: default_message(status),
        })
    }

    /// Appelle un outil du MCP du service (`POST /mcp`, `tools/call`) pour ce
    /// locataire et rend son résultat tel quel (`content`, `isError`). Refusé
    /// sur la vue de `principal` : le connecteur public n'y touche jamais.
    pub async fn appeler_outil(
        &self,
        outil: &str,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value, MemoireError> {
        let Some(locataire) = &self.locataire else {
            return Err(MemoireError::Unreachable);
        };
        let message = serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": outil, "arguments": arguments },
        });
        let response = self
            .http
            .post(format!("{}/mcp", self.url))
            .bearer_auth(&self.token)
            .header("X-Memoire-Locataire", locataire)
            .json(&message)
            .timeout(self.timeout)
            .send()
            .await
            .map_err(|error| {
                tracing::warn!(erreur = %error.without_url(), "mémoire : outil injoignable");
                MemoireError::Unreachable
            })?;
        let status = response.status();
        if !status.is_success() {
            tracing::info!(status = status.as_u16(), "mémoire : outil refusé");
            return Err(MemoireError::Refused {
                status: status.as_u16(),
                message: default_message(status),
            });
        }
        if response
            .content_length()
            .is_some_and(|n| n > 4 * 1024 * 1024)
        {
            return Err(MemoireError::Unreachable);
        }
        let mut reponse: serde_json::Value = response.json().await.map_err(|error| {
            tracing::warn!(erreur = %error.without_url(), "mémoire : réponse d'outil illisible");
            MemoireError::Unreachable
        })?;
        if let Some(erreur) = reponse.get("error") {
            let message = erreur["message"].as_str().unwrap_or("appel refusé");
            return Err(MemoireError::Refused {
                status: 400,
                message: message.into(),
            });
        }
        Ok(reponse["result"].take())
    }

    /// Un `GET` : `path` commence par `/api/`, `query` est encodé ici.
    /// Rend le type annoncé et le corps, lu au fil de l'eau et limité à `max`
    /// octets (au-delà, la lecture s'arrête : jamais tout en mémoire).
    async fn get(
        &self,
        path: &str,
        query: &[(&str, &str)],
        timeout: Duration,
        max: usize,
    ) -> Result<(String, Vec<u8>), MemoireError> {
        let (content_type, mut response) = self.envoyer(path, query, timeout, max).await?;
        let mut bytes: Vec<u8> = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    if bytes.len() + chunk.len() > max {
                        tracing::warn!(
                            chemin = chemin_journal(path),
                            "mémoire : réponse trop grosse"
                        );
                        return Err(MemoireError::Unreachable);
                    }
                    bytes.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(error) => {
                    tracing::warn!(chemin = chemin_journal(path), erreur = %error.without_url(), "mémoire : réponse coupée");
                    return Err(MemoireError::Unreachable);
                }
            }
        }
        Ok((content_type, bytes))
    }

    /// Envoie le `GET` et vérifie le statut (redirection, taille annoncée,
    /// 404, refus) ; le corps d'une réponse réussie reste à lire.
    async fn envoyer(
        &self,
        path: &str,
        query: &[(&str, &str)],
        timeout: Duration,
        max: usize,
    ) -> Result<(String, reqwest::Response), MemoireError> {
        let mut request = self
            .http
            .get(format!("{}{path}", self.url))
            .query(query)
            .bearer_auth(&self.token)
            .timeout(timeout);
        if let Some(locataire) = &self.locataire {
            request = request.header("X-Memoire-Locataire", locataire);
        }
        let response = request
            .send()
            .await
            .map_err(|error| {
                // L'erreur de reqwest ne contient que l'adresse (sans jeton).
                tracing::warn!(chemin = chemin_journal(path), erreur = %error.without_url(), "mémoire : service injoignable");
                MemoireError::Unreachable
            })?;
        let status = response.status();
        if status.is_redirection() {
            tracing::warn!(
                chemin = chemin_journal(path),
                status = status.as_u16(),
                "mémoire : redirection refusée"
            );
            return Err(MemoireError::Unreachable);
        }
        if response.content_length().is_some_and(|n| n > max as u64) {
            tracing::warn!(
                chemin = chemin_journal(path),
                "mémoire : réponse trop grosse"
            );
            return Err(MemoireError::Unreachable);
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string();
        if status.is_success() {
            return Ok((content_type, response));
        }
        if status == StatusCode::NOT_FOUND {
            return Err(MemoireError::NotFound);
        }
        tracing::info!(
            chemin = chemin_journal(path),
            status = status.as_u16(),
            "mémoire : refus du service"
        );
        Err(MemoireError::Refused {
            status: status.as_u16(),
            message: default_message(status),
        })
    }

    async fn json<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T, MemoireError> {
        let (_, bytes) = self
            .get(path, query, self.timeout, 16 * 1024 * 1024)
            .await?;
        serde_json::from_slice(&bytes).map_err(|error| {
            tracing::warn!(chemin = chemin_journal(path), erreur = ?error.classify(), "mémoire : réponse illisible");
            MemoireError::Unreachable
        })
    }

    /// Les notes : recherche `q` (vide : toutes), filtres de type et de tag.
    pub async fn notes(
        &self,
        q: &str,
        note_type: Option<&str>,
        tag: Option<&str>,
    ) -> Result<Vec<NoteResume>, MemoireError> {
        let mut query: Vec<(&str, &str)> = Vec::new();
        if !q.is_empty() {
            query.push(("q", q));
        }
        if let Some(note_type) = note_type {
            query.push(("type", note_type));
        }
        if let Some(tag) = tag {
            query.push(("tag", tag));
        }
        self.json("/api/notes", &query).await
    }

    /// Une note complète. `slug` doit être un slug valide (`segment`).
    pub async fn note(&self, slug: &str) -> Result<Note, MemoireError> {
        let path = format!("/api/notes/{}", slug_segment(slug)?);
        self.json(&path, &[]).await
    }

    /// Les notes et leurs liens.
    pub async fn graphe(&self) -> Result<Graphe, MemoireError> {
        self.json("/api/graphe", &[]).await
    }

    /// Les runs, du plus récent au plus ancien, filtrés.
    pub async fn runs(&self, filters: &RunFilters<'_>) -> Result<Vec<RunResume>, MemoireError> {
        let mut query: Vec<(&str, &str)> = Vec::new();
        if let Some(compte) = filters.compte {
            query.push(("compte", compte));
        }
        if let Some(statut) = filters.statut {
            query.push(("statut", statut));
        }
        let avant = filters.avant.map(|a| a.to_string());
        if let Some(avant) = &avant {
            query.push(("avant", avant));
        }
        self.json("/api/runs", &query).await
    }

    /// L'usage par jour et par étiquettes (`GET /api/historique`), des runs
    /// commencés dans `[depuis, jusqua[` (secondes Unix), pour un compte ou
    /// pour tous. Un service d'avant l'historique répond 404 : `NotFound`.
    pub async fn historique(
        &self,
        depuis: i64,
        jusqua: i64,
        compte: Option<&str>,
    ) -> Result<Historique, MemoireError> {
        let (depuis, jusqua) = (depuis.to_string(), jusqua.to_string());
        let mut query = vec![("depuis", depuis.as_str()), ("jusqua", jusqua.as_str())];
        if let Some(compte) = compte {
            query.push(("compte", compte));
        }
        self.json("/api/historique", &query).await
    }

    /// Les points de quota de `[depuis, jusqua[` (`GET /api/quota/historique`).
    /// Un service d'avant cette route répond 404 : `NotFound`.
    pub async fn quota_historique(
        &self,
        depuis: i64,
        jusqua: i64,
    ) -> Result<HistoriqueQuota, MemoireError> {
        let (depuis, jusqua) = (depuis.to_string(), jusqua.to_string());
        self.json(
            "/api/quota/historique",
            &[("depuis", depuis.as_str()), ("jusqua", jusqua.as_str())],
        )
        .await
    }

    /// Les runs commencés à partir de `depuis`, page après page (`avant`), au
    /// plus `RUNS_PAGES_MAX` pages ; `true` si la liste a été coupée.
    /// raccourci : deux runs commencés à la même seconde, à cheval sur deux
    /// pages, perdent le second (le service pagine sur `debut`), à reprendre
    /// si le service pagine un jour sur un curseur.
    async fn runs_depuis(&self, depuis: i64) -> Result<(Vec<RunLeger>, bool), MemoireError> {
        let mut runs = Vec::new();
        let mut avant = None;
        for _ in 0..RUNS_PAGES_MAX {
            let page = self
                .runs(&RunFilters {
                    avant,
                    ..Default::default()
                })
                .await?;
            runs.extend(
                page.iter()
                    .filter(|r| r.debut >= depuis)
                    .map(RunLeger::from),
            );
            let Some(dernier) = page.last().map(|r| r.debut) else {
                return Ok((runs, false));
            };
            if page.len() < super::runs::PAGE as usize || dernier < depuis {
                return Ok((runs, false));
            }
            if avant.is_some_and(|a| dernier >= a) {
                // Le service n'avance pas : mieux vaut s'arrêter que boucler.
                return Ok((runs, true));
            }
            avant = Some(dernier);
        }
        Ok((runs, true))
    }

    /// L'usage et les runs de `[depuis, jusqua[`, en cache 60 secondes (un
    /// échec, 15) : une période plus courte que celle en cache s'en sert, les
    /// pages filtrent elles-mêmes (voir `historique::construire`).
    pub async fn statistiques(
        &self,
        depuis: i64,
        jusqua: i64,
    ) -> Result<Arc<Statistiques>, MemoireError> {
        let mut cache = self.stats.lock().await;
        if let Some((at, lu_depuis, lu_jusqua, result)) = cache.as_ref() {
            let ttl = if result.is_ok() {
                CACHE_OK
            } else {
                CACHE_FAILED
            };
            if *lu_jusqua == jusqua && depuis >= *lu_depuis && at.elapsed() < ttl {
                return result.clone();
            }
        }
        let (historique, runs) = tokio::join!(
            self.historique(depuis, jusqua, None),
            self.runs_depuis(depuis)
        );
        let result = match (historique, runs) {
            (Ok(historique), Ok((runs, runs_tronque))) => Ok(Arc::new(Statistiques {
                historique,
                runs,
                runs_tronque,
            })),
            (Err(error), _) | (_, Err(error)) => Err(error),
        };
        *cache = Some((Instant::now(), depuis, jusqua, result.clone()));
        result
    }

    /// Un run : son rapport et la liste de ses fichiers.
    pub async fn run(&self, id: &str) -> Result<Run, MemoireError> {
        let path = format!("/api/runs/{}", run_path(id)?);
        self.json(&path, &[]).await
    }

    /// Un fichier d'un run (capture d'écran). Le contenu n'est qu'une donnée :
    /// l'appelant décide s'il le relaie (voir `pages::run_file`).
    pub async fn run_file(&self, id: &str, name: &str) -> Result<Fichier, MemoireError> {
        let path = format!(
            "/api/runs/{}/fichiers/{}",
            run_path(id)?,
            file_segment(name)?
        );
        let (content_type, bytes) = self.get(&path, &[], self.timeout, IMAGE_MAX).await?;
        Ok(Fichier {
            content_type,
            bytes,
        })
    }

    /// Le vault entier, en zip, lu au fil de l'eau : l'appelant le relaie au
    /// navigateur sans le garder en mémoire. Au plus `FILE_MAX` octets et
    /// `ZIP_TIMEOUT` en tout (le délai de la requête couvre le corps) ; au-delà,
    /// ou si le service coupe, la lecture se termine par une erreur (le
    /// navigateur ne prend pas un zip tronqué pour un zip complet).
    pub async fn vault_zip(&self) -> Result<FluxZip, MemoireError> {
        let (_, mut response) = self
            .envoyer("/api/vault.zip", &[], ZIP_TIMEOUT, FILE_MAX)
            .await?;
        let (mut ecrivain, lecteur) = tokio::io::duplex(64 * 1024);
        let echec = Arc::new(AtomicBool::new(false));
        let drapeau = echec.clone();
        tokio::spawn(async move {
            let mut total = 0usize;
            loop {
                match response.chunk().await {
                    Ok(Some(chunk)) => {
                        total += chunk.len();
                        if total > FILE_MAX {
                            tracing::warn!("mémoire : zip du vault trop gros, arrêté");
                            drapeau.store(true, Ordering::SeqCst);
                            break;
                        }
                        if ecrivain.write_all(&chunk).await.is_err() {
                            // Le navigateur est parti.
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        tracing::warn!(erreur = %error.without_url(), "mémoire : zip du vault coupé");
                        drapeau.store(true, Ordering::SeqCst);
                        break;
                    }
                }
            }
        });
        Ok(FluxZip { lecteur, echec })
    }

    /// Le quota de tous les comptes, l'alerte du gardien, le rythme cumulé et
    /// le compte conseillé (ces deux-là seulement si le service les envoie),
    /// en cache 60 secondes (un échec, 15 secondes).
    pub async fn quota(&self) -> Result<Arc<Verdict>, MemoireError> {
        let mut cache = self.quota.lock().await;
        if let Some((at, result)) = cache.as_ref() {
            let ttl = if result.is_ok() {
                CACHE_OK
            } else {
                CACHE_FAILED
            };
            if at.elapsed() < ttl {
                return result.clone();
            }
        }
        let result = self.json::<Verdict>("/api/quota", &[]).await.map(Arc::new);
        *cache = Some((Instant::now(), result.clone()));
        result
    }
}

/// Message d'un refus sans corps lisible.
fn default_message(status: StatusCode) -> String {
    match status.as_u16() {
        401 => "le service refuse le jeton (MEMOIRE_TOKEN).".into(),
        403 => "le jeton n'a pas la portée nécessaire.".into(),
        429 => "trop de requêtes, réessaie dans une minute.".into(),
        code => format!("le service a répondu {code}."),
    }
}

/// Le chemin pour les journaux, sans ce qui suit `/api/<route>` : le slug
/// d'une note ou le nom d'un run peut porter un titre.
fn chemin_journal(path: &str) -> &str {
    path.match_indices('/')
        .nth(2)
        .map_or(path, |(i, _)| &path[..i])
}

fn invalid() -> MemoireError {
    MemoireError::NotFound
}

/// Un slug venu de l'adresse : celui de `modele::valid_slug`, rien d'autre.
fn slug_segment(slug: &str) -> Result<&str, MemoireError> {
    if super::modele::valid_slug(slug) {
        Ok(slug)
    } else {
        Err(invalid())
    }
}

/// Un nom de capture qu'on relaie : un nom de fichier valable qui finit en
/// `.png`, `.jpg`, `.jpeg` ou `.webp`. Tout autre nom (rapport, transcription)
/// n'a aucune raison d'aller jusqu'au service.
pub fn image_name(name: &str) -> bool {
    valid_file_name(name)
        && name.rsplit_once('.').is_some_and(|(stem, ext)| {
            !stem.is_empty() && ["png", "jpg", "jpeg", "webp"].contains(&ext)
        })
}

/// Un nom de fichier de run : lettres minuscules, chiffres, `.`, `-` et `_`,
/// sans `..` (règle du service).
pub fn valid_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name.contains("..")
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
}

fn file_segment(name: &str) -> Result<&str, MemoireError> {
    if valid_file_name(name) {
        Ok(name)
    } else {
        Err(invalid())
    }
}

/// Un identifiant de run : `AAAA-MM-JJ/HHMMSS-agent`, deux morceaux de lettres,
/// chiffres, `.`, `-` et `_`.
pub fn valid_run_id(id: &str) -> bool {
    let mut parts = id.split('/');
    let (Some(day), Some(run), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let ok = |part: &str| {
        !part.is_empty()
            && part.len() <= 100
            && !part.contains("..")
            && !part.starts_with('.')
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    ok(day) && ok(run)
}

/// L'identifiant d'un run dans une adresse du service : `{jour}/{nom}`, deux
/// morceaux de chemin, chacun déjà vérifié (aucun caractère à encoder).
fn run_path(id: &str) -> Result<&str, MemoireError> {
    if valid_run_id(id) {
        Ok(id)
    } else {
        Err(invalid())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chemin_des_journaux_sans_slug() {
        assert_eq!(chemin_journal("/api/notes/profil-remi"), "/api/notes");
        assert_eq!(chemin_journal("/api/runs/2026-12-08/101500-x"), "/api/runs");
        assert_eq!(chemin_journal("/api/graphe"), "/api/graphe");
        assert_eq!(chemin_journal("/api/vault.zip"), "/api/vault.zip");
    }

    #[test]
    fn morceaux_d_adresse() {
        assert!(slug_segment("profil-remi").is_ok());
        for bad in ["", "../x", "a/b", "A", "é", "a b", "a?b"] {
            assert!(slug_segment(bad).is_err(), "{bad}");
        }
        assert!(valid_file_name("001.png"));
        assert!(image_name("001.png") && image_name("a.jpg") && image_name("a.webp"));
        for non_image in [
            "run.md",
            "transcript.jsonl",
            "a.gif",
            "png",
            ".png",
            "a.html",
        ] {
            assert!(!image_name(non_image), "{non_image}");
        }
        for bad in [
            "", "../a.png", "a/b.png", "A.png", ".png", "a b.png", "a..png",
        ] {
            assert!(!valid_file_name(bad), "{bad}");
        }
        assert_eq!(
            run_path("2026-12-08/101500-explorateur").unwrap(),
            "2026-12-08/101500-explorateur"
        );
        for bad in [
            "",
            "2026-12-08",
            "a/b/c",
            "../x/y",
            "a/..",
            "a/b c",
            "/b",
            "a/",
        ] {
            assert!(run_path(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn le_jeton_n_est_pas_dans_le_debug() {
        let config = MemoireConfig::new(
            "https://memoire.test".into(),
            "mem_secret0123456789abcdef".into(),
        );
        let memoire = Memoire::new(&config).unwrap();
        assert!(!format!("{memoire:?}").contains("secret0123"));
        assert!(!format!("{config:?}").contains("secret0123"));
    }
}
