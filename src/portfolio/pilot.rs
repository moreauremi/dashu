//! Client du pilote du portfolio (SPEC, « Module Portfolio », « Appels au
//! pilote »). Contrat : `docs/homelab/api/pilot.openapi.yaml`, dans le dépôt
//! du portfolio.
//!
//! Toujours appelé par le serveur de dashu. Le jeton ne sort d'ici que dans
//! l'en-tête `Authorization` ; il n'est ni journalisé, ni recopié dans une
//! erreur. Aucune redirection n'est suivie : le jeton ne part jamais vers une
//! autre adresse que celle réglée.

use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::PortfolioConfig;

/// Délai des actions qui passent par l'IA du pilote (brouillon, reformulation).
const AI_TIMEOUT: Duration = Duration::from_secs(120);
/// Délai de republier et de revenir en arrière : le pilote attend la fin de
/// `portfolio-deploy` (15 minutes au plus de son côté).
const DEPLOY_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Durée de vie de l'état en cache, puis d'un échec.
const CACHE_OK: Duration = Duration::from_secs(60);
const CACHE_FAILED: Duration = Duration::from_secs(15);

/// Message montré quand le pilote ne répond pas.
pub const UNREACHABLE: &str = "Portfolio injoignable";

/// Un appel qui n'a pas abouti.
#[derive(Debug, Clone)]
pub enum PilotError {
    /// Pas de réponse (pilote arrêté, réseau, délai dépassé) ou réponse
    /// illisible.
    Unreachable,
    /// Le pilote a répondu une erreur : son statut, son message (français,
    /// sans secret), et la sortie de `portfolio-deploy` s'il y en a une.
    Refused {
        status: u16,
        message: String,
        output: Option<String>,
    },
}

impl PilotError {
    /// Le message à montrer.
    pub fn message(&self) -> String {
        match self {
            Self::Unreachable => format!("{UNREACHABLE} : réessaie dans un instant."),
            Self::Refused { message, .. } => message.clone(),
        }
    }

    /// Statut HTTP du refus, 0 si le pilote n'a pas répondu.
    pub fn status(&self) -> u16 {
        match self {
            Self::Unreachable => 0,
            Self::Refused { status, .. } => *status,
        }
    }

    /// Le message, suivi de la dernière ligne de la sortie de publication.
    pub fn with_output(&self) -> String {
        match self {
            Self::Refused {
                output: Some(output),
                ..
            } => match last_line(output) {
                "" => self.message(),
                line => format!("{} ({line})", self.message()),
            },
            _ => self.message(),
        }
    }
}

/// Dernière ligne non vide d'une sortie.
pub fn last_line(output: &str) -> &str {
    output
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
}

