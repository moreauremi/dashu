//! Abonnement payant par Stripe (décision de Rémi du 20 déc. 2026) : Checkout
//! hébergé, portail client et webhook signé. Aucune donnée de carte ici.
//!
//! * Éteint sans `STRIPE_SECRET_KEY` ou sans `PAIEMENT_ACTIF=1`
//!   (`config::StripeConfig`) : pas de bouton, le webhook répond 404.
//! * Niveaux ([`Niveau`]) : Basic (2 Go), Premium (5 Go, connecteur et API),
//!   Ultra (10 Go, plus Mémoire et modules en avant-première), Premium et
//!   Ultra au mois ou à l'année. Les prix ne vivent que dans Stripe ; le code
//!   ne connaît que leurs identifiants (`STRIPE_PRIX_*`). Les droits ne
//!   valent que paiement allumé ([`api_permise`], `registry::granted`).
//! * Un abonnement actif lève la lecture seule de fin d'essai (`essai::fin`) et
//!   pose le quota du palier. Fini, le compte revient à son état d'avant :
//!   quota par défaut (2 Go), lecture seule seulement pour un compte invité
//!   dont l'essai est fini. Rien n'est jamais supprimé. Paiement éteint,
//!   aucun compte n'est en lecture seule (`essai::termine`).
//! * Supprimer un compte arrête d'abord son abonnement chez Stripe
//!   ([`arreter_avant_suppression`]). Stripe ne connaît le compte que par un
//!   jeton aléatoire (`abonnement_demandes.jeton`), jamais par son numéro.
//! * Un compte n'a qu'une page de paiement ouverte ([`fermer_pages`]) et qu'un
//!   abonnement : un second, s'il apparaît, est remboursé et arrêté
//!   ([`sans_doublon`]).
//! * Comptes d'école : rien, sauf si l'école a les options Premium
//!   (`organisations.options_premium`, avenant signé). Alors les modules
//!   réservés (Mémoire, connecteur et API ; jamais 1Life) sont montrés grisés,
//!   « Premium : bientôt disponible », **sans achat** : `payer` les refuse
//!   tant que l'API et le connecteur ne sont pas restreints à l'espace
//!   personnel (exigence d'Antoine, revue de Nicolas, 20 déc.).

use std::collections::BTreeSet;

use askama::Template;
use axum::Form;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use sqlx::{SqliteConnection, SqliteExecutor, SqlitePool};

use crate::AppState;
use crate::auth::session::Ctx;
use crate::config::StripeConfig;
use crate::time;
use crate::web::{AppError, AppResult, see_other};

/// Le niveau d'un compte (décision de Rémi du 20 déc. 2026). Basic : comptes
/// d'école, en essai ou sans abonnement. Premium et Ultra : abonnés.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Niveau {
    Basic,
    Premium,
    Ultra,
}

impl Niveau {
    pub fn code(self) -> &'static str {
        match self {
            Self::Basic => "basic",
            Self::Premium => "premium",
            Self::Ultra => "ultra",
        }
    }

    pub fn nom(self) -> &'static str {
        match self {
            Self::Basic => "Basic",
            Self::Premium => "Premium",
            Self::Ultra => "Ultra",
        }
    }

    fn du_code(code: &str) -> Self {
        match code {
            "premium" => Self::Premium,
            "ultra" => Self::Ultra,
            _ => Self::Basic,
        }
    }

    /// Stockage : 2 Go (le défaut du serveur), 5 Go, 10 Go.
    pub fn go(self) -> i64 {
        match self {
            Self::Basic => 2,
            Self::Premium => 5,
            Self::Ultra => 10,
        }
    }

    /// Connecteur Claude et API : Premium et Ultra.
    pub fn api(self) -> bool {
        self >= Self::Premium
    }

    /// Mémoire et modules en avant-première : Ultra.
    pub fn ultra(self) -> bool {
        self == Self::Ultra
    }
}

/// Un palier payant : son code (formulaire), son niveau, sa période, la
/// variable qui donne son prix Stripe.
pub struct Palier {
    pub code: &'static str,
    pub niveau: Niveau,
    pub annuel: bool,
    pub env: &'static str,
}

impl Palier {
    pub fn label(&self) -> String {
        format!(
            "{}, {}",
            self.niveau.nom(),
            if self.annuel {
                "à l'année"
            } else {
                "au mois"
            }
        )
    }

    fn octets(&self) -> i64 {
        self.niveau.go() * 1024 * 1024 * 1024
    }
}

/// Les quatre paliers, dans l'ordre de `StripeConfig::prix`. Les prix
/// (Premium 4 €/mois ou 36 €/an, Ultra 8 €/mois ou 72 €/an) ne vivent que
/// dans Stripe.
pub const PALIERS: [Palier; 4] = [
    Palier {
        code: "premium-mois",
        niveau: Niveau::Premium,
        annuel: false,
        env: "STRIPE_PRIX_PREMIUM_MOIS",
    },
    Palier {
        code: "premium-an",
        niveau: Niveau::Premium,
        annuel: true,
        env: "STRIPE_PRIX_PREMIUM_AN",
    },
    Palier {
        code: "ultra-mois",
        niveau: Niveau::Ultra,
        annuel: false,
        env: "STRIPE_PRIX_ULTRA_MOIS",
    },
    Palier {
        code: "ultra-an",
        niveau: Niveau::Ultra,
        annuel: true,
        env: "STRIPE_PRIX_ULTRA_AN",
    },
];

/// Le niveau du compte : celui de son abonnement actif, sinon Basic.
pub async fn niveau(db: impl SqliteExecutor<'_>, user: i64) -> sqlx::Result<Niveau> {
    let code: Option<String> = sqlx::query_scalar(
        "SELECT niveau FROM abonnements
          WHERE compte_id = ? AND statut IN ('active', 'trialing', 'past_due')",
    )
    .bind(user)
    .fetch_optional(db)
    .await?
    .flatten();
    Ok(code.as_deref().map_or(Niveau::Basic, Niveau::du_code))
}

/// Clé de `instance_settings` : l'octroi des comptes d'avant est fait.
const OCTROI_FAIT: &str = "paiement_api_octroye";

/// Au premier démarrage paiement allumé (une seule fois, mémorisé) : les
/// comptes personnels existants sans essai gardent le connecteur et l'API
/// (`dashu tools grant <email> api`). Les comptes créés ensuite sont Basic
/// tant qu'ils ne sont pas abonnés. Rend le nombre de comptes autorisés.
pub async fn octroi_premier_allumage(db: &SqlitePool) -> sqlx::Result<u64> {
    let now = time::now();
    let mut tx = db.begin().await?;
    let premier = sqlx::query(
        "INSERT OR IGNORE INTO instance_settings (key, value, updated_at) VALUES (?, '1', ?)",
    )
    .bind(OCTROI_FAIT)
    .bind(now)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    if !premier {
        return Ok(0);
    }
    let n = sqlx::query(
        "INSERT OR IGNORE INTO tool_grants (user_id, tool, granted_at)
         SELECT id, 'api', ? FROM users WHERE organisation_id IS NULL AND essai_jusqu_au IS NULL",
    )
    .bind(now)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    Ok(n)
}

/// Clé de `instance_settings` : les 30 jours de cette ouverture sont donnés.
const ESSAIS_PROLONGES: &str = "paiement_essais_prolonges";

