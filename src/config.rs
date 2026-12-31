//! Configuration : les variables d'environnement d'abord, puis les réglages
//! de l'instance rangés en base (SPEC, « Installation simple », étape 4).
//!
//! En local, un fichier `.env` à la racine est lu en complément (les vraies
//! variables d'environnement gardent la priorité). En production, c'est
//! `/etc/dashu/dashu.env` (systemd) ou Docker qui les fournit. Voir
//! `.env.example`.
//!
//! Une installation par l'assistant du premier lancement n'a pas besoin de
//! ce fichier : l'adresse publique, la connexion Google et les adresses
//! autorisées viennent de la base (`crate::instance`), et le secret de
//! session d'un fichier `secret` créé à côté de la base. Une variable
//! d'environnement l'emporte toujours, et la valeur ne se change alors pas
//! depuis le site (`FromEnv`).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::str::FromStr;

use anyhow::{Context, bail};
use chrono::NaiveDate;
use sqlx::SqlitePool;
use sqlx::sqlite::SqliteConnectOptions;

#[derive(Debug, Clone)]
pub struct Config {
    /// Par exemple `sqlite:///data/dashu.db`.
    pub database_url: String,
    /// URL publique du site, sans barre finale : `https://app.survol.dev`.
    pub base_url: String,
    pub bind_addr: SocketAddr,
    /// Emails autorisés à se connecter, en minuscules.
    pub allowed_emails: Vec<String>,
    /// Sert à signer le cookie de session (64 caractères minimum).
    pub session_secret: String,
    /// `None` si les identifiants Google ne sont pas renseignés : le bouton
    /// « Continuer avec Google » est alors masqué.
    pub google: Option<GoogleConfig>,
    /// Connexion Microsoft Entra ID des écoles (`MICROSOFT_CLIENT_ID` et
    /// `MICROSOFT_CLIENT_SECRET`). `None` : aucun bouton Microsoft.
    pub microsoft: Option<MicrosoftConfig>,
    /// Logs en JSON (une ligne par événement) plutôt qu'en texte.
    pub log_json: bool,
    /// `None` si `API_TOKEN` n'est pas renseigné : l'API n'accepte alors que
    /// les jetons personnels (Réglages › Connexions).
    pub api: Option<ApiConfig>,
    /// `None` si `FILES_DIR` n'est pas renseigné : la page Fichiers l'indique
    /// et n'accepte aucun envoi.
    pub files: Option<FilesConfig>,
    /// Dossier de travail partagé avec le service de conversion
    /// (`/srv/dashu/tmp`). `None` : pas de compression (bouton absent).
    pub work_dir: Option<std::path::PathBuf>,
    /// Le moteur de l'outil Réunion, posé par `dashu-reunion` (`REUNION_DIR`,
    /// `/opt/dashu/reunion` sinon). Absent : la page le dit.
    pub reunion_dir: std::path::PathBuf,
    /// `DOWNLOADER_EMAIL` : le seul compte qui a le téléchargeur de liens
    /// (SPEC v2, « Outils : téléchargeur de liens »). `None` : l'outil
    /// n'existe pas sur ce serveur.
    pub downloader_email: Option<String>,
    /// L'IA de 1Life (module Audit) : la clé d'Anthropic et les modèles
    /// proposés. Sans clé, la génération n'est pas proposée.
    pub ai: AiConfig,
    /// Module Portfolio (SPEC, « Module Portfolio ») : l'adresse du pilote du
    /// portfolio et le jeton `dashu`. `None` : le module n'existe pas.
    pub portfolio: Option<PortfolioConfig>,
    /// Le relais SMTP du courrier (`SMTP_*`). `None` : aucun courriel ne part.
    pub smtp: Option<SmtpConfig>,
    /// L'outil « Mémoire » (SPEC, « Mémoire de Claude », étape 5) : l'adresse
    /// du service et le jeton `dashu`. `None` : l'outil n'existe pas.
    pub memoire: Option<MemoireConfig>,
    /// Le paiement par Stripe (`crate::abonnement`). `None` sans
    /// `STRIPE_SECRET_KEY` ou sans `PAIEMENT_ACTIF=1` : ni bouton ni webhook.
    pub stripe: Option<StripeConfig>,
    /// La messagerie (`crate::messagerie`), éteinte pour tout le serveur sans
    /// `MESSAGERIE_ACTIVE=1` (et `SIGNALEMENT_ACTIF=1`) : aucune page, aucune
    /// route, aucun bouton.
    pub messagerie: bool,
    /// L'instant à partir duquel tous les comptes sont joignables dans la
    /// messagerie, sauf refus (`MESSAGERIE_POUR_TOUS_LE`, `messagerie::accord`).
    pub messagerie_pour_tous: i64,
    /// Signaler et bloquer (`crate::signalements`), avec la suspension par
    /// l'administrateur et les mots interdits. Éteint sans
    /// `SIGNALEMENT_ACTIF=1` : ces règles s'annoncent d'abord dans les CGU.
    pub signalement: bool,
    /// « Ce qui a changé » dans un agenda reçu par lien : toujours
    /// `calendar::changements::AFFICHER_CHANGEMENTS`, sauf dans les essais.
    pub changements: bool,
    /// La porte de l'app iPhone (`crate::appli`). `APP_IOS=off` la coupe : 503,
    /// sans déconnecter personne.
    pub app_ios: bool,
    /// Réglages de l'instance donnés par l'environnement : ils ne se changent
    /// pas depuis le site (Réglages › Instance les montre verrouillés).
    pub from_env: FromEnv,
}

