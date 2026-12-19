//! Réglages de l'instance rangés en base (SPEC, « Installation simple »,
//! étapes 4 et 5) : adresse publique, connexion Google, adresses autorisées.
//!
//! Ils servent quand l'environnement ne les donne pas : `BASE_URL`,
//! `GOOGLE_CLIENT_ID` et `GOOGLE_CLIENT_SECRET`, `ALLOWED_EMAILS` gardent la
//! priorité (voir `config::Config::load`). Ils sont lus au démarrage : après
//! un changement, dashu se relance (`crate::restart`). Seule exception : la
//! liste des adresses autorisées, relue à chaque connexion (`AppState::is_allowed`).

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use sqlx::{SqliteConnection, SqliteExecutor, SqlitePool};

use crate::calendar::google::{open_with, seal_with};

pub const BASE_URL: &str = "base_url";
pub const GOOGLE_CLIENT_ID: &str = "google_client_id";
/// Chiffré avec la clé tirée du secret de session, en base64.
pub const GOOGLE_CLIENT_SECRET: &str = "google_client_secret";
/// Adresse du pilote du portfolio (SPEC, « Module Portfolio »).
pub const PORTFOLIO_URL: &str = "portfolio_url";
/// Jeton `dashu` du pilote, chiffré comme le secret Google, en base64.
pub const PORTFOLIO_TOKEN: &str = "portfolio_token";

/// Ce que la base sait de l'instance.
#[derive(Default, Clone)]
pub struct Stored {
    pub base_url: Option<String>,
    /// Identifiant et secret (en clair) du client Google.
    pub google: Option<(String, String)>,
    /// En minuscules.
    pub allowed_emails: Vec<String>,
    /// Adresse et jeton (en clair) du pilote du portfolio.
    pub portfolio: Option<(String, String)>,
}

/// Pas de jeton dans un `{:?}`.
impl std::fmt::Debug for Stored {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stored")
            .field("base_url", &self.base_url)
            .field("google", &self.google.as_ref().map(|(id, _)| id))
            .field("allowed_emails", &self.allowed_emails)
            .field("portfolio", &self.portfolio.as_ref().map(|(url, _)| url))
            .finish()
    }
}