/// À chaque démarrage du serveur. Paiement fermé, aucun essai ne finissait
/// (`essai`) : à chaque ouverture (fermé, puis ouvert), chaque compte invité a
/// donc au moins 30 jours devant lui. Un redémarrage paiement ouvert ne donne
/// rien. Pas dans `Config::load` : une commande de la console, lancée sans les
/// variables du serveur, passerait pour une fermeture.
pub async fn prolonger_a_l_ouverture(db: &SqlitePool, paiement: bool) -> sqlx::Result<()> {
    if !paiement {
        return crate::instance::remove(db, ESSAIS_PROLONGES).await;
    }
    let now = time::now();
    let mut tx = db.begin().await?;
    let ouverture = sqlx::query(
        "INSERT OR IGNORE INTO instance_settings (key, value, updated_at) VALUES (?, '1', ?)",
    )
    .bind(ESSAIS_PROLONGES)
    .bind(now)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    if ouverture {
        sqlx::query(
            "UPDATE users SET essai_jusqu_au = ?1 WHERE organisation_id IS NULL AND essai_jusqu_au < ?1",
        )
        .bind(now + crate::essai::JOURS * 24 * 3600)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

/// 404 sans [`api_permise`].
pub async fn exiger_api(state: &AppState, user: i64) -> AppResult<()> {
    match api_permise(state, user).await? {
        true => Ok(()),
        false => Err(AppError::NotFound),
    }
}

/// Connecteur Claude et API (jetons, MCP, Réglages › Connexions). Jamais un
/// compte d'école. Paiement éteint (serveur de la maison) : rien ne change,
/// tout compte personnel l'a. Paiement allumé : l'administrateur, un compte
/// autorisé à la main (`dashu tools grant api`, posé au premier démarrage paiement allumé
/// pour les comptes d'avant), ou un abonné Premium ou Ultra.
pub async fn api_permise(state: &AppState, user: i64) -> sqlx::Result<bool> {
    let paiement = state.config.stripe.is_some();
    let permise: Option<bool> = sqlx::query_scalar(
        "SELECT u.organisation_id IS NULL AND (
                  ?2 = 0 OR u.is_admin = 1
                  OR EXISTS (SELECT 1 FROM tool_grants g WHERE g.user_id = u.id AND g.tool = 'api')
                  OR EXISTS (SELECT 1 FROM abonnements a WHERE a.compte_id = u.id
                               AND a.statut IN ('active', 'trialing', 'past_due')
                               AND a.niveau IN ('premium', 'ultra')))
           FROM users u WHERE u.id = ?1",
    )
    .bind(user)
    .bind(paiement)
    .fetch_optional(&state.db)
    .await?;
    Ok(permise.unwrap_or(false))
}

/// Délai de rétractation : 14 jours.
pub const RETRACTATION: i64 = 14 * 24 * 3600;

/// La phrase de la case obligatoire avant Checkout (début immédiat).
pub const DEMANDE_EXPRESSE: &str = "Je demande que mon abonnement commence tout de suite. Si je me rétracte dans les 14 jours, je paierai seulement les jours utilisés.";

/// Les paliers proposés : au mois seulement pour un compte d'école (la
/// clôture du pilote supprime ses comptes ; choix de Rémi du 20 déc.).
pub fn proposes(ecole: bool) -> impl Iterator<Item = &'static Palier> {
    PALIERS.iter().filter(move |p| !(ecole && p.annuel))
}

/// Ce que rembourse une rétractation : les jours non utilisés de la période
/// payée (`montant` en centimes, payé pour `debut..fin`), un jour entamé
/// comptant comme utilisé.
pub fn prorata(montant: i64, debut: i64, fin: i64, now: i64) -> i64 {
    const JOUR: i64 = 24 * 3600;
    let total = ((fin - debut + JOUR / 2) / JOUR).max(1);
    let utilises = ((now - debut + JOUR - 1) / JOUR).clamp(1, total);
    montant * (total - utilises) / total
}

/// Tolérance de la signature du webhook (recommandation de Stripe).
pub const TOLERANCE: i64 = 300;

/// États Stripe où l'abonnement vaut : `past_due` garde l'accès pendant les
/// relances de Stripe ; c'est son passage à `unpaid` ou `canceled` (impayé
/// persistant) qui coupe.
pub fn actif(statut: &str) -> bool {
    matches!(statut, "active" | "trialing" | "past_due")
}

/// États où l'abonnement a cessé : lecture seule.
fn termine(statut: &str) -> bool {
    matches!(statut, "canceled" | "unpaid" | "incomplete_expired")
}

/// États définitifs chez Stripe : l'abonnement ne peut plus rien prélever.
/// `unpaid` n'en est pas un : payer sa facture le réactive.
fn fini(statut: &str) -> bool {
    matches!(statut, "canceled" | "incomplete_expired")
}

/// L'état d'un objet lu chez Stripe (abonnement, page de paiement).
fn etat_de(objet: &serde_json::Value) -> &str {
    objet["status"].as_str().unwrap_or("")
}

// ---------------------------------------------------------------------
// Qui est concerné
// ---------------------------------------------------------------------

/// Place du compte face à l'abonnement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ecole {
    /// Compte personnel : page Abonnement, paiement.
    Aucune,
    /// Compte d'une école sans options Premium : rien ne change.
    Fermee,
    /// Compte d'une école avec options Premium (avenant signé) : modules
    /// réservés grisés, « Premium : bientôt disponible ».
    Ouverte,
}

impl Ecole {
    /// Le compte a la page Abonnement.
    pub fn concerne(self) -> bool {
        self != Self::Fermee
    }

    /// Le compte peut payer. raccourci : jamais un compte d'école tant que
    /// ses modules Premium ne s'ouvrent pas (revue de Nicolas, I4) ; à ouvrir
    /// avec l'API et le connecteur restreints à l'espace personnel.
    pub fn payant(self) -> bool {
        self == Self::Aucune
    }
}

pub async fn ecole(db: impl SqliteExecutor<'_>, user: i64) -> sqlx::Result<Ecole> {
    let (organisation, options): (bool, bool) = sqlx::query_as(
        "SELECT u.organisation_id IS NOT NULL, coalesce(o.options_premium, 0) = 1
           FROM users u LEFT JOIN organisations o ON o.id = u.organisation_id
          WHERE u.id = ?",
    )
    .bind(user)
    .fetch_optional(db)
    .await?
    .unwrap_or((false, false));
    Ok(match (organisation, options) {
        (false, _) => Ecole::Aucune,
        (true, false) => Ecole::Fermee,
        (true, true) => Ecole::Ouverte,
    })
}

// ---------------------------------------------------------------------
// Ligne d'abonnement
// ---------------------------------------------------------------------

#[derive(Debug, Default)]
pub struct Ligne {
    pub client: Option<String>,
    pub statut: String,
    pub prix: Option<String>,
    pub fin_periode: Option<i64>,
    pub resilie: bool,
    pub termine_le: Option<i64>,
    pub paiement_refuse_le: Option<i64>,
    pub abonnement: Option<String>,
    pub debut: Option<i64>,
    /// Rétractation déjà remboursée (centimes) : reste la résiliation.
    pub rembourse: Option<i64>,
}

impl Ligne {
    /// « Me rétracter » : abonnement actif, commencé il y a moins de
    /// [`RETRACTATION`] secondes, ou déjà remboursé et pas encore arrêté.
    pub fn retractable(&self, now: i64) -> bool {
        actif(&self.statut)
            && self.abonnement.is_some()
            && (self.rembourse.is_some() || self.debut.is_some_and(|d| now - d < RETRACTATION))
    }
}

type LigneBrute = (
    String,
    String,
    Option<String>,
    Option<i64>,
    bool,
    Option<i64>,
    Option<i64>,
    Option<String>,
    Option<i64>,
    Option<i64>,
);

pub async fn lire(db: &SqlitePool, user: i64) -> sqlx::Result<Ligne> {
    let row: Option<LigneBrute> = sqlx::query_as(
        "SELECT client_stripe, statut, prix, fin_periode, resilie_fin_periode, termine_le,
                paiement_refuse_le, abonnement_stripe, debut, retractation_rembourse
           FROM abonnements WHERE compte_id = ?",
    )
    .bind(user)
    .fetch_optional(db)
    .await?;
    Ok(row.map_or_else(
        || Ligne {
            statut: "aucun".into(),
            ..Ligne::default()
        },
        |(
            client,
            statut,
            prix,
            fin_periode,
            resilie,
            termine_le,
            refuse,
            abonnement,
            debut,
            rembourse,
        )| {
            Ligne {
                client: Some(client),
                statut,
                prix,
                fin_periode,
                resilie,
                termine_le,
                paiement_refuse_le: refuse,
                abonnement,
                debut,
                rembourse,
            }
        },
    ))
}

/// Le palier d'un prix Stripe, s'il est l'un des quatre configurés.
fn palier_du_prix(stripe: &StripeConfig, prix: &str) -> Option<&'static Palier> {
    stripe
        .prix
        .iter()
        .position(|p| p == prix)
        .map(|i| &PALIERS[i])
}