/// Quels réglages de l'instance viennent de l'environnement.
#[derive(Debug, Clone, Default)]
pub struct FromEnv {
    /// `BASE_URL`.
    pub base_url: bool,
    /// `GOOGLE_CLIENT_ID` ou `GOOGLE_CLIENT_SECRET`.
    pub google: bool,
    /// `ALLOWED_EMAILS`.
    pub allowed_emails: bool,
    /// `PORTFOLIO_URL` ou `PORTFOLIO_TOKEN`.
    pub portfolio: bool,
}

/// Le pilote du portfolio (SPEC, « Module Portfolio ») : une API joignable par
/// Tailscale seulement, appelée par le serveur de dashu, jamais par le
/// navigateur.
#[derive(Clone)]
pub struct PortfolioConfig {
    /// `https://portfolio.<tailnet>.ts.net`, sans barre finale.
    pub url: String,
    /// Le jeton `dashu` du pilote. Jamais affiché ni journalisé.
    pub token: String,
    /// Délai d'une lecture (état, actualités, visites) : 5 secondes (moins
    /// dans les tests). Les actions longues ont le leur (`crate::portfolio`).
    pub timeout: std::time::Duration,
}

/// Délai d'une lecture du pilote.
pub const PORTFOLIO_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

impl PortfolioConfig {
    pub fn new(url: String, token: String) -> Self {
        Self {
            url,
            token,
            timeout: PORTFOLIO_TIMEOUT,
        }
    }
}

/// Le jeton n'apparaît jamais dans un `{:?}` (logs, messages d'erreur).
impl std::fmt::Debug for PortfolioConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PortfolioConfig")
            .field("url", &self.url)
            .field("token", &"<masqué>")
            .field("timeout", &self.timeout)
            .finish()
    }
}

/// L'API de Stripe.
pub const STRIPE_API: &str = "https://api.stripe.com";

/// La messagerie ne s'ouvre pas sans de quoi signaler et bloquer. Une faute de
/// réglage ne coupe pas le site : elle reste éteinte, et le journal le dit.
fn messagerie(env: &Env) -> bool {
    let actif = |nom: &str| env.get(nom).is_some_and(|v| v.trim() == "1");
    if !actif("MESSAGERIE_ACTIVE") {
        return false;
    }
    let ouverte = actif("SIGNALEMENT_ACTIF");
    if !ouverte {
        tracing::error!(
            "messagerie éteinte : MESSAGERIE_ACTIVE=1 demande aussi SIGNALEMENT_ACTIF=1 (signaler et bloquer)"
        );
    }
    ouverte
}

/// `MESSAGERIE_POUR_TOUS_LE` (`AAAA-MM-JJ`), le 8 janvier 2027 par défaut, et
/// jamais plus tôt : une date passée ouvrirait la messagerie à tous sans leur
/// accord. Une faute ne coupe pas le site et n'ouvre rien ; le journal le dit.
fn messagerie_pour_tous(env: &Env) -> i64 {
    let promis = NaiveDate::from_ymd_opt(2027, 1, 8).expect("date valide");
    let date = match env.get("MESSAGERIE_POUR_TOUS_LE") {
        None => promis,
        Some(brut) => match brut.trim().parse::<NaiveDate>() {
            Ok(date) if date >= promis => date,
            Ok(_) => {
                tracing::error!(
                    "MESSAGERIE_POUR_TOUS_LE trop tôt : le 8 janvier 2027, date promise aux comptes, est gardé"
                );
                promis
            }
            Err(_) => {
                tracing::error!("MESSAGERIE_POUR_TOUS_LE illisible (attendu : AAAA-MM-JJ)");
                return JAMAIS;
            }
        },
    };
    crate::time::day_start(date)
}

/// Le 1er janvier 9999 : une date qui n'arrive pas, mais qui s'affiche.
const JAMAIS: i64 = 253_370_764_800;

/// Le paiement par Stripe : la clé secrète, le secret du webhook et les six
/// identifiants de prix (`price_…`), dans l'ordre de
/// [`crate::abonnement::PALIERS`]. Les montants ne vivent que dans Stripe.
#[derive(Clone)]
pub struct StripeConfig {
    pub secret_key: String,
    pub webhook_secret: String,
    pub prix: Vec<String>,
    /// [`STRIPE_API`], sauf dans les tests (faux serveur local).
    pub api: String,
}

impl StripeConfig {
    /// Éteint (`None`) sans `STRIPE_SECRET_KEY` ou sans `PAIEMENT_ACTIF=1` :
    /// les deux sont nécessaires (« S'abonner » reste fermé jusqu'au SIREN et
    /// aux CGV). Allumé, il faut tout le reste, sinon le serveur refuse de
    /// démarrer plutôt que de vendre un palier sans prix.
    pub fn from_env(env: &Env) -> anyhow::Result<Option<Self>> {
        let get = |name: &str| {
            env.get(name)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let (Some(secret_key), Some("1")) =
            (get("STRIPE_SECRET_KEY"), get("PAIEMENT_ACTIF").as_deref())
        else {
            if get("PAIEMENT_ACTIF").as_deref() == Some("1") {
                tracing::warn!(
                    "PAIEMENT_ACTIF=1 sans STRIPE_SECRET_KEY : le paiement reste éteint"
                );
            }
            return Ok(None);
        };
        let need = |name: &str| {
            get(name).with_context(|| format!("PAIEMENT_ACTIF=1 : il faut aussi {name}"))
        };
        let prix = crate::abonnement::PALIERS
            .iter()
            .map(|p| need(p.env))
            .collect::<anyhow::Result<Vec<_>>>()?;
        Ok(Some(Self {
            secret_key,
            webhook_secret: need("STRIPE_WEBHOOK_SECRET")?,
            prix,
            api: STRIPE_API.into(),
        }))
    }
}

/// Les secrets n'apparaissent jamais dans un `{:?}`.
impl std::fmt::Debug for StripeConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StripeConfig")
            .field("secret_key", &"<masqué>")
            .field("webhook_secret", &"<masqué>")
            .field("prix", &self.prix)
            .field("api", &self.api)
            .finish()
    }
}