// ---------------------------------------------------------------------
// Ce que répond le pilote (champs facultatifs tolérés : un pilote plus
// récent peut en ajouter, un champ absent ne casse pas l'affichage).
// ---------------------------------------------------------------------

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Etat {
    #[serde(default)]
    pub site: Site,
    #[serde(default)]
    pub collecte: Collecte,
    #[serde(default)]
    pub sujets: Vec<Sujet>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Site {
    pub sha: Option<String>,
    /// `20261207-070412-4f2a9c1` : date, heure et commit de la version en ligne.
    pub version: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Collecte {
    /// `Mon 2026-12-07 07:09:31 CET`
    pub derniere: Option<String>,
    /// `success`, ou le résultat systemd d'un échec.
    pub resultat: Option<String>,
    /// `Mon 2026-12-14 07:00:00 CET`
    pub prochaine: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sujet {
    pub id: String,
    pub nom: String,
    /// `AAAA-MM-JJ`, ou `None` si aucune synthèse.
    pub derniere_synthese: Option<String>,
    #[serde(default)]
    pub a_traiter: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Visites {
    #[serde(default)]
    pub total: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Actualite {
    #[serde(default)]
    pub n: i64,
    pub id: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub titre: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub resume: String,
}

/// Un brouillon de synthèse. Gardé dans la session entre « Préparer » et
/// « Publier » (le pilote n'a pas de route pour le relire).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Brouillon {
    pub id: i64,
    pub sujet: String,
    pub titre: String,
    pub texte: String,
    #[serde(default)]
    pub sources: Vec<Source>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Source {
    #[serde(default)]
    pub titre: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub url: String,
}

/// Ce que le widget montre : l'état, et les visites (qui peuvent manquer
/// seules : GoatCounter non configuré).
#[derive(Debug, Clone)]
pub struct Overview {
    pub etat: Etat,
    pub visites: Result<Visites, PilotError>,
}

/// L'état en cache : l'heure de lecture, et ce qu'elle a donné.
type Cached = Option<(Instant, Result<Arc<Overview>, PilotError>)>;

/// Le pilote, tel que dashu le voit.
pub struct Pilot {
    url: String,
    token: String,
    timeout: Duration,
    http: reqwest::Client,
    /// Dernier état lu, avec l'heure de lecture. Le verrou est gardé pendant
    /// la lecture : deux widgets ouverts ensemble ne font qu'un appel.
    cache: tokio::sync::Mutex<Cached>,
}

/// Le jeton n'apparaît jamais dans un `{:?}`.
impl std::fmt::Debug for Pilot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pilot")
            .field("url", &self.url)
            .field("token", &"<masqué>")
            .finish()
    }
}

impl Pilot {
    pub fn new(config: &PortfolioConfig) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(config.timeout)
            .user_agent(concat!("dashu/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            url: config.url.trim_end_matches('/').to_string(),
            token: config.token.clone(),
            timeout: config.timeout,
            http,
            cache: tokio::sync::Mutex::new(None),
        })
    }

    /// Un appel : `path` commence par `/api/`. Le corps est envoyé en JSON.
    async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        timeout: Duration,
    ) -> Result<T, PilotError> {
        let mut request = self
            .http
            .request(method.clone(), format!("{}{path}", self.url))
            .bearer_auth(&self.token)
            .timeout(timeout);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = match request.send().await {
            Ok(response) => response,
            Err(error) => {
                // L'erreur de reqwest ne contient que l'adresse (sans jeton).
                tracing::warn!(%method, chemin = path, erreur = %error.without_url(), "portfolio : pilote injoignable");
                return Err(PilotError::Unreachable);
            }
        };
        let status = response.status();
        let bytes = match response.bytes().await {
            Ok(bytes) => bytes,
            Err(error) => {
                tracing::warn!(%method, chemin = path, erreur = %error.without_url(), "portfolio : réponse coupée");
                return Err(PilotError::Unreachable);
            }
        };
        if status.is_success() {
            return serde_json::from_slice(&bytes).map_err(|error| {
                tracing::warn!(%method, chemin = path, %error, "portfolio : réponse illisible");
                PilotError::Unreachable
            });
        }
        if status.is_redirection() {
            tracing::warn!(%method, chemin = path, status = status.as_u16(), "portfolio : redirection refusée");
            return Err(PilotError::Unreachable);
        }
        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        let message = body["erreur"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| default_message(status));
        let output = body["sortie"].as_str().map(str::to_string);
        tracing::info!(%method, chemin = path, status = status.as_u16(), "portfolio : refus du pilote");
        Err(PilotError::Refused {
            status: status.as_u16(),
            message,
            output,
        })
    }

    /// L'état et les visites des 30 derniers jours, en cache 60 secondes (un
    /// échec, 15 secondes).
    pub async fn overview(&self) -> Result<Arc<Overview>, PilotError> {
        let mut cache = self.cache.lock().await;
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
        let (etat, visites) = tokio::join!(
            self.call::<Etat>(Method::GET, "/api/etat", None, self.timeout),
            self.call::<Visites>(Method::GET, "/api/visites?jours=30", None, self.timeout),
        );
        let result = etat.map(|etat| Arc::new(Overview { etat, visites }));
        *cache = Some((Instant::now(), result.clone()));
        result
    }

    /// Oublie l'état en cache : après une action qui écrit.
    pub async fn forget(&self) {
        *self.cache.lock().await = None;
    }

    /// Les actualités d'un sujet postérieures à sa dernière synthèse.
    pub async fn to_process(&self, sujet: &str) -> Result<Vec<Actualite>, PilotError> {
        let path = format!("/api/veille/{}/actualites?a_traiter=true", segment(sujet)?);
        self.call(Method::GET, &path, None, self.timeout).await
    }

    /// Retire une actualité hors sujet (un commit sur le portfolio).
    pub async fn remove_news(&self, sujet: &str, id: &str) -> Result<(), PilotError> {
        let path = format!(
            "/api/veille/{}/actualites/{}",
            segment(sujet)?,
            segment(id)?
        );
        let _: Value = self.call(Method::DELETE, &path, None, self.timeout).await?;
        self.forget().await;
        Ok(())
    }

    /// Relance la collecte de la veille (asynchrone côté pilote).
    pub async fn collect(&self) -> Result<(), PilotError> {
        let _: Value = self
            .call(Method::POST, "/api/veille/collecte", None, self.timeout)
            .await?;
        self.forget().await;
        Ok(())
    }

    /// Prépare un brouillon : l'IA du pilote met l'avis en forme.
    pub async fn draft(
        &self,
        sujet: &str,
        ids: &[String],
        avis: &str,
    ) -> Result<Brouillon, PilotError> {
        let body = serde_json::json!({ "sujet": segment(sujet)?, "ids": ids, "avis": avis });
        self.call(Method::POST, "/api/syntheses", Some(body), AI_TIMEOUT)
            .await
    }

    /// Reformule un passage d'un brouillon : la proposition de l'IA.
    pub async fn rephrase(&self, id: i64, texte: &str) -> Result<String, PilotError> {
        #[derive(Deserialize)]
        struct Proposition {
            texte: String,
        }
        let path = format!("/api/syntheses/{id}/reformuler");
        let body = serde_json::json!({ "texte": texte });
        let proposition: Proposition = self
            .call(Method::POST, &path, Some(body), AI_TIMEOUT)
            .await?;
        Ok(proposition.texte)
    }

    /// Publie un brouillon relu (titre et texte retouchés).
    pub async fn publish_draft(&self, id: i64, titre: &str, texte: &str) -> Result<(), PilotError> {
        let path = format!("/api/syntheses/{id}/publier");
        let body = serde_json::json!({ "titre": titre, "texte": texte });
        // La publication du site suit le commit : jusqu'à quelques minutes.
        let _: Value = self
            .call(Method::POST, &path, Some(body), DEPLOY_TIMEOUT)
            .await?;
        self.forget().await;
        Ok(())
    }

    /// Abandonne un brouillon : il ne pourra plus être publié.
    pub async fn abandon(&self, id: i64) -> Result<(), PilotError> {
        let path = format!("/api/syntheses/{id}");
        let _: Value = self.call(Method::DELETE, &path, None, self.timeout).await?;
        Ok(())
    }

    /// Republie `main` ; rend la sortie de `portfolio-deploy`.
    pub async fn republish(&self) -> Result<String, PilotError> {
        self.deploy("/api/publier").await
    }

    /// Revient à la version précédente ; rend la sortie.
    pub async fn rollback(&self) -> Result<String, PilotError> {
        self.deploy("/api/retour-arriere").await
    }

    async fn deploy(&self, path: &str) -> Result<String, PilotError> {
        #[derive(Deserialize)]
        struct Sortie {
            #[serde(default)]
            sortie: String,
        }
        let result: Result<Sortie, PilotError> =
            self.call(Method::POST, path, None, DEPLOY_TIMEOUT).await;
        self.forget().await;
        Ok(result?.sortie)
    }
}

/// Message d'un refus sans corps lisible.
fn default_message(status: StatusCode) -> String {
    match status.as_u16() {
        401 => "Le pilote refuse le jeton : à vérifier dans Réglages › Instance.".into(),
        403 => "Le jeton du pilote n'a pas la portée nécessaire.".into(),
        429 => "Trop de requêtes vers le pilote : réessaie dans une minute.".into(),
        code => format!("Le pilote a répondu {code}."),
    }
}

/// Un morceau d'adresse venu de la page (sujet, identifiant d'actualité) :
/// lettres, chiffres, tirets et soulignés seulement.
pub fn segment(value: &str) -> Result<&str, PilotError> {
    let ok = !value.is_empty()
        && value.len() <= 100
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok {
        Ok(value)
    } else {
        Err(PilotError::Refused {
            status: 400,
            message: "Sujet ou actualité invalide.".into(),
            output: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn morceaux_d_adresse() {
        assert!(segment("cybersecurite").is_ok());
        assert!(segment("8399b40c8498").is_ok());
        for bad in ["", "../etat", "a/b", "a?b", "é", "a b"] {
            assert!(segment(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn derniere_ligne_de_sortie() {
        assert_eq!(
            last_line("Publication…\nEn ligne : 2026.\n\n"),
            "En ligne : 2026."
        );
        assert_eq!(last_line(""), "");
    }

    #[test]
    fn le_jeton_n_est_pas_dans_le_debug() {
        let config = PortfolioConfig::new(
            "https://pilote.test".into(),
            "jeton-secret-0123456789".into(),
        );
        let pilot = Pilot::new(&config).unwrap();
        assert!(!format!("{pilot:?}").contains("jeton-secret"));
        assert!(!format!("{config:?}").contains("jeton-secret"));
    }
}