// ---------------------------------------------------------------------
// Signature du webhook
// ---------------------------------------------------------------------

/// Vérifie l'en-tête `Stripe-Signature` (`t=…,v1=…`) : HMAC-SHA256 de
/// `t.corps` avec le secret du webhook, comparé en temps constant
/// (`ring::hmac::verify`), à [`TOLERANCE`] secondes de `now` au plus.
pub fn verifier_signature(
    entete: &str,
    corps: &[u8],
    secret: &str,
    now: i64,
) -> Result<(), &'static str> {
    let mut t = None;
    let mut signatures = Vec::new();
    for part in entete.split(',') {
        match part.trim().split_once('=') {
            Some(("t", v)) => t = v.parse::<i64>().ok(),
            Some(("v1", v)) => signatures.extend(hex(v)),
            _ => {}
        }
    }
    let t = t.ok_or("signature absente ou mal formée")?;
    if (now - t).abs() > TOLERANCE {
        return Err("signature trop vieille");
    }
    let cle = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret.as_bytes());
    let mut message = format!("{t}.").into_bytes();
    message.extend_from_slice(corps);
    if signatures
        .iter()
        .any(|s| ring::hmac::verify(&cle, &message, s).is_ok())
    {
        Ok(())
    } else {
        Err("signature invalide")
    }
}

/// L'en-tête `Stripe-Signature` que Stripe enverrait (tests, faux Stripe).
pub fn signer(secret: &str, t: i64, corps: &[u8]) -> String {
    let cle = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret.as_bytes());
    let mut message = format!("{t}.").into_bytes();
    message.extend_from_slice(corps);
    let tag = ring::hmac::sign(&cle, &message);
    let hexa: String = tag.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    format!("t={t},v1={hexa}")
}

fn hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

// ---------------------------------------------------------------------
// Webhook
// ---------------------------------------------------------------------

#[derive(Deserialize)]
struct Evenement {
    id: String,
    #[serde(rename = "type")]
    genre: String,
    created: i64,
    data: Donnees,
}

#[derive(Deserialize)]
struct Donnees {
    object: serde_json::Value,
}