/// Le relais SMTP qui envoie les courriels (vérification d'inscription…).
/// STARTTLS obligatoire : le mot de passe ne part jamais en clair.
#[derive(Clone)]
pub struct SmtpConfig {
    pub host: String,
    pub port: u16,
    pub user: String,
    /// La clé SMTP du relais (pas la clé d'API). Jamais affichée ni
    /// journalisée.
    pub password: String,
    /// L'expéditeur : `Survol <ne-pas-repondre@survol.dev>`.
    pub from: String,
    /// Plafond d'envois par 24 heures glissantes, sous celui du relais.
    pub max_per_day: u32,
    /// Pauses entre les essais d'un échec temporaire (une de moins que
    /// d'essais).
    pub pauses: Vec<std::time::Duration>,
    /// Tests seulement : parle en clair, sans STARTTLS, à un faux serveur
    /// local. Jamais posé par l'environnement.
    pub sans_tls: bool,
}

/// Plafond d'envois par défaut : 250 par 24 heures (le relais gratuit en
/// accepte 300).
pub const SMTP_MAX_PER_DAY: u32 = 250;
/// Pauses par défaut : un deuxième essai après 10 minutes, un troisième après
/// une heure.
pub const SMTP_PAUSES: [std::time::Duration; 2] = [
    std::time::Duration::from_secs(600),
    std::time::Duration::from_secs(3600),
];

impl SmtpConfig {
    /// `SMTP_HOST` et ses variables : toutes, ou aucune. Les messages ne
    /// citent jamais le mot de passe.
    fn from_env(env: &Env) -> anyhow::Result<Option<Self>> {
        let Some(host) = env.get("SMTP_HOST") else {
            return Ok(None);
        };
        let need = |name: &str| {
            env.get(name)
                .map(|value| value.trim().to_string())
                .with_context(|| format!("SMTP_HOST est renseigné : il faut aussi {name}"))
        };
        let port = match env.get("SMTP_PORT") {
            None => 587,
            Some(port) => port
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|port| *port > 0)
                .context("SMTP_PORT invalide (attendu : un numéro de port, 587 par défaut)")?,
        };
        let max_per_day = match env.get("SMTP_MAX_PER_DAY") {
            None => SMTP_MAX_PER_DAY,
            Some(max) => max
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|max| *max > 0)
                .context("SMTP_MAX_PER_DAY doit être un nombre entier supérieur à 0")?,
        };
        Ok(Some(Self {
            host: host.trim().to_string(),
            port,
            user: need("SMTP_USER")?,
            password: need("SMTP_PASSWORD")?,
            from: need("SMTP_FROM")?,
            max_per_day,
            pauses: SMTP_PAUSES.to_vec(),
            sans_tls: false,
        }))
    }
}

/// Le mot de passe n'apparaît jamais dans un `{:?}` (logs, messages d'erreur).
impl std::fmt::Debug for SmtpConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmtpConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("user", &self.user)
            .field("password", &"<masqué>")
            .field("from", &self.from)
            .field("max_per_day", &self.max_per_day)
            .field("pauses", &self.pauses)
            .field("sans_tls", &self.sans_tls)
            .finish()
    }
}

/// Jeton du pilote acceptable : celui de `pilot/tokens.mjs` (base64url, 43
/// caractères), ou tout jeton de 16 à 256 caractères sans espace ni symbole
/// qui ferait sortir de l'en-tête.
pub fn valid_portfolio_token(token: &str) -> bool {
    (16..=256).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.~+/=".contains(&b))
}

/// Le service de la mémoire de Claude (SPEC, « Mémoire de Claude ») : une API
/// joignable par Tailscale seulement, appelée par le serveur de dashu, jamais
/// par le navigateur. Réglée par l'environnement seulement (pas de carte dans
/// Réglages › Instance).
#[derive(Clone)]
pub struct MemoireConfig {
    /// `https://memoire.<tailnet>.ts.net`, sans barre finale.
    pub url: String,
    /// Le jeton `dashu` du service, de portée lecture (`mem_…`). Jamais
    /// affiché ni journalisé.
    pub token: String,
    /// Le jeton de portée `service` (`MEMOIRE_TOKEN_SERVICE`) : il ouvre
    /// l'outil à chaque compte, sur sa propre mémoire. Jamais affiché.
    pub service_token: Option<String>,
    /// Délai d'un appel : 5 secondes (moins dans les tests).
    pub timeout: std::time::Duration,
}

/// Délai d'un appel au service de la mémoire.
pub const MEMOIRE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

impl MemoireConfig {
    pub fn new(url: String, token: String) -> Self {
        Self {
            url,
            token,
            service_token: None,
            timeout: MEMOIRE_TIMEOUT,
        }
    }
}

/// Le jeton n'apparaît jamais dans un `{:?}` (logs, messages d'erreur).
impl std::fmt::Debug for MemoireConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoireConfig")
            .field("url", &self.url)
            .field("token", &"<masqué>")
            .field(
                "service_token",
                &self.service_token.as_ref().map(|_| "<masqué>"),
            )
            .field("timeout", &self.timeout)
            .finish()
    }
}