/// Lit les réglages de l'instance. S'il y a des comptes mais pas
/// d'administrateur (base d'avant cette étape, compte créé par
/// `dashu set-password`), le plus ancien le devient.
pub async fn load(db: &SqlitePool, session_secret: &str) -> anyhow::Result<Stored> {
    ensure_admin(db).await?;

    let mut stored = Stored::default();
    let (mut client_id, mut sealed) = (None, None);
    let (mut portfolio_url, mut portfolio_sealed) = (None, None);
    let rows = sqlx::query!(r#"SELECT key AS "key!", value FROM instance_settings"#)
        .fetch_all(db)
        .await?;
    for row in rows {
        match row.key.as_str() {
            BASE_URL => stored.base_url = Some(row.value),
            GOOGLE_CLIENT_ID => client_id = Some(row.value),
            GOOGLE_CLIENT_SECRET => sealed = Some(row.value),
            PORTFOLIO_URL => portfolio_url = Some(row.value),
            PORTFOLIO_TOKEN => portfolio_sealed = Some(row.value),
            _ => {}
        }
    }
    if let (Some(client_id), Some(sealed)) = (client_id, sealed) {
        let secret = STANDARD
            .decode(sealed)
            .ok()
            .and_then(|bytes| open_with(session_secret, &bytes));
        match secret {
            Some(secret) => stored.google = Some((client_id, secret)),
            None => tracing::warn!(
                "secret Google illisible (le secret de session a changé ?) : connexion Google désactivée, à régler de nouveau dans Réglages › Instance"
            ),
        }
    }

    if let (Some(url), Some(sealed)) = (portfolio_url, portfolio_sealed) {
        match open_sealed(session_secret, &sealed) {
            Some(token) => stored.portfolio = Some((url, token)),
            None => tracing::warn!(
                "jeton du portfolio illisible (le secret de session a changé ?) : module Portfolio désactivé, à régler de nouveau dans Réglages › Instance"
            ),
        }
    }

    stored.allowed_emails = sqlx::query_scalar!(
        r#"SELECT email AS "email!" FROM allowed_emails ORDER BY added_at, email"#
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|email| email.to_lowercase())
    .collect();
    Ok(stored)
}

/// Le plus ancien compte sans organisation devient administrateur s'il n'y
/// en a aucun. Jamais un compte d'école : il verrait toutes les écoles (et
/// la base le refuse, déclencheur `users_roles_upd` de 0052).
pub async fn ensure_admin(db: impl SqliteExecutor<'_>) -> anyhow::Result<()> {
    sqlx::query!(
        "UPDATE users SET is_admin = 1
         WHERE id = (SELECT MIN(id) FROM users WHERE organisation_id IS NULL)
           AND NOT EXISTS (SELECT 1 FROM users WHERE is_admin = 1)"
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Vrai s'il existe au moins un compte.
pub async fn has_users(db: impl SqliteExecutor<'_>) -> sqlx::Result<bool> {
    sqlx::query_scalar!(r#"SELECT EXISTS (SELECT 1 FROM users) AS "any!: bool""#)
        .fetch_one(db)
        .await
}

/// Enregistre (ou remplace) un réglage.
pub async fn set(db: impl SqliteExecutor<'_>, key: &str, value: &str) -> sqlx::Result<()> {
    let now = crate::time::now();
    sqlx::query!(
        "INSERT INTO instance_settings (key, value, updated_at) VALUES (?, ?, ?)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        key,
        value,
        now
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Retire un réglage : la valeur par défaut revient.
pub async fn remove(db: impl SqliteExecutor<'_>, key: &str) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM instance_settings WHERE key = ?", key)
        .execute(db)
        .await?;
    Ok(())
}

/// Enregistre le client Google ; son secret est chiffré avec la clé tirée du
/// secret de session : une copie de la base ne suffit pas à le lire.
pub async fn set_google(
    db: &mut SqliteConnection,
    session_secret: &str,
    client_id: &str,
    client_secret: &str,
) -> sqlx::Result<()> {
    let sealed = STANDARD.encode(seal_with(session_secret, client_secret));
    set(&mut *db, GOOGLE_CLIENT_ID, client_id).await?;
    set(&mut *db, GOOGLE_CLIENT_SECRET, &sealed).await
}

/// Un secret rangé en base (base64 du secret chiffré), en clair ; `None`
/// s'il ne se déchiffre pas.
fn open_sealed(session_secret: &str, sealed: &str) -> Option<String> {
    STANDARD
        .decode(sealed)
        .ok()
        .and_then(|bytes| open_with(session_secret, &bytes))
}

/// Enregistre l'adresse du pilote du portfolio et, s'il est donné, son jeton
/// (chiffré comme le secret Google). Sans jeton, celui d'avant reste.
pub async fn set_portfolio(
    db: &mut SqliteConnection,
    session_secret: &str,
    url: &str,
    token: Option<&str>,
) -> sqlx::Result<()> {
    set(&mut *db, PORTFOLIO_URL, url).await?;
    if let Some(token) = token {
        let sealed = STANDARD.encode(seal_with(session_secret, token));
        set(&mut *db, PORTFOLIO_TOKEN, &sealed).await?;
    }
    Ok(())
}

/// Retire le pilote du portfolio : le module disparaît.
pub async fn remove_portfolio(db: &mut SqliteConnection) -> sqlx::Result<()> {
    remove(&mut *db, PORTFOLIO_URL).await?;
    remove(&mut *db, PORTFOLIO_TOKEN).await
}

/// Retire le client Google : plus de connexion avec Google.
pub async fn remove_google(db: &mut SqliteConnection) -> sqlx::Result<()> {
    remove(&mut *db, GOOGLE_CLIENT_ID).await?;
    remove(&mut *db, GOOGLE_CLIENT_SECRET).await
}

/// Autorise une adresse (sans effet si elle l'est déjà).
pub async fn allow(
    db: impl SqliteExecutor<'_>,
    email: &str,
    added_by: Option<i64>,
) -> sqlx::Result<()> {
    let email = email.trim().to_lowercase();
    let now = crate::time::now();
    sqlx::query!(
        "INSERT INTO allowed_emails (email, added_at, added_by) VALUES (?, ?, ?)
         ON CONFLICT (email) DO NOTHING",
        email,
        now,
        added_by
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Remplace toute la liste des adresses autorisées de la base par celle-ci,
/// en une transaction : tout ou rien. Refusé s'il existe un compte
/// d'organisation : la liste du fichier couperait l'accès de toute l'école.
pub async fn replace_allowed_emails(db: &SqlitePool, emails: &[String]) -> anyhow::Result<()> {
    let mut tx = db.begin().await?;
    let organisations = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM users WHERE organisation_id IS NOT NULL) AS "any!: bool""#
    )
    .fetch_one(&mut *tx)
    .await?;
    if organisations {
        anyhow::bail!(
            "il existe des comptes d'organisation (école) : remplacer la liste des adresses couperait leur accès ; gère les adresses dans Réglages › Instance"
        );
    }
    sqlx::query!("DELETE FROM allowed_emails")
        .execute(&mut *tx)
        .await?;
    for email in emails {
        allow(&mut *tx, email, None).await?;
    }
    Ok(tx.commit().await?)
}

/// `dashu allowed-emails from-env`, lancée par `dashu-compte basculer` :
/// recopie dans la base la liste de `ALLOWED_EMAILS`, telle que dashu la lit
/// (minuscules, espaces retirés). Le script retire ensuite la variable de
/// `dashu.env` : la liste se gère alors dans Réglages › Instance. La liste
/// de la base est remplacée, pas complétée : une adresse retirée du fichier
/// ne doit pas revenir. Rend les adresses recopiées.
pub async fn import_from_env(env: &crate::config::Env) -> anyhow::Result<Vec<String>> {
    let (config, db) = crate::config::Config::load(env).await?;
    let result = async {
        if !config.from_env.allowed_emails {
            anyhow::bail!(
                "ALLOWED_EMAILS n'est pas posée : les adresses autorisées sont déjà dans la base (Réglages › Instance)"
            );
        }
        if config.allowed_emails.is_empty() {
            anyhow::bail!("ALLOWED_EMAILS est vide : rien à recopier");
        }
        replace_allowed_emails(&db, &config.allowed_emails).await?;
        Ok(config.allowed_emails.clone())
    }
    .await;
    db.close().await;
    result
}

/// Retire une adresse autorisée. Les données du compte restent.
pub async fn disallow(db: impl SqliteExecutor<'_>, email: &str) -> sqlx::Result<()> {
    let email = email.trim().to_lowercase();
    sqlx::query!("DELETE FROM allowed_emails WHERE email = ?", email)
        .execute(db)
        .await?;
    Ok(())
}

/// Une adresse simple : quelque chose, une arobase, un domaine avec un point,
/// sans espace ni caractère de contrôle.
pub fn valid_email(email: &str) -> bool {
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    email.len() <= 254
        && !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains('@')
        && email.chars().all(|c| c.is_ascii_graphic())
}

/// Adresse publique saisie : `http(s)://hôte[:port]`, sans chemin. Rend sa
/// forme canonique (sans barre finale), ou `None` si elle ne convient pas.
pub fn normalize_base_url(input: &str) -> Option<String> {
    let url = reqwest::Url::parse(input.trim()).ok()?;
    let ok = matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|h| !h.is_empty())
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none();
    ok.then(|| url.origin().ascii_serialization())
}