/// `POST /stripe/webhook` : sans session ni CSRF (la signature en tient lieu).
pub async fn webhook(State(state): State<AppState>, headers: HeaderMap, corps: Bytes) -> Response {
    let Some(stripe) = &state.config.stripe else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let entete = headers
        .get("stripe-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if let Err(raison) = verifier_signature(entete, &corps, &stripe.webhook_secret, time::now()) {
        tracing::warn!(raison, "webhook Stripe refusé");
        return (StatusCode::BAD_REQUEST, raison).into_response();
    }
    let Ok(evenement) = serde_json::from_slice::<Evenement>(&corps) else {
        return (StatusCode::BAD_REQUEST, "événement illisible").into_response();
    };
    match traiter(&state, stripe, &evenement).await {
        Ok(()) => StatusCode::OK.into_response(),
        // Stripe renverra l'événement : rien n'a été enregistré.
        Err(_) => {
            tracing::error!("webhook Stripe : échec du traitement, Stripe le renverra");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Un événement : déjà traité, rien. Pour un abonnement, l'état réel est relu
/// chez Stripe (l'ordre des événements n'est pas garanti), hors de la
/// transaction ; puis une transaction : l'id, puis l'effet. Un événement à la
/// fois : deux abonnements annoncés ensemble se voient l'un l'autre.
async fn traiter(state: &AppState, stripe: &StripeConfig, e: &Evenement) -> anyhow::Result<()> {
    let _seul = state.paiement.lock().await;
    let deja: Option<String> = sqlx::query_scalar("SELECT id FROM stripe_evenements WHERE id = ?")
        .bind(&e.id)
        .fetch_optional(&state.db)
        .await?;
    if deja.is_some() {
        tracing::info!("événement Stripe déjà traité");
        return Ok(());
    }
    let reel = if e.genre.starts_with("customer.subscription.") {
        let id = e.data.object["id"]
            .as_str()
            .filter(|id| id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
            .ok_or_else(|| anyhow::anyhow!("abonnement sans identifiant"))?;
        let reel = obtenir(state, stripe, &format!("/v1/subscriptions/{id}"))
            .await
            .map_err(|_| anyhow::anyhow!("abonnement illisible chez Stripe"))?;
        Some(
            sans_doublon(state, stripe, reel)
                .await
                .map_err(|_| anyhow::anyhow!("second abonnement pas encore arrêté"))?,
        )
    } else {
        None
    };
    let now = time::now();
    let mut tx = state.db.begin().await?;
    let neuf =
        sqlx::query("INSERT OR IGNORE INTO stripe_evenements (id, type, recu_le) VALUES (?, ?, ?)")
            .bind(&e.id)
            .bind(&e.genre)
            .bind(now)
            .execute(&mut *tx)
            .await?
            .rows_affected()
            == 1;
    if !neuf {
        return Ok(());
    }
    let o = &e.data.object;
    match (e.genre.as_str(), &reel) {
        ("checkout.session.completed", _) => session_payee(&mut tx, o, now).await?,
        (_, Some(reel)) => abonnement_change(&mut tx, stripe, reel, now).await?,
        ("invoice.payment_failed", _) => {
            if let Some(client) = o["customer"].as_str() {
                sqlx::query(
                    "UPDATE abonnements SET paiement_refuse_le = ?, maj_le = ? WHERE client_stripe = ?",
                )
                .bind(e.created)
                .bind(now)
                .bind(client)
                .execute(&mut *tx)
                .await?;
            }
        }
        _ => {}
    }
    tx.commit().await?;
    Ok(())
}

/// Le compte d'un jeton posé par [`payer`] (`client_reference_id`, métadonnée
/// `ref`), s'il existe encore et peut payer. Le jeton est aléatoire et part
/// avec le compte (`abonnement_demandes`, ON DELETE CASCADE) : un identifiant
/// de compte réutilisé par SQLite ne reçoit jamais l'abonnement d'un autre.
async fn compte_du_jeton(
    db: &mut SqliteConnection,
    jeton: Option<&str>,
) -> sqlx::Result<Option<i64>> {
    let Some(jeton) = jeton else {
        return Ok(None);
    };
    let compte: Option<i64> =
        sqlx::query_scalar("SELECT compte_id FROM abonnement_demandes WHERE jeton = ?")
            .bind(jeton)
            .fetch_optional(&mut *db)
            .await?;
    match compte {
        Some(compte) if ecole(&mut *db, compte).await?.payant() => Ok(Some(compte)),
        _ => Ok(None),
    }
}

/// Le compte d'un abonnement lu chez Stripe : le jeton posé par [`payer`]
/// (l'événement peut arriver avant `checkout.session.completed`), sinon le
/// client déjà relié.
async fn compte_de(
    db: &mut SqliteConnection,
    abonnement: &serde_json::Value,
) -> sqlx::Result<Option<i64>> {
    match compte_du_jeton(db, abonnement["metadata"]["ref"].as_str()).await? {
        Some(compte) => Ok(Some(compte)),
        None => {
            sqlx::query_scalar("SELECT compte_id FROM abonnements WHERE client_stripe = ?")
                .bind(abonnement["customer"].as_str())
                .fetch_optional(&mut *db)
                .await
        }
    }
}

/// Un compte n'a qu'un abonnement. Si `reel` est actif et que celui de la
/// base l'est aussi (relu chez Stripe : un réabonnement après une fin n'est
/// pas un doublon), le plus ancien reste, quel que soit l'ordre des
/// événements ; l'autre est remboursé en entier, puis arrêté. Rend
/// l'abonnement à garder. En échec, Stripe renvoie l'événement : le
/// remboursement déjà fait n'est pas refait.
async fn sans_doublon(
    state: &AppState,
    stripe: &StripeConfig,
    reel: serde_json::Value,
) -> AppResult<serde_json::Value> {
    if !actif(etat_de(&reel)) {
        return Ok(reel);
    }
    let mut db = state.db.acquire().await?;
    let compte = compte_de(&mut db, &reel).await?;
    let connu: Option<String> = sqlx::query_scalar(
        "SELECT abonnement_stripe FROM abonnements
          WHERE compte_id = ? AND abonnement_stripe IS NOT ?
            AND statut IN ('active', 'trialing', 'past_due')",
    )
    .bind(compte)
    .bind(reel["id"].as_str())
    .fetch_optional(&mut *db)
    .await?
    .flatten();
    drop(db);
    let Some(connu) = connu else {
        return Ok(reel);
    };
    let connu = obtenir(state, stripe, &format!("/v1/subscriptions/{connu}")).await?;
    if !actif(etat_de(&connu)) {
        return Ok(reel);
    }
    let rang = |s: &serde_json::Value| {
        (
            s["start_date"].as_i64().unwrap_or(i64::MAX),
            s["id"].as_str().unwrap_or("").to_string(),
        )
    };
    let (garde, double) = if rang(&connu) <= rang(&reel) {
        (connu, reel)
    } else {
        (reel, connu)
    };
    let id = double["id"].as_str().ok_or_else(indisponible)?;
    rembourser_tout(state, stripe, id, etat_de(&double)).await?;
    let chemin = format!("/v1/subscriptions/{id}");
    effacer(state, stripe, &chemin, &format!("doublon-{id}")).await?;
    tracing::warn!("second abonnement Stripe du même compte : remboursé et arrêté");
    // Première souscription : chaque page a créé son client Stripe. Le second
    // (carte, adresse) ne serait relié à aucun compte : il part aussi.
    let client = double["customer"].as_str();
    if let Some(client) = client.filter(|_| client != garde["customer"].as_str()) {
        let chemin = format!("/v1/customers/{client}");
        let cle = format!("doublon-{client}");
        if effacer(state, stripe, &chemin, &cle).await.is_err() {
            sqlx::query("INSERT INTO stripe_orphelins (client_stripe, note_le) VALUES (?, ?)")
                .bind(client)
                .bind(time::now())
                .execute(&state.db)
                .await?;
        }
    }
    Ok(garde)
}

/// Rembourse en entier toutes les factures payées d'un abonnement en double.
/// Idempotent : ce qui est déjà remboursé est relu chez Stripe (une clé
/// d'idempotence peut y être oubliée après un jour, les événements reviennent
/// pendant trois jours).
async fn rembourser_tout(
    state: &AppState,
    stripe: &StripeConfig,
    sub: &str,
    statut: &str,
) -> AppResult<()> {
    let factures = obtenir(
        state,
        stripe,
        &format!("/v1/invoices?subscription={sub}&status=paid&limit=100&expand[]=data.payments"),
    )
    .await?;
    let factures = factures["data"].as_array().ok_or_else(indisponible)?;
    if factures.is_empty() && statut == "active" {
        // Actif avant que l'argent arrive (prélèvement bancaire) : l'arrêter
        // maintenant perdrait le remboursement. Stripe renverra l'événement.
        tracing::error!("second abonnement Stripe sans facture payée : pas encore arrêté");
        return Err(indisponible());
    }
    for facture in factures {
        let paye = facture["amount_paid"].as_i64().unwrap_or(0);
        if paye <= 0 {
            continue;
        }
        let Some(paiement) = paiement_de(facture) else {
            tracing::error!("second abonnement Stripe : paiement introuvable, pas encore arrêté");
            return Err(indisponible());
        };
        let faits = obtenir(
            state,
            stripe,
            &format!("/v1/refunds?payment_intent={paiement}&limit=100"),
        )
        .await?;
        let deja: i64 = faits["data"]
            .as_array()
            .ok_or_else(indisponible)?
            .iter()
            .filter(|r| !matches!(etat_de(r), "failed" | "canceled"))
            .filter_map(|r| r["amount"].as_i64())
            .sum();
        let reste = paye - deja;
        if reste <= 0 {
            continue;
        }
        let montant = reste.to_string();
        api(
            state,
            stripe,
            reqwest::Method::POST,
            "/v1/refunds",
            &[
                ("payment_intent", paiement),
                ("amount", montant.as_str()),
                ("reason", "duplicate"),
                ("metadata[motif]", "doublon"),
            ],
            Some(&format!("doublon-remboursement-{paiement}-{reste}")),
        )
        .await?;
    }
    Ok(())
}

/// `checkout.session.completed` : relie le client Stripe au compte. Un
/// abonnement déjà actif garde sa ligne : si la page en a créé un second,
/// `customer.subscription.*` le traite ([`sans_doublon`]).
async fn session_payee(
    db: &mut SqliteConnection,
    o: &serde_json::Value,
    now: i64,
) -> sqlx::Result<()> {
    let compte = compte_du_jeton(db, o["client_reference_id"].as_str()).await?;
    let (Some(compte), Some(client)) = (compte, o["customer"].as_str()) else {
        tracing::warn!("paiement Stripe sans compte qui puisse payer : ignoré");
        return Ok(());
    };
    sqlx::query(
        "INSERT INTO abonnements (compte_id, client_stripe, abonnement_stripe, maj_le)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (compte_id) DO UPDATE SET
           client_stripe = excluded.client_stripe,
           abonnement_stripe = coalesce(abonnement_stripe, excluded.abonnement_stripe),
           maj_le = excluded.maj_le
         WHERE statut NOT IN ('active', 'trialing', 'past_due')",
    )
    .bind(compte)
    .bind(client)
    .bind(o["subscription"].as_str())
    .bind(now)
    .execute(&mut *db)
    .await?;
    Ok(())
}

/// `customer.subscription.*`, avec l'abonnement relu chez Stripe : l'état, le
/// palier, la fin de période ; puis le quota : celui du palier s'il est actif,
/// le défaut du serveur (2 Go) quand il est terminé. Rien n'est supprimé.
async fn abonnement_change(
    db: &mut SqliteConnection,
    stripe: &StripeConfig,
    o: &serde_json::Value,
    now: i64,
) -> sqlx::Result<()> {
    let (Some(client), Some(statut)) = (o["customer"].as_str(), o["status"].as_str()) else {
        return Ok(());
    };
    let Some(compte) = compte_de(db, o).await? else {
        tracing::warn!("abonnement Stripe sans compte qui puisse payer : ignoré");
        return Ok(());
    };
    // Un ancien abonnement terminé, ou un autre jamais payé, ne coupe pas
    // celui qui est actif.
    let remplacant: Option<String> = sqlx::query_scalar(
        "SELECT statut FROM abonnements WHERE compte_id = ? AND abonnement_stripe IS NOT ?",
    )
    .bind(compte)
    .bind(o["id"].as_str())
    .fetch_optional(&mut *db)
    .await?;
    if !actif(statut) && remplacant.as_deref().is_some_and(actif) {
        tracing::info!("autre abonnement, pas actif : celui du compte reste");
        return Ok(());
    }
    // Depuis l'API 2025-03-31, la fin de période est sur l'élément.
    let element = &o["items"]["data"][0];
    let prix = element["price"]["id"].as_str();
    let fin = element["current_period_end"]
        .as_i64()
        .or(o["current_period_end"].as_i64());
    let termine_le = termine(statut).then(|| o["ended_at"].as_i64().unwrap_or(now));
    let palier = prix.and_then(|p| palier_du_prix(stripe, p));
    sqlx::query(
        "INSERT INTO abonnements (compte_id, client_stripe, abonnement_stripe, statut, prix,
                                  fin_periode, resilie_fin_periode, termine_le, maj_le, debut,
                                  niveau)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT (compte_id) DO UPDATE SET
           client_stripe = excluded.client_stripe,
           -- Un nouvel abonnement a de nouveau droit à sa rétractation.
           retracte_le = CASE WHEN excluded.abonnement_stripe IS abonnement_stripe
                              THEN retracte_le END,
           retractation_rembourse = CASE WHEN excluded.abonnement_stripe IS abonnement_stripe
                                         THEN retractation_rembourse END,
           abonnement_stripe = excluded.abonnement_stripe,
           statut = excluded.statut,
           prix = excluded.prix,
           fin_periode = excluded.fin_periode,
           resilie_fin_periode = excluded.resilie_fin_periode,
           termine_le = excluded.termine_le,
           paiement_refuse_le = CASE WHEN excluded.statut = 'active' THEN NULL
                                     ELSE paiement_refuse_le END,
           niveau = excluded.niveau,
           maj_le = excluded.maj_le,
           debut = coalesce(excluded.debut, debut)",
    )
    .bind(compte)
    .bind(client)
    .bind(o["id"].as_str())
    .bind(statut)
    .bind(prix)
    .bind(fin)
    .bind(o["cancel_at_period_end"].as_bool().unwrap_or(false))
    .bind(termine_le)
    .bind(now)
    .bind(o["start_date"].as_i64())
    .bind(palier.map(|p| p.niveau.code()))
    .execute(&mut *db)
    .await?;
    if actif(statut) || termine(statut) {
        // Sa page de paiement est payée et son abonnement connu : plus rien à
        // fermer.
        sqlx::query(
            "UPDATE abonnement_demandes SET session_stripe = NULL WHERE compte_id = ? AND jeton = ?",
        )
        .bind(compte)
        .bind(o["metadata"]["ref"].as_str())
        .execute(&mut *db)
        .await?;
    }
    let cible = if actif(statut) {
        match palier {
            Some(palier) => Some(palier.octets()),
            None => {
                tracing::warn!("prix Stripe inconnu : quota inchangé");
                return Ok(());
            }
        }
    } else if termine(statut) {
        None
    } else {
        // `incomplete` : le premier paiement n'a pas encore abouti.
        return Ok(());
    };
    let (email, propre): (String, Option<i64>) =
        sqlx::query_as("SELECT email, quota_bytes FROM users WHERE id = ?")
            .bind(compte)
            .fetch_one(&mut *db)
            .await?;
    if cible != propre {
        crate::files::quota::write_cap(db, compte, &email, propre, cible).await?;
    }
    Ok(())
}

/// Avant toute suppression de compte (par lui, par l'administrateur, à la
/// fermeture d'une organisation) : ses pages de paiement sont fermées et son
/// abonnement arrêté chez Stripe, puis son client Stripe supprimé (carte et
/// adresse ne restent pas). Stripe en échec : la suppression est refusée ; un
/// nouvel essai reprend où elle s'est arrêtée. Paiement éteint : la
/// suppression continue (droit à l'effacement) et les identifiants Stripe
/// vont dans `stripe_orphelins`, à traiter à la main
/// (`dashu abonnement orphelins`). Rend le verrou des paiements, à tenir
/// jusqu'à la fin de la suppression.
pub async fn arreter_avant_suppression(
    state: &AppState,
    user: i64,
) -> AppResult<tokio::sync::MutexGuard<'_, ()>> {
    let seul = state.paiement.lock().await;
    let ligne = lire(&state.db, user).await?;
    let abonnement = ligne.abonnement.filter(|_| !fini(&ligne.statut));
    let Some(stripe) = &state.config.stripe else {
        let now = time::now();
        if let Some(client) = ligne.client {
            sqlx::query(
                "INSERT INTO stripe_orphelins (abonnement_stripe, client_stripe, note_le) VALUES (?, ?, ?)",
            )
            .bind(abonnement)
            .bind(client)
            .bind(now)
            .execute(&state.db)
            .await?;
            tracing::warn!(
                "compte supprimé, paiement éteint : son client Stripe est à supprimer à la main (dashu abonnement orphelins)"
            );
        }
        // Ses pages de paiement (`cs_…`), même anciennes : l'une a pu être
        // payée sans que Survol l'apprenne, paiement éteint.
        sqlx::query(
            "INSERT INTO stripe_orphelins (client_stripe, note_le)
             SELECT session_stripe, ?1 FROM abonnement_demandes
              WHERE compte_id = ?2 AND session_stripe IS NOT NULL",
        )
        .bind(now)
        .bind(user)
        .execute(&state.db)
        .await?;
        return Ok(seul);
    };
    let refus = |_: AppError| {
        AppError::Unavailable(
            "L'abonnement du compte n'a pas pu être arrêté chez Stripe : rien n'a été supprimé. Réessaie dans quelques minutes.".into(),
        )
    };
    let mut abonnements = BTreeSet::from_iter(abonnement);
    let mut clients = BTreeSet::from_iter(ligne.client);
    // Une page payée à l'instant : son abonnement n'est pas encore en base.
    for paye in fermer_pages(state, stripe, user).await.map_err(refus)? {
        abonnements.extend(paye["id"].as_str().map(String::from));
        clients.extend(paye["customer"].as_str().map(String::from));
    }
    for sub in &abonnements {
        let chemin = format!("/v1/subscriptions/{sub}");
        effacer(state, stripe, &chemin, &format!("suppression-{sub}"))
            .await
            .map_err(refus)?;
    }
    for client in &clients {
        let chemin = format!("/v1/customers/{client}");
        let connu = effacer(state, stripe, &chemin, &format!("suppression-{client}"))
            .await
            .map_err(refus)?;
        if connu {
            tracing::info!("client Stripe supprimé avant la suppression du compte");
            continue;
        }
        // Si la clé posée n'est pas la bonne, l'abonnement vit peut-être
        // encore : gardé pour être vérifié à la main.
        sqlx::query(
            "INSERT INTO stripe_orphelins (abonnement_stripe, client_stripe, note_le) VALUES (?, ?, ?)",
        )
        .bind(abonnements.first().map(String::as_str))
        .bind(client)
        .bind(time::now())
        .execute(&state.db)
        .await?;
        tracing::warn!("client inconnu de Stripe : à vérifier (dashu abonnement orphelins)");
    }
    Ok(seul)
}

/// `dashu abonnement orphelins` : les identifiants Stripe laissés par une
/// suppression de compte paiement éteint ou que Stripe ne connaissait pas (ou
/// par un second abonnement dont le client n'a pas pu être supprimé), à
/// résilier et supprimer à la main dans Stripe.
pub async fn orphelins(db: &SqlitePool) -> anyhow::Result<String> {
    let lignes: Vec<(Option<String>, String)> = sqlx::query_as(
        "SELECT abonnement_stripe, client_stripe FROM stripe_orphelins ORDER BY note_le",
    )
    .fetch_all(db)
    .await?;
    if lignes.is_empty() {
        return Ok("Aucun abonnement orphelin.\n".into());
    }
    let mut texte = String::from(
        "À faire dans Stripe (Clients) : résilier l'abonnement, puis supprimer le client.\n",
    );
    for (sub, client) in lignes {
        if client.starts_with("cs_") {
            texte.push_str(&format!(
                "{client}  page de paiement : si elle a été payée, rembourser et résilier\n"
            ));
            continue;
        }
        texte.push_str(&format!(
            "{client}  abonnement : {}\n",
            sub.as_deref().unwrap_or("aucun actif")
        ));
    }
    Ok(texte)
}

// ---------------------------------------------------------------------
// Checkout et portail
// ---------------------------------------------------------------------

/// Le compte peut payer : paiement allumé et compte personnel, sinon 404.
async fn exiger<'a>(state: &'a AppState, ctx: &Ctx) -> AppResult<&'a StripeConfig> {
    let stripe = state.config.stripe.as_ref().ok_or(AppError::NotFound)?;
    if !ecole(&state.db, ctx.user.id).await?.payant() {
        return Err(AppError::NotFound);
    }
    Ok(stripe)
}