/// Jeton de la mémoire acceptable : `mem_` suivi de lettres, chiffres, tirets
/// ou soulignés (le service en fabrique de 64 caractères hexadécimaux).
pub fn valid_memoire_token(token: &str) -> bool {
    token
        .strip_prefix(crate::memoire::modele::JETON_PREFIXE)
        .is_some_and(|rest| {
            (8..=256).contains(&rest.len())
                && rest
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
}

/// Adresse publique par défaut, sans `BASE_URL` ni réglage en base.
pub const DEFAULT_BASE_URL: &str = "http://localhost:3000";

/// Stockage des fichiers envoyés (v2).
#[derive(Debug, Clone)]
pub struct FilesConfig {
    /// Dossier du contenu des fichiers, par exemple `/srv/dashu/fichiers`.
    pub dir: std::path::PathBuf,
    /// Taille maximale d'un fichier, en octets.
    pub max_upload_bytes: u64,
    /// Plafond de stockage d'un compte sans plafond à lui (`FILES_QUOTA`), en
    /// octets. Un plafond personnel ne se change que par `dashu quota`.
    pub default_quota_bytes: u64,
}

/// Taille maximale d'un fichier par défaut : 2 Go.
pub const DEFAULT_MAX_UPLOAD_MB: u64 = 2048;
/// Plafond de stockage par défaut d'un compte : 2 Gio (2 × 1024³ octets).
pub const DEFAULT_QUOTA_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Plafond par défaut des comptes : `FILES_QUOTA` (« 2G », « 500M »…), ou
/// [`DEFAULT_QUOTA_BYTES`]. Aussi lu par `dashu quota`.
pub fn default_quota(env: &Env) -> anyhow::Result<u64> {
    match env.get("FILES_QUOTA") {
        None => Ok(DEFAULT_QUOTA_BYTES),
        Some(value) => crate::files::quota::parse_size(&value)
            .map_err(|error| anyhow::anyhow!("FILES_QUOTA : {error}")),
    }
}

/// L'IA de 1Life (SPEC, « 1Life — Audit ») : l'API d'Anthropic, appelée par
/// dashu lui-même (le service de conversion n'a pas de réseau).
#[derive(Clone)]
pub struct AiConfig {
    /// `ANTHROPIC_API_KEY`, tapée par Rémi sur le serveur. Jamais affichée ni
    /// journalisée. `None` : « IA non configurée ».
    pub key: Option<String>,
    /// `ANTHROPIC_BASE_URL`, sans barre finale : l'API d'Anthropic, ou le faux
    /// serveur des tests.
    pub base_url: String,
    /// `ONELIFE_AI_MODELS` : les modèles proposés, le premier par défaut.
    pub models: Vec<String>,
    /// Délai d'une génération : 5 minutes (moins dans les tests).
    pub timeout: std::time::Duration,
}

/// Adresse de l'API d'Anthropic.
pub const ANTHROPIC_BASE_URL: &str = "https://api.anthropic.com";

/// Modèles proposés sans `ONELIFE_AI_MODELS` : Haiku 5.5 par défaut, ou
/// Sonnet 5.5.
pub const DEFAULT_AI_MODELS: [&str; 2] = ["claude-haiku-5-5", "claude-sonnet-5-5"];

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            key: None,
            base_url: ANTHROPIC_BASE_URL.into(),
            models: DEFAULT_AI_MODELS.map(String::from).to_vec(),
            timeout: std::time::Duration::from_secs(300),
        }
    }
}

impl AiConfig {
    fn from_env(env: &Env) -> Self {
        let mut ai = Self {
            key: env.get("ANTHROPIC_API_KEY").map(|k| k.trim().to_string()),
            ..Self::default()
        };
        if let Some(base) = env.get("ANTHROPIC_BASE_URL") {
            ai.base_url = base.trim().trim_end_matches('/').to_string();
        }
        if let Some(models) = env.get("ONELIFE_AI_MODELS") {
            let models: Vec<String> = models
                .split(',')
                .map(|m| m.trim().to_string())
                .filter(|m| !m.is_empty())
                .collect();
            if !models.is_empty() {
                ai.models = models;
            }
        }
        ai
    }
}

/// La clé n'apparaît jamais dans un `{:?}` (logs, messages d'erreur).
impl std::fmt::Debug for AiConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiConfig")
            .field("key", &self.key.as_ref().map(|_| "<masquée>"))
            .field("base_url", &self.base_url)
            .field("models", &self.models)
            .field("timeout", &self.timeout)
            .finish()
    }
}

/// Tarif d'un modèle d'IA, en dollars par million de tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AiPrice {
    pub input: f64,
    pub output: f64,
    /// Au-delà de ce nombre de tokens d'entrée, toute la demande passe à un
    /// autre tarif (entrée, sortie) : Haiku 5.5 coûte cinq fois plus au-delà
    /// de 100 000 tokens.
    pub long: Option<(u64, f64, f64)>,
}

/// Les tarifs connus (SPEC, « 1Life — Audit »). Un modèle absent : coût
/// inconnu, affiché comme tel. Changer un tarif = changer une ligne.
pub const AI_PRICES: &[(&str, AiPrice)] = &[
    (
        "claude-haiku-5-5",
        AiPrice {
            input: 0.10,
            output: 0.50,
            long: Some((100_000, 0.50, 2.50)),
        },
    ),
    (
        "claude-sonnet-5-5",
        AiPrice {
            input: 2.0,
            output: 10.0,
            long: None,
        },
    ),
];

/// Le tarif d'un modèle, s'il est connu.
pub fn ai_price(model: &str) -> Option<AiPrice> {
    AI_PRICES.iter().find(|(m, _)| *m == model).map(|(_, p)| *p)
}

/// Quand les tarifs de `TARIFS_MEMOIRE` ont été relevés sur la page officielle
/// (https://platform.claude.com/docs/en/about-claude/pricing). Affiché sur la
/// page Historique de la mémoire.
pub const TARIFS_RELEVES_LE: &str = "12 décembre 2026";