/// L'adresse d'une page hébergée, si elle est bien chez Stripe (`prefixe`).
fn adresse(page: &serde_json::Value, prefixe: &str) -> AppResult<String> {
    page["url"]
        .as_str()
        .filter(|url| url.starts_with(prefixe))
        .map(String::from)
        .ok_or_else(indisponible)
}

/// Ferme chez Stripe les pages de paiement encore ouvertes du compte. Rend
/// les abonnements nés d'une page déjà payée et qui vivent encore : le webhook
/// ne les a peut-être pas annoncés. L'appelant tient `AppState::paiement`.
async fn fermer_pages(
    state: &AppState,
    stripe: &StripeConfig,
    compte: i64,
) -> AppResult<Vec<serde_json::Value>> {
    let pages: Vec<String> = sqlx::query_scalar(
        "SELECT session_stripe FROM abonnement_demandes
          WHERE compte_id = ? AND session_stripe IS NOT NULL",
    )
    .bind(compte)
    .fetch_all(&state.db)
    .await?;
    let mut payes = Vec::new();
    for page in pages {
        let chemin = format!("/v1/checkout/sessions/{page}");
        let fermer = format!("{chemin}/expire");
        // Stripe ne ferme qu'une page ouverte : un refus veut dire expirée,
        // payée, ou Stripe en panne.
        if api(state, stripe, reqwest::Method::POST, &fermer, &[], None)
            .await
            .is_err()
        {
            let session = match obtenir(state, stripe, &chemin).await {
                // Inconnue (mode test, puis réel) : personne ne peut la payer.
                Err(AppError::NotFound) => serde_json::json!({"status": "expired"}),
                lue => lue?,
            };
            match etat_de(&session) {
                "expired" => {}
                "complete" => {
                    let sub = session["subscription"].as_str().ok_or_else(indisponible)?;
                    let sub = obtenir(state, stripe, &format!("/v1/subscriptions/{sub}")).await?;
                    if !fini(etat_de(&sub)) {
                        payes.push(sub);
                        continue;
                    }
                }
                _ => return Err(indisponible()),
            }
        }
        sqlx::query(
            "UPDATE abonnement_demandes SET session_stripe = NULL
              WHERE compte_id = ? AND session_stripe = ?",
        )
        .bind(compte)
        .bind(&page)
        .execute(&state.db)
        .await?;
    }
    Ok(payes)
}

#[derive(Deserialize)]
pub struct PayerForm {
    palier: String,
    /// La case « début immédiat » (obligatoire).
    demande: Option<String>,
}

/// `POST /settings/abonnement/payer` : une Checkout Session (abonnement), un
/// jeton aléatoire du compte en `client_reference_id` et en métadonnée,
/// l'adresse pré-remplie. Déjà abonné : le portail (pas de second abonnement).
/// La page de paiement précédente est d'abord fermée : une seule est payable
/// à la fois.
pub async fn payer(
    ctx: Ctx,
    State(state): State<AppState>,
    Form(form): Form<PayerForm>,
) -> AppResult<Response> {
    let stripe = exiger(&state, &ctx).await?;
    let _seul = state.paiement.lock().await;
    let ligne = lire(&state.db, ctx.user.id).await?;
    if let (true, Some(client)) = (actif(&ligne.statut), &ligne.client) {
        return portail(&state, stripe, client).await;
    }
    let i = PALIERS
        .iter()
        .position(|p| p.code == form.palier && proposes(false).any(|q| q.code == p.code))
        .ok_or_else(|| AppError::BadRequest("Palier inconnu.".into()))?;
    if form.demande.is_none() {
        ctx.flash_error("Coche la case : ton abonnement commence tout de suite.")
            .await?;
        return Ok(see_other("/settings/abonnement"));
    }
    // Un ancien abonnement impayé peut encore reprendre : il s'arrête avant
    // que le nouveau commence.
    if let ("unpaid", Some(sub)) = (ligne.statut.as_str(), &ligne.abonnement) {
        arreter(&state, stripe, ctx.user.id, sub, time::now()).await?;
    }
    let payes = fermer_pages(&state, stripe, ctx.user.id).await?;
    if !payes.is_empty() {
        // Noté ici aussi : si le webhook s'est perdu, le compte payé resterait
        // sans son abonnement.
        for paye in payes {
            let garde = sans_doublon(&state, stripe, paye).await?;
            let mut tx = state.db.begin().await?;
            abonnement_change(&mut tx, stripe, &garde, time::now()).await?;
            tx.commit().await?;
        }
        ctx.flash_ok("Ton paiement est déjà passé : ton abonnement s'affiche ici dans un instant.")
            .await?;
        return Ok(see_other("/settings/abonnement"));
    }
    let jeton = crate::web::csrf::random_token();
    sqlx::query(
        "INSERT INTO abonnement_demandes (compte_id, palier, demande_le, jeton) VALUES (?, ?, ?, ?)",
    )
    .bind(ctx.user.id)
    .bind(PALIERS[i].code)
    .bind(time::now())
    .bind(&jeton)
    .execute(&state.db)
    .await?;
    let succes = format!("{}/settings/abonnement?paiement=ok", state.config.base_url);
    let retour = format!("{}/settings/abonnement", state.config.base_url);
    let mut champs = vec![
        ("mode", "subscription"),
        ("line_items[0][price]", stripe.prix[i].as_str()),
        ("line_items[0][quantity]", "1"),
        ("client_reference_id", jeton.as_str()),
        ("metadata[ref]", jeton.as_str()),
        ("subscription_data[metadata][ref]", jeton.as_str()),
        ("success_url", succes.as_str()),
        ("cancel_url", retour.as_str()),
        ("locale", "fr"),
    ];
    // Un client déjà connu (réabonnement) : pas de second client Stripe.
    match &ligne.client {
        Some(client) => champs.push(("customer", client.as_str())),
        None => champs.push(("customer_email", ctx.user.email.as_str())),
    }
    let page = api(
        &state,
        stripe,
        reqwest::Method::POST,
        "/v1/checkout/sessions",
        &champs,
        None,
    )
    .await?;
    // Notée avant d'être montrée : toute page que le compte peut payer est une
    // page qu'on sait fermer.
    let id = page["id"].as_str().ok_or_else(indisponible)?;
    sqlx::query("UPDATE abonnement_demandes SET session_stripe = ? WHERE jeton = ?")
        .bind(id)
        .bind(&jeton)
        .execute(&state.db)
        .await?;
    Ok(see_other(&adresse(&page, "https://checkout.stripe.com/")?))
}

/// `POST /settings/abonnement/gerer` : le portail client de Stripe (carte,
/// palier, factures, résiliation).
pub async fn gerer(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    let stripe = exiger(&state, &ctx).await?;
    let Some(client) = lire(&state.db, ctx.user.id).await?.client else {
        ctx.flash_error("Aucun abonnement à gérer pour l'instant.")
            .await?;
        return Ok(see_other("/settings/abonnement"));
    };
    portail(&state, stripe, &client).await
}

async fn portail(state: &AppState, stripe: &StripeConfig, client: &str) -> AppResult<Response> {
    let retour = format!("{}/settings/abonnement", state.config.base_url);
    let page = api(
        state,
        stripe,
        reqwest::Method::POST,
        "/v1/billing_portal/sessions",
        &[("customer", client), ("return_url", retour.as_str())],
        None,
    )
    .await?;
    Ok(see_other(&adresse(&page, "https://billing.stripe.com/")?))
}

/// Appel à l'API de Stripe : le JSON de la réponse, `NotFound` si Stripe ne
/// connaît pas l'objet du chemin, sinon `Unavailable`. Une clé d'idempotence
/// (`cle`) rend un second envoi sans effet chez Stripe.
async fn api(
    state: &AppState,
    stripe: &StripeConfig,
    methode: reqwest::Method,
    chemin: &str,
    champs: &[(&str, &str)],
    cle: Option<&str>,
) -> AppResult<serde_json::Value> {
    let corps = form_urlencoded::Serializer::new(String::new())
        .extend_pairs(champs)
        .finish();
    let mut requete = state
        .http
        .request(methode, format!("{}{chemin}", stripe.api));
    if let Some(cle) = cle {
        requete = requete.header("idempotency-key", cle);
    }
    let reponse = requete
        .bearer_auth(&stripe.secret_key)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(corps)
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
        .map_err(|_| {
            tracing::warn!("Stripe injoignable");
            indisponible()
        })?;
    let statut = reponse.status();
    let json: serde_json::Value = reponse.json().await.unwrap_or_default();
    if !statut.is_success() {
        tracing::warn!("Stripe a refusé la requête");
        return Err(if statut.as_u16() == 404 {
            AppError::NotFound
        } else {
            indisponible()
        });
    }
    Ok(json)
}

/// Lit un objet chez Stripe.
async fn obtenir(
    state: &AppState,
    stripe: &StripeConfig,
    chemin: &str,
) -> AppResult<serde_json::Value> {
    api(state, stripe, reqwest::Method::GET, chemin, &[], None).await
}