/// Prix d'un modèle pour l'Historique de la mémoire, en dollars par million de
/// tokens, par catégorie de tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TarifMemoire {
    pub entree: f64,
    /// Cache écrit pour 5 minutes.
    pub cache_5m: f64,
    /// Cache écrit pour 1 heure.
    pub cache_1h: f64,
    pub cache_lu: f64,
    pub sortie: f64,
}

/// Les tarifs d'un modèle, reconnu par le début de son identifiant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TarifsModele {
    /// Début de l'identifiant (`claude-opus-5-5` couvre aussi
    /// `claude-opus-5-5-20260101`) ; le plus long qui correspond l'emporte.
    pub prefixe: &'static str,
    pub standard: TarifMemoire,
    /// Prompt au-delà de `usage::PALIER_LONG_SEUIL` : seul Haiku 5.5 a un
    /// autre prix ; `None` = le prix standard sur tout le contexte.
    pub long: Option<TarifMemoire>,
    /// Mode rapide ; `None` = ce modèle n'en a pas (donc sans tarif).
    pub rapide: Option<TarifMemoire>,
}

const fn t(entree: f64, cache_5m: f64, cache_1h: f64, cache_lu: f64, sortie: f64) -> TarifMemoire {
    TarifMemoire {
        entree,
        cache_5m,
        cache_1h,
        cache_lu,
        sortie,
    }
}

/// Un modèle sans palier long ni mode rapide.
const fn m(prefixe: &'static str, standard: TarifMemoire) -> TarifsModele {
    TarifsModele {
        prefixe,
        standard,
        long: None,
        rapide: None,
    }
}

const FABLE_5_1: TarifMemoire = t(10.0, 12.5, 20.0, 0.25, 50.0);
const FABLE_5: TarifMemoire = t(10.0, 12.5, 20.0, 1.0, 50.0);
const OPUS_5: TarifMemoire = t(5.0, 6.25, 10.0, 0.5, 25.0);
const OPUS_4: TarifMemoire = t(15.0, 18.75, 30.0, 1.5, 75.0);
const SONNET_4: TarifMemoire = t(3.0, 3.75, 6.0, 0.3, 15.0);
const FABLE_5_2: TarifsModele = TarifsModele {
    prefixe: "",
    standard: t(8.0, 10.0, 16.0, 0.2, 40.0),
    long: None,
    rapide: Some(t(16.0, 20.0, 32.0, 0.4, 80.0)),
};

/// Les tarifs de l'API relevés le `TARIFS_RELEVES_LE`. Un modèle absent est
/// « sans tarif » : exclu des totaux et compté à part. Mettre un tarif à jour
/// = changer une ligne et `TARIFS_RELEVES_LE`.
pub const TARIFS_MEMOIRE: &[TarifsModele] = &[
    TarifsModele {
        prefixe: "claude-fable-5-2",
        ..FABLE_5_2
    },
    TarifsModele {
        prefixe: "claude-mythos-5-2",
        ..FABLE_5_2
    },
    m("claude-fable-5-1", FABLE_5_1),
    m("claude-mythos-5-1", FABLE_5_1),
    m("claude-fable-5", FABLE_5),
    m("claude-mythos-5", FABLE_5),
    TarifsModele {
        prefixe: "claude-opus-5-5",
        standard: t(4.0, 5.0, 8.0, 0.2, 20.0),
        long: None,
        rapide: Some(t(8.0, 10.0, 16.0, 0.4, 40.0)),
    },
    TarifsModele {
        prefixe: "claude-opus-5",
        standard: OPUS_5,
        long: None,
        rapide: Some(t(10.0, 12.5, 20.0, 1.0, 50.0)),
    },
    m("claude-opus-4-8", OPUS_5),
    m("claude-opus-4-7", OPUS_5),
    m("claude-opus-4-6", OPUS_5),
    m("claude-opus-4-5", OPUS_5),
    m("claude-opus-4-1", OPUS_4),
    m("claude-opus-4", OPUS_4),
    m("claude-sonnet-5-5", t(2.0, 2.5, 4.0, 0.1, 10.0)),
    m("claude-sonnet-5", t(2.0, 2.5, 4.0, 0.2, 10.0)),
    m("claude-sonnet-4-6", SONNET_4),
    m("claude-sonnet-4-5", SONNET_4),
    m("claude-sonnet-4", SONNET_4),
    TarifsModele {
        prefixe: "claude-haiku-5-5",
        standard: t(0.1, 0.125, 0.2, 0.01, 0.5),
        long: Some(t(0.5, 0.625, 1.0, 0.05, 2.5)),
        rapide: None,
    },
    m("claude-haiku-4-5", t(1.0, 1.25, 2.0, 0.1, 5.0)),
];

/// Accès à l'API JSON (`/api/v1`) par un programme, par exemple un assistant.
#[derive(Clone)]
pub struct ApiConfig {
    /// Jeton attendu dans l'en-tête `Authorization: Bearer …`.
    pub token: String,
    /// Compte au nom duquel agit l'API (doit figurer dans `ALLOWED_EMAILS`).
    pub user_email: String,
}

/// Le jeton n'apparaît jamais dans un `{:?}` (logs, messages d'erreur).
impl std::fmt::Debug for ApiConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiConfig")
            .field("token", &"<masqué>")
            .field("user_email", &self.user_email)
            .finish()
    }
}

/// L'autorité de Microsoft Entra ID. Jamais lue dans l'environnement : seuls
/// les tests la font pointer vers un faux émetteur local.
pub const MICROSOFT_AUTORITE: &str = "https://login.microsoftonline.com";
/// Microsoft Graph (photo du profil). Comme l'autorité : jamais lu dans
/// l'environnement.
pub const MICROSOFT_GRAPH: &str = "https://graph.microsoft.com";