/// Arrête un abonnement ou supprime un client chez Stripe. Une clé
/// d'idempotence n'a pas d'effet sur `DELETE` : en cas de refus, l'objet est
/// relu, et déjà arrêté ou supprimé vaut fait. Rend faux si Stripe ne connaît
/// pas l'objet (il vient du mode test ou d'un autre compte Stripe).
async fn effacer(
    state: &AppState,
    stripe: &StripeConfig,
    chemin: &str,
    cle: &str,
) -> AppResult<bool> {
    let methode = reqwest::Method::DELETE;
    if api(state, stripe, methode, chemin, &[], Some(cle))
        .await
        .is_ok()
    {
        return Ok(true);
    }
    let objet = match obtenir(state, stripe, chemin).await {
        Err(AppError::NotFound) => return Ok(false),
        lu => lu?,
    };
    if objet["deleted"].as_bool() == Some(true) || fini(etat_de(&objet)) {
        Ok(true)
    } else {
        Err(indisponible())
    }
}

fn indisponible() -> AppError {
    AppError::Unavailable(
        "Le paiement ne répond pas pour l'instant : réessaie dans quelques minutes.".into(),
    )
}

/// `POST /settings/abonnement/retracter` : rétractation dans les 14 jours
/// (distincte de la résiliation du portail). Rembourse au prorata la
/// dernière facture payée, puis coupe l'abonnement tout de suite. Un seul
/// remboursement, même en double clic : verrou en base (`retracte_le`), clé
/// d'idempotence chez Stripe, et le montant remboursé gardé
/// (`retractation_rembourse`) : si la résiliation échoue ensuite, un nouvel
/// essai ne refait qu'elle.
pub async fn retracter(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    let stripe = exiger(&state, &ctx).await?;
    let _seul = state.paiement.lock().await;
    let now = time::now();
    let compte = ctx.user.id;
    let ligne = lire(&state.db, compte).await?;
    let (true, Some(sub), Some(debut)) = (ligne.retractable(now), &ligne.abonnement, ligne.debut)
    else {
        ctx.flash_error(
            "Le délai de rétractation de 14 jours est passé, ou rien n'est à rétracter.",
        )
        .await?;
        return Ok(see_other("/settings/abonnement"));
    };
    let rembourse = match ligne.rembourse {
        Some(fait) => fait,
        None => {
            let pris = sqlx::query(
                "UPDATE abonnements SET retracte_le = ? WHERE compte_id = ? AND retracte_le IS NULL",
            )
            .bind(now)
            .bind(compte)
            .execute(&state.db)
            .await?
            .rows_affected()
                == 1;
            if !pris {
                ctx.flash_error("Ta rétractation est déjà en cours.")
                    .await?;
                return Ok(see_other("/settings/abonnement"));
            }
            match rembourser(&state, stripe, sub, debut, ligne.fin_periode, now).await {
                Ok(montant) => {
                    // Remboursé : le verrou ne retombe plus jamais.
                    sqlx::query(
                        "UPDATE abonnements SET retractation_rembourse = ? WHERE compte_id = ?",
                    )
                    .bind(montant)
                    .bind(compte)
                    .execute(&state.db)
                    .await?;
                    montant
                }
                Err(error) => {
                    // Rien n'est remboursé : le verrou tombe, un nouvel essai reprend.
                    sqlx::query("UPDATE abonnements SET retracte_le = NULL WHERE compte_id = ?")
                        .bind(compte)
                        .execute(&state.db)
                        .await?;
                    return Err(error);
                }
            }
        }
    };
    if arreter(&state, stripe, compte, sub, now).await.is_err() {
        tracing::warn!("rétractation remboursée, résiliation à refaire");
        ctx.flash_error(format!(
            "Remboursement fait ({}), mais l'abonnement n'a pas pu être arrêté : clique de nouveau sur « Me rétracter » dans quelques minutes.",
            euros(rembourse)
        ))
        .await?;
        return Ok(see_other("/settings/abonnement"));
    }
    tracing::info!("rétractation faite");
    ctx.flash_ok(format!(
        "Rétractation faite : {} remboursés sur ta carte, abonnement arrêté.",
        euros(rembourse)
    ))
    .await?;
    Ok(see_other("/settings/abonnement"))
}

/// Le paiement d'une facture. Depuis l'API 2025-03-31, il est dans
/// `payments` ; avant, sur la facture.
fn paiement_de(facture: &serde_json::Value) -> Option<&str> {
    facture["payments"]["data"][0]["payment"]["payment_intent"]
        .as_str()
        .or(facture["payment_intent"].as_str())
}

/// Le remboursement au prorata de la dernière facture payée : son montant.
async fn rembourser(
    state: &AppState,
    stripe: &StripeConfig,
    sub: &str,
    debut: i64,
    fin_periode: Option<i64>,
    now: i64,
) -> AppResult<i64> {
    let factures = api(
        state,
        stripe,
        reqwest::Method::GET,
        &format!("/v1/invoices?subscription={sub}&status=paid&limit=1&expand[]=data.payments"),
        &[],
        None,
    )
    .await?;
    let facture = &factures["data"][0];
    let paye = facture["amount_paid"].as_i64().unwrap_or(0);
    let paiement = paiement_de(facture);
    let rembourse = prorata(paye, debut, fin_periode.unwrap_or(debut), now);
    if rembourse > 0 {
        let Some(paiement) = paiement else {
            tracing::warn!("rétractation : paiement introuvable");
            return Err(indisponible());
        };
        let montant = rembourse.to_string();
        api(
            state,
            stripe,
            reqwest::Method::POST,
            "/v1/refunds",
            &[
                ("payment_intent", paiement),
                ("amount", montant.as_str()),
                ("reason", "requested_by_customer"),
                ("metadata[motif]", "retractation"),
            ],
            Some(&format!("retractation-remboursement-{sub}")),
        )
        .await?;
    }
    Ok(rembourse)
}

/// Coupe l'abonnement tout de suite chez Stripe, puis ici (le webhook
/// `customer.subscription.deleted` suivra ; la page le montre déjà).
async fn arreter(
    state: &AppState,
    stripe: &StripeConfig,
    compte: i64,
    sub: &str,
    now: i64,
) -> AppResult<()> {
    effacer(
        state,
        stripe,
        &format!("/v1/subscriptions/{sub}"),
        &format!("retractation-resiliation-{sub}"),
    )
    .await?;
    sqlx::query(
        "UPDATE abonnements SET statut = 'canceled', termine_le = ?1, maj_le = ?1
          WHERE compte_id = ?2",
    )
    .bind(now)
    .bind(compte)
    .execute(&state.db)
    .await?;
    Ok(())
}

/// « 3,25 € » pour 325 centimes.
fn euros(centimes: i64) -> String {
    format!("{},{:02} €", centimes / 100, centimes % 100)
}

// ---------------------------------------------------------------------
// Carte « Abonnement » (Réglages)
// ---------------------------------------------------------------------

#[derive(Template)]
#[template(path = "settings/_abonnement.html")]
pub struct Carte {
    /// Paiement allumé sur ce serveur (sinon : pas de bouton).
    pub paiement: bool,
    pub ecole: bool,
    pub actif: bool,
    pub palier: Option<String>,
    pub fin_periode: Option<String>,
    pub resilie: bool,
    pub paiement_refuse: bool,
    pub client: bool,
    /// Fin de l'essai à venir (compte personnel né d'une invitation).
    pub essai: Option<String>,
    pub lecture_seule: bool,
    pub paliers: Vec<&'static Palier>,
    /// Les trois niveaux, et vrai pour celui du compte.
    pub niveaux: Vec<(Niveau, bool)>,
    /// « Me rétracter » (14 jours), et sa date limite.
    pub retractable: Option<String>,
    pub demande: &'static str,
}

fn date(ts: i64) -> String {
    time::date_long(time::paris_date(ts))
}