/// L'application « Survol » inscrite dans le locataire de Rémi
/// (multi-locataire). Les adresses de retour se déduisent de `BASE_URL`.
#[derive(Clone)]
pub struct MicrosoftConfig {
    pub client_id: String,
    pub client_secret: String,
    /// [`MICROSOFT_AUTORITE`], sauf dans les tests.
    pub authority: String,
    /// [`MICROSOFT_GRAPH`], sauf dans les tests.
    pub graph: String,
}

/// Le secret n'apparaît jamais dans un `{:?}`.
impl std::fmt::Debug for MicrosoftConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MicrosoftConfig")
            .field("client_id", &self.client_id)
            .field("client_secret", &"<masqué>")
            .field("authority", &self.authority)
            .field("graph", &self.graph)
            .finish()
    }
}

impl MicrosoftConfig {
    /// Les deux variables, non vides ; sinon `None` (pas de bouton, rien ne
    /// casse).
    fn from_env(env: &Env) -> Option<Self> {
        let get = |name| {
            env.get(name)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        match (get("MICROSOFT_CLIENT_ID"), get("MICROSOFT_CLIENT_SECRET")) {
            (Some(client_id), Some(client_secret)) => Some(Self {
                client_id,
                client_secret,
                authority: MICROSOFT_AUTORITE.into(),
                graph: MICROSOFT_GRAPH.into(),
            }),
            (None, None) => None,
            _ => {
                tracing::warn!(
                    "MICROSOFT_CLIENT_ID et MICROSOFT_CLIENT_SECRET vont ensemble : connexion Microsoft désactivée"
                );
                None
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct GoogleConfig {
    pub client_id: String,
    pub client_secret: String,
    /// Adresses de Google pour l'agenda (src/calendar/google.rs). Les vraies
    /// par défaut ; les tests les font pointer vers un faux Google local.
    pub endpoints: GoogleEndpoints,
}

/// Adresses des services de Google utilisés pour l'agenda.
#[derive(Debug, Clone)]
pub struct GoogleEndpoints {
    /// Page de consentement (OAuth 2.0).
    pub auth: String,
    /// Échange du code, et renouvellement du jeton d'accès.
    pub token: String,
    /// Retrait de la permission.
    pub revoke: String,
    /// Adresse e-mail du compte (OpenID Connect « userinfo »).
    pub userinfo: String,
    /// API Google Agenda (v3), sans la barre finale.
    pub calendar: String,
}

impl Default for GoogleEndpoints {
    fn default() -> Self {
        Self {
            auth: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
            revoke: "https://oauth2.googleapis.com/revoke".into(),
            userinfo: "https://openidconnect.googleapis.com/v1/userinfo".into(),
            calendar: "https://www.googleapis.com/calendar/v3".into(),
        }
    }
}

impl GoogleEndpoints {
    /// Toutes les adresses sous une même racine (faux Google des tests).
    pub fn at(base: &str) -> Self {
        let base = base.trim_end_matches('/');
        Self {
            auth: format!("{base}/auth"),
            token: format!("{base}/token"),
            revoke: format!("{base}/revoke"),
            userinfo: format!("{base}/userinfo"),
            calendar: format!("{base}/calendar/v3"),
        }
    }
}

impl Config {
    /// Ouvre la base (migrations comprises) et lit la configuration :
    /// l'environnement, puis les réglages rangés en base.
    pub async fn load(env: &Env) -> anyhow::Result<(Self, SqlitePool)> {
        let database_url = env
            .get("DATABASE_URL")
            .unwrap_or_else(|| "sqlite://dashu.db".into());
        let mut db = crate::db::connect(&database_url)
            .await
            .context("ouverture de la base SQLite")?;
        let session_secret = match env.get("SESSION_SECRET") {
            Some(secret) => secret,
            None => secret_file(&database_url)?,
        };
        let options = SqliteConnectOptions::from_str(&database_url)
            .with_context(|| format!("DATABASE_URL invalide : {database_url}"))?;
        let cle = crate::notes::cle::chemin(env.get("NOTES_KEY_FILE"), options.get_filename());
        crate::notes::cle::installer(crate::notes::cle::charger(&cle, &db).await?)?;
        let notes = crate::notes::cle::chiffrer_existantes(&db).await?;
        crate::calendar::liens::chiffrer_existants(&db).await?;
        if crate::notes::cle::clair_a_effacer(&db).await? || notes > 0 {
            // VACUUM seul sur la base, puis un pool neuf (voir effacer_le_clair).
            db.close().await;
            crate::notes::cle::effacer_le_clair(&database_url).await;
            db = crate::db::connect(&database_url)
                .await
                .context("ouverture de la base SQLite")?;
        }
        let stored = crate::instance::load(&db, &session_secret).await?;
        let config = Self::build(env, database_url, session_secret, stored)?;
        if config.stripe.is_some() {
            let n = crate::abonnement::octroi_premier_allumage(&db).await?;
            if n > 0 {
                tracing::info!(
                    n,
                    "paiement allumé : connecteur gardé par les comptes d'avant"
                );
            }
        }
        Ok((config, db))
    }

    fn build(
        env: &Env,
        database_url: String,
        session_secret: String,
        stored: crate::instance::Stored,
    ) -> anyhow::Result<Self> {
        if session_secret.len() < 64 {
            bail!(
                "SESSION_SECRET doit faire au moins 64 caractères (génère-le avec : openssl rand -hex 32)"
            );
        }

        let from_env = FromEnv {
            base_url: env.get("BASE_URL").is_some(),
            google: env.get("GOOGLE_CLIENT_ID").is_some()
                || env.get("GOOGLE_CLIENT_SECRET").is_some(),
            allowed_emails: env.get("ALLOWED_EMAILS").is_some(),
            portfolio: env.get("PORTFOLIO_URL").is_some() || env.get("PORTFOLIO_TOKEN").is_some(),
        };

        let base_url = env
            .get("BASE_URL")
            .or(stored.base_url)
            .unwrap_or_else(|| DEFAULT_BASE_URL.into())
            .trim_end_matches('/')
            .to_string();

        let allowed_emails: Vec<String> = if from_env.allowed_emails {
            env.get("ALLOWED_EMAILS")
                .unwrap_or_default()
                .split(',')
                .map(|e| e.trim().to_lowercase())
                .filter(|e| !e.is_empty())
                .collect()
        } else {
            stored.allowed_emails
        };

        let google = if from_env.google {
            match (env.get("GOOGLE_CLIENT_ID"), env.get("GOOGLE_CLIENT_SECRET")) {
                (Some(client_id), Some(client_secret)) => Some((client_id, client_secret)),
                _ => None,
            }
        } else {
            stored.google
        }
        .map(|(client_id, client_secret)| GoogleConfig {
            client_id,
            client_secret,
            endpoints: GoogleEndpoints::default(),
        });

        // Le pilote du portfolio : les deux variables, ou le réglage en base.
        let portfolio = if from_env.portfolio {
            match (env.get("PORTFOLIO_URL"), env.get("PORTFOLIO_TOKEN")) {
                (Some(url), Some(token)) => {
                    let url = crate::instance::normalize_base_url(&url).context(
                        "PORTFOLIO_URL invalide (attendu : https://portfolio.<tailnet>.ts.net, sans chemin)",
                    )?;
                    let token = token.trim().to_string();
                    if !valid_portfolio_token(&token) {
                        bail!(
                            "PORTFOLIO_TOKEN invalide : le jeton « dashu » créé par pilot/tokens.mjs"
                        );
                    }
                    Some((url, token))
                }
                _ => bail!("PORTFOLIO_URL et PORTFOLIO_TOKEN vont ensemble : il manque l'un des deux"),
            }
        } else {
            stored.portfolio
        }
        .map(|(url, token)| PortfolioConfig::new(url, token));

        // La mémoire de Claude : les deux variables, ou aucune. Les messages ne
        // citent jamais la valeur du jeton.
        let memoire = match (env.get("MEMOIRE_URL"), env.get("MEMOIRE_TOKEN")) {
            (None, None) => None,
            (Some(url), Some(token)) => {
                let url = crate::instance::normalize_base_url(&url).context(
                    "MEMOIRE_URL invalide (attendu : https://memoire.<tailnet>.ts.net, sans chemin)",
                )?;
                let token = token.trim().to_string();
                if !valid_memoire_token(&token) {
                    bail!(
                        "MEMOIRE_TOKEN invalide : le jeton « dashu » créé par `memoire-jeton creer dashu lecture` (il commence par mem_)"
                    );
                }
                let mut memoire = MemoireConfig::new(url, token);
                if let Some(service) = env.get("MEMOIRE_TOKEN_SERVICE") {
                    let service = service.trim().to_string();
                    if !valid_memoire_token(&service) {
                        bail!(
                            "MEMOIRE_TOKEN_SERVICE invalide : un jeton de portée service (il commence par mem_)"
                        );
                    }
                    memoire.service_token = Some(service);
                }
                Some(memoire)
            }
            _ => bail!("MEMOIRE_URL et MEMOIRE_TOKEN vont ensemble : il manque l'un des deux"),
        };
        if memoire.is_none() && env.get("MEMOIRE_TOKEN_SERVICE").is_some() {
            bail!("MEMOIRE_TOKEN_SERVICE demande MEMOIRE_URL et MEMOIRE_TOKEN");
        }

        let api = match env.get("API_TOKEN") {
            None => None,
            Some(token) => {
                let token = token.trim().to_string();
                if token.len() < 32 {
                    bail!(
                        "API_TOKEN doit faire au moins 32 caractères (génère-le avec : openssl rand -hex 32)"
                    );
                }
                let user_email = env
                    .require("API_USER_EMAIL")
                    .context("API_TOKEN est renseigné : il faut aussi API_USER_EMAIL")?
                    .trim()
                    .to_lowercase();
                if !allowed_emails.contains(&user_email) {
                    bail!(
                        "API_USER_EMAIL ({user_email}) doit être une adresse autorisée (ALLOWED_EMAILS)"
                    );
                }
                Some(ApiConfig { token, user_email })
            }
        };

        let files = match env.get("FILES_DIR") {
            None => None,
            Some(dir) => {
                let max_mb = match env.get("MAX_UPLOAD_MB") {
                    None => DEFAULT_MAX_UPLOAD_MB,
                    Some(value) => value
                        .trim()
                        .parse::<u64>()
                        .ok()
                        .filter(|mb| *mb > 0)
                        .context("MAX_UPLOAD_MB doit être un nombre entier de Mo, supérieur à 0")?,
                };
                Some(FilesConfig {
                    dir: dir.trim().into(),
                    max_upload_bytes: max_mb * 1024 * 1024,
                    default_quota_bytes: default_quota(env)?,
                })
            }
        };

        Ok(Self {
            database_url,
            base_url,
            bind_addr: env
                .get("BIND_ADDR")
                .unwrap_or_else(|| "0.0.0.0:3000".into())
                .parse()
                .context("BIND_ADDR invalide (attendu : adresse:port)")?,
            allowed_emails,
            session_secret,
            google,
            microsoft: MicrosoftConfig::from_env(env),
            log_json: env.get("LOG_FORMAT").as_deref() == Some("json"),
            api,
            // Sans fichiers, rien à compresser.
            work_dir: files
                .as_ref()
                .and(env.get("WORK_DIR"))
                .map(|dir| dir.trim().into()),
            reunion_dir: env
                .get("REUNION_DIR")
                .map_or_else(|| "/opt/dashu/reunion".into(), |dir| dir.trim().into()),
            downloader_email: env
                .get("DOWNLOADER_EMAIL")
                .map(|email| email.trim().to_lowercase())
                .filter(|email| !email.is_empty()),
            ai: AiConfig::from_env(env),
            portfolio,
            smtp: SmtpConfig::from_env(env)?,
            stripe: StripeConfig::from_env(env)?,
            messagerie: messagerie(env),
            messagerie_pour_tous: messagerie_pour_tous(env),
            changements: crate::calendar::changements::AFFICHER_CHANGEMENTS,
            signalement: env
                .get("SIGNALEMENT_ACTIF")
                .is_some_and(|v| v.trim() == "1"),
            memoire,
            files,
            // Un interrupteur de secours : une valeur mal tapée ferme aussi.
            app_ios: env.get("APP_IOS").is_none_or(|v| v.trim() == "on"),
            from_env,
        })
    }

    pub fn is_allowed(&self, email: &str) -> bool {
        let email = email.trim().to_lowercase();
        self.allowed_emails.contains(&email)
    }

    /// Vrai en production : le cookie de session reçoit alors l'attribut `Secure`.
    pub fn is_https(&self) -> bool {
        self.base_url.starts_with("https://")
    }
}

/// Secret de session gardé dans un fichier `secret` à côté de la base, créé
/// au premier démarrage quand `SESSION_SECRET` n'est pas donné (image Docker,
/// installation par l'assistant). Lisible par dashu seul ; dashu-backup le
/// sauvegarde avec la base. Le perdre déconnecte tout le monde et rend
/// illisibles les jetons de Google Agenda et le secret Google rangé en base.
fn secret_file(database_url: &str) -> anyhow::Result<String> {
    let options = SqliteConnectOptions::from_str(database_url)
        .with_context(|| format!("DATABASE_URL invalide : {database_url}"))?;
    let path: PathBuf = match options.get_filename().parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join("secret"),
        _ => PathBuf::from("secret"),
    };
    let read = |path: &PathBuf| -> anyhow::Result<String> {
        let secret = std::fs::read_to_string(path)
            .with_context(|| format!("lecture de {}", path.display()))?
            .trim()
            .to_string();
        if secret.len() < 64 {
            bail!(
                "{} : secret trop court (64 caractères au moins)",
                path.display()
            );
        }
        Ok(secret)
    };
    if path.exists() {
        return read(&path);
    }

    let secret = crate::web::csrf::random_token();
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o600);
    }
    match open.open(&path) {
        Ok(mut file) => {
            use std::io::Write;
            writeln!(file, "{secret}")
                .and_then(|()| file.sync_all())
                .with_context(|| format!("écriture de {}", path.display()))?;
            tracing::info!(fichier = %path.display(), "secret de session créé");
            Ok(secret)
        }
        // Créé entre-temps par un autre processus : c'est le sien qui compte.
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => read(&path),
        Err(e) => Err(e).with_context(|| format!("création de {}", path.display())),
    }
}

/// Variables d'environnement, complétées par le fichier `.env` s'il existe.
pub struct Env {
    dotenv: HashMap<String, String>,
    /// Faux pour les tests : seules les paires données comptent.
    real: bool,
}

impl Env {
    /// Les variables du processus, complétées par `.env`.
    pub fn load() -> Self {
        let mut dotenv = HashMap::new();
        if let Ok(text) = std::fs::read_to_string(".env") {
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((key, value)) = line.split_once('=') {
                    let value = value.trim().trim_matches('"').trim_matches('\'');
                    dotenv.insert(key.trim().to_string(), value.to_string());
                }
            }
        }
        Self { dotenv, real: true }
    }

    /// Seulement ces variables (tests).
    pub fn from_pairs<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let dotenv = pairs
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Self {
            dotenv,
            real: false,
        }
    }

    /// Valeur non vide de la variable, ou `None`.
    pub fn get(&self, key: &str) -> Option<String> {
        self.real
            .then(|| std::env::var(key).ok())
            .flatten()
            .or_else(|| self.dotenv.get(key).cloned())
            .filter(|v| !v.trim().is_empty())
    }

    fn require(&self, key: &str) -> anyhow::Result<String> {
        self.get(key).with_context(|| {
            format!("variable d'environnement {key} manquante (voir .env.example)")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_messagerie_ne_s_ouvre_a_tous_qu_a_la_date_promise() {
        let promis = crate::time::day_start(NaiveDate::from_ymd_opt(2027, 1, 8).unwrap());
        let plus_tard = crate::time::day_start(NaiveDate::from_ymd_opt(2027, 2, 1).unwrap());
        for (brut, attendu) in [
            ("", promis),
            ("2027-01-08", promis),
            ("2027-01-07", promis),
            ("2020-01-01", promis),
            ("2027-02-01", plus_tard),
            ("08/01/2027", JAMAIS),
        ] {
            let env = Env::from_pairs([("MESSAGERIE_POUR_TOUS_LE", brut)]);
            assert_eq!(messagerie_pour_tous(&env), attendu, "{brut:?}");
        }
    }

    #[test]
    fn pas_de_messagerie_sans_le_signalement() {
        for (messages, signaler, ouverte) in [
            ("1", "1", true),
            ("1", "", false),
            ("", "1", false),
            ("", "", false),
            ("oui", "1", false),
        ] {
            let env = Env::from_pairs([
                ("MESSAGERIE_ACTIVE", messages),
                ("SIGNALEMENT_ACTIF", signaler),
            ]);
            assert_eq!(messagerie(&env), ouverte, "{messages:?} {signaler:?}");
        }
    }
}