impl Carte {
    pub async fn render_html(state: &AppState, ctx: &Ctx) -> AppResult<String> {
        let ligne = lire(&state.db, ctx.user.id).await?;
        let actif = actif(&ligne.statut);
        let client = ligne.client.is_some();
        let palier = state
            .config
            .stripe
            .as_ref()
            .zip(ligne.prix.as_deref())
            .and_then(|(s, p)| palier_du_prix(s, p))
            .map(Palier::label);
        Ok(Self {
            paiement: state.config.stripe.is_some(),
            ecole: ctx.user.organisation_id.is_some(),
            actif,
            palier,
            fin_periode: ligne.fin_periode.map(date),
            resilie: ligne.resilie,
            paiement_refuse: ligne.paiement_refuse_le.is_some() && actif,
            client,
            essai: ctx.essai.filter(|_| !ctx.lecture_seule && !actif).map(date),
            lecture_seule: ctx.lecture_seule,
            paliers: proposes(ctx.user.organisation_id.is_some()).collect(),
            niveaux: {
                let n = niveau(&state.db, ctx.user.id).await?;
                [Niveau::Basic, Niveau::Premium, Niveau::Ultra]
                    .into_iter()
                    .map(|m| (m, m == n))
                    .collect()
            },
            retractable: ligne
                .retractable(time::now())
                .then(|| ligne.debut.map(|d| date(d + RETRACTATION)))
                .flatten(),
            demande: DEMANDE_EXPRESSE,
        }
        .render()?)
    }
}

// ---------------------------------------------------------------------
// Console : `dashu abonnement etat <email>`
// ---------------------------------------------------------------------

pub async fn cli(args: &[&str]) -> anyhow::Result<()> {
    let usage = "usage : dashu abonnement etat <email> | dashu abonnement orphelins";
    if !matches!(args, ["etat", _] | ["orphelins"]) {
        anyhow::bail!(usage);
    }
    let env = crate::config::Env::load();
    let url = env
        .get("DATABASE_URL")
        .unwrap_or_else(|| "sqlite://dashu.db".into());
    let db = crate::db::connect(&url).await?;
    let texte = match args {
        ["etat", email] => etat(&db, email, StripeConfig::from_env(&env)?.is_some()).await,
        _ => orphelins(&db).await,
    };
    db.close().await;
    print!("{}", texte?);
    Ok(())
}

/// Le texte de `dashu abonnement etat` : ce que le support doit savoir, sans
/// rien de la carte (Stripe la garde).
pub async fn etat(db: &SqlitePool, email: &str, paiement: bool) -> anyhow::Result<String> {
    use std::fmt::Write;
    let ligne: Option<(i64, Option<i64>)> =
        sqlx::query_as("SELECT id, organisation_id FROM users WHERE email = ? COLLATE NOCASE")
            .bind(email.trim())
            .fetch_optional(db)
            .await?;
    let Some((id, organisation)) = ligne else {
        anyhow::bail!("aucun compte {}", email.trim());
    };
    let a = lire(db, id).await?;
    let essai = crate::essai::fin(db, id).await?;
    let iso = |ts: Option<i64>| {
        ts.map_or("—".to_string(), |ts| {
            time::paris(ts).format("%Y-%m-%d %H:%M").to_string()
        })
    };
    let genre = match (organisation, ecole(db, id).await?) {
        (None, _) => "personnel".to_string(),
        (Some(o), Ecole::Fermee) => format!("école n° {o}, sans options Premium"),
        (Some(o), _) => format!("école n° {o}, options Premium ouvertes"),
    };
    let lecture_seule = if crate::essai::termine(paiement, essai, time::now()) {
        format!("oui (depuis le {})", iso(essai))
    } else if essai.is_some() && !paiement {
        "non (compte invité, paiement fermé)".into()
    } else if essai.is_some() {
        format!("non (essai jusqu'au {})", iso(essai))
    } else {
        "non".into()
    };
    let mut out = String::new();
    let _ = writeln!(out, "Compte n° {id} : {}", email.trim());
    let _ = writeln!(out, "Type : {genre}");
    let _ = writeln!(
        out,
        "Client Stripe : {}",
        a.client.as_deref().unwrap_or("—")
    );
    let _ = writeln!(out, "État : {}", a.statut);
    let _ = writeln!(out, "Prix : {}", a.prix.as_deref().unwrap_or("—"));
    let _ = writeln!(out, "Fin de période : {}", iso(a.fin_periode));
    let _ = writeln!(
        out,
        "Résilié à l'échéance : {}",
        if a.resilie { "oui" } else { "non" }
    );
    let _ = writeln!(out, "Terminé le : {}", iso(a.termine_le));
    let _ = writeln!(out, "Paiement refusé le : {}", iso(a.paiement_refuse_le));
    let _ = writeln!(out, "Lecture seule : {lecture_seule}");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_valide_invalide_et_trop_vieille() {
        let corps = br#"{"id":"evt_1"}"#;
        let entete = signer("whsec_test", 1000, corps);
        assert_eq!(
            verifier_signature(&entete, corps, "whsec_test", 1000),
            Ok(())
        );
        assert_eq!(
            verifier_signature(&entete, corps, "whsec_test", 1300),
            Ok(())
        );
        assert_eq!(
            verifier_signature(&entete, corps, "whsec_test", 1301),
            Err("signature trop vieille")
        );
        assert_eq!(
            verifier_signature(&entete, corps, "autre", 1000),
            Err("signature invalide")
        );
        assert_eq!(
            verifier_signature(&entete, br#"{"id":"evt_2"}"#, "whsec_test", 1000),
            Err("signature invalide")
        );
        // Plusieurs v1 (rotation du secret) : une seule bonne suffit.
        let deux = entete.replace("v1=", "v1=00,v1=");
        assert_eq!(verifier_signature(&deux, corps, "whsec_test", 1000), Ok(()));
        for faux in ["", "t=abc,v1=00", "v1=00", "t=1000"] {
            assert!(
                verifier_signature(faux, corps, "whsec_test", 1000).is_err(),
                "{faux}"
            );
        }
    }

    #[test]
    fn etats_actifs_et_termines() {
        for s in ["active", "trialing", "past_due"] {
            assert!(actif(s) && !termine(s), "{s}");
        }
        for s in ["canceled", "unpaid", "incomplete_expired"] {
            assert!(!actif(s) && termine(s), "{s}");
        }
        assert!(!actif("incomplete") && !termine("incomplete"));
    }

    #[test]
    fn prorata_des_jours_non_utilises() {
        const J: i64 = 24 * 3600;
        // 30 jours payés 400 centimes : rétractation au bout de 3 jours pile.
        assert_eq!(prorata(400, 0, 30 * J, 3 * J), 360);
        // Un jour entamé compte : 3 jours et une seconde = 4 jours utilisés.
        assert_eq!(prorata(400, 0, 30 * J, 3 * J + 1), 346);
        // Le jour même : un jour utilisé.
        assert_eq!(prorata(400, 0, 30 * J, 10), 386);
        // Jamais négatif, jamais plus que payé.
        assert_eq!(prorata(400, 0, 30 * J, 40 * J), 0);
        assert_eq!(prorata(0, 0, 30 * J, J), 0);
        // Période vide (données absentes) : rien à rembourser.
        assert_eq!(prorata(400, 0, 0, 10), 0);
    }

    #[test]
    fn ecole_au_mois_seulement() {
        assert_eq!(proposes(false).count(), 4);
        assert!(proposes(true).all(|p| !p.annuel));
        assert_eq!(proposes(true).count(), 2);
        assert_eq!(euros(346), "3,46 €");
    }

    #[test]
    fn niveau_et_droits() {
        use Niveau::*;
        assert_eq!([Basic, Premium, Ultra].map(Niveau::go), [2, 5, 10]);
        assert_eq!(
            [Basic, Premium, Ultra].map(Niveau::api),
            [false, true, true]
        );
        assert_eq!(
            [Basic, Premium, Ultra].map(Niveau::ultra),
            [false, false, true]
        );
        for n in [Basic, Premium, Ultra] {
            assert_eq!(Niveau::du_code(n.code()), n);
        }
        assert_eq!(Niveau::du_code("inconnu"), Basic);
        assert_eq!(PALIERS[2].label(), "Ultra, au mois");
    }

    #[test]
    fn hex_refuse_le_mal_forme() {
        assert_eq!(hex("0aff"), Some(vec![0x0a, 0xff]));
        assert_eq!(hex("0af"), None);
        assert_eq!(hex("zz"), None);
        assert_eq!(hex("é0"), None);
    }
}
