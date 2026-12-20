//! Abonnement payant par Stripe (décision de Rémi du 20 déc. 2026) : Checkout
//! hébergé, portail client et webhook signé. Aucune donnée de carte ici.
//!
//! * Éteint sans `STRIPE_SECRET_KEY` ou sans `PAIEMENT_ACTIF=1`
//!   (`config::StripeConfig`) : pas de bouton, le webhook répond 404.
//! * Paliers : 2, 5 et 10 Go, au mois ou à l'année. Les prix ne vivent que
//!   dans Stripe ; le code ne connaît que leurs identifiants (`STRIPE_PRIX_*`).
//! * Un abonnement actif lève la lecture seule de fin d'essai (`essai::fin`) et
//!   pose le quota du palier ; fini ou impayé, le compte repasse en lecture
//!   seule. Rien n'est jamais supprimé.
//! * Comptes d'école : rien, sauf si l'école a les options Premium
//!   (`organisations.options_premium`, avenant signé). Alors les modules
//!   réservés (Mémoire, connecteur et API ; jamais 1Life) sont montrés grisés
//!   avec « Passer à Premium », et le compte peut s'abonner. raccourci :
//!   l'abonnement ne relève que le quota (si le palier donne plus), il
//!   **n'ouvre pas encore** les modules ; à ouvrir quand l'API et le connecteur
//!   seront restreints à l'espace personnel (exigence d'Antoine, 20 déc.).
//!   Un compte d'école ne passe jamais en lecture seule par l'abonnement.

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

/// Un palier : son code (formulaire), son stockage, sa période, la variable
/// qui donne son prix Stripe.
pub struct Palier {
    pub code: &'static str,
    pub go: i64,
    pub annuel: bool,
    pub env: &'static str,
}

impl Palier {
    pub fn label(&self) -> String {
        format!(
            "{} Go, {}",
            self.go,
            if self.annuel {
                "à l'année"
            } else {
                "au mois"
            }
        )
    }

    fn octets(&self) -> i64 {
        self.go * 1024 * 1024 * 1024
    }
}

/// Les six paliers, dans l'ordre de `StripeConfig::prix`.
pub const PALIERS: [Palier; 6] = [
    Palier {
        code: "2go-mois",
        go: 2,
        annuel: false,
        env: "STRIPE_PRIX_2GO_MOIS",
    },
    Palier {
        code: "2go-an",
        go: 2,
        annuel: true,
        env: "STRIPE_PRIX_2GO_AN",
    },
    Palier {
        code: "5go-mois",
        go: 5,
        annuel: false,
        env: "STRIPE_PRIX_5GO_MOIS",
    },
    Palier {
        code: "5go-an",
        go: 5,
        annuel: true,
        env: "STRIPE_PRIX_5GO_AN",
    },
    Palier {
        code: "10go-mois",
        go: 10,
        annuel: false,
        env: "STRIPE_PRIX_10GO_MOIS",
    },
    Palier {
        code: "10go-an",
        go: 10,
        annuel: true,
        env: "STRIPE_PRIX_10GO_AN",
    },
];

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

// ---------------------------------------------------------------------
// Qui est concerné
// ---------------------------------------------------------------------

/// Place du compte face à l'abonnement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ecole {
    /// Compte personnel : page Abonnement, lecture seule à la fin.
    Aucune,
    /// Compte d'une école sans options Premium : rien ne change.
    Fermee,
    /// Compte d'une école avec options Premium (avenant signé).
    Ouverte { abonne: bool },
}

impl Ecole {
    /// Le compte a la page Abonnement et peut payer.
    pub fn concerne(self) -> bool {
        self != Self::Fermee
    }
}

pub async fn ecole(db: impl SqliteExecutor<'_>, user: i64) -> sqlx::Result<Ecole> {
    let (organisation, options, abonne): (bool, bool, bool) = sqlx::query_as(
        "SELECT u.organisation_id IS NOT NULL,
                coalesce(o.options_premium, 0) = 1,
                coalesce(a.statut IN ('active', 'trialing', 'past_due'), 0)
           FROM users u
           LEFT JOIN organisations o ON o.id = u.organisation_id
           LEFT JOIN abonnements a ON a.compte_id = u.id
          WHERE u.id = ?",
    )
    .bind(user)
    .fetch_optional(db)
    .await?
    .unwrap_or((false, false, false));
    Ok(match (organisation, options) {
        (false, _) => Ecole::Aucune,
        (true, false) => Ecole::Fermee,
        (true, true) => Ecole::Ouverte { abonne },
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
}

impl Ligne {
    /// « Me rétracter » : abonnement actif, commencé il y a moins de
    /// [`RETRACTATION`] secondes.
    pub fn retractable(&self, now: i64) -> bool {
        actif(&self.statut)
            && self.abonnement.is_some()
            && self.debut.is_some_and(|d| now - d < RETRACTATION)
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
);

pub async fn lire(db: &SqlitePool, user: i64) -> sqlx::Result<Ligne> {
    let row: Option<LigneBrute> = sqlx::query_as(
        "SELECT client_stripe, statut, prix, fin_periode, resilie_fin_periode, termine_le,
                paiement_refuse_le, abonnement_stripe, debut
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
        |(client, statut, prix, fin_periode, resilie, termine_le, refuse, abonnement, debut)| {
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
            }
        },
    ))
}

/// Le palier d'un prix Stripe, s'il est l'un des six configurés.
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
        Err(error) => {
            tracing::error!(%error, id = %evenement.id, genre = %evenement.genre, "webhook Stripe");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Un événement, une transaction : l'id d'abord (rejoué : rien), puis l'effet.
async fn traiter(state: &AppState, stripe: &StripeConfig, e: &Evenement) -> sqlx::Result<()> {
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
        tracing::info!(id = %e.id, "événement Stripe déjà traité");
        return Ok(());
    }
    let o = &e.data.object;
    match e.genre.as_str() {
        "checkout.session.completed" => session_payee(&mut tx, o, now).await?,
        "customer.subscription.created"
        | "customer.subscription.updated"
        | "customer.subscription.deleted" => {
            let defaut = state
                .config
                .files
                .as_ref()
                .map_or(crate::config::DEFAULT_QUOTA_BYTES, |f| {
                    f.default_quota_bytes
                });
            abonnement_change(&mut tx, stripe, o, e.created, now, defaut).await?;
        }
        "invoice.payment_failed" => {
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
    tx.commit().await
}

/// Le compte d'un événement, s'il existe et peut s'abonner.
async fn compte_concerne(db: &mut SqliteConnection, compte: i64) -> sqlx::Result<bool> {
    let existe: Option<i64> = sqlx::query_scalar("SELECT id FROM users WHERE id = ?")
        .bind(compte)
        .fetch_optional(&mut *db)
        .await?;
    Ok(existe.is_some() && ecole(&mut *db, compte).await?.concerne())
}

/// `checkout.session.completed` : relie le client Stripe au compte
/// (`client_reference_id`, posé par [`payer`]).
async fn session_payee(
    db: &mut SqliteConnection,
    o: &serde_json::Value,
    now: i64,
) -> sqlx::Result<()> {
    let compte = o["client_reference_id"]
        .as_str()
        .and_then(|c| c.parse::<i64>().ok());
    let (Some(compte), Some(client)) = (compte, o["customer"].as_str()) else {
        return Ok(());
    };
    if !compte_concerne(db, compte).await? {
        tracing::warn!(
            compte,
            "paiement Stripe d'un compte qui ne peut pas s'abonner : ignoré"
        );
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO abonnements (compte_id, client_stripe, abonnement_stripe, maj_le)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (compte_id) DO UPDATE SET
           client_stripe = excluded.client_stripe,
           abonnement_stripe = coalesce(excluded.abonnement_stripe, abonnement_stripe),
           maj_le = excluded.maj_le",
    )
    .bind(compte)
    .bind(client)
    .bind(o["subscription"].as_str())
    .bind(now)
    .execute(&mut *db)
    .await?;
    Ok(())
}

/// `customer.subscription.*` : l'état, le palier, la fin de période ; puis
/// le quota du palier si l'abonnement est actif.
async fn abonnement_change(
    db: &mut SqliteConnection,
    stripe: &StripeConfig,
    o: &serde_json::Value,
    cree: i64,
    now: i64,
    defaut: u64,
) -> sqlx::Result<()> {
    let (Some(client), Some(statut)) = (o["customer"].as_str(), o["status"].as_str()) else {
        return Ok(());
    };
    // Le compte : la métadonnée posée par `payer` (l'événement peut arriver
    // avant `checkout.session.completed`), sinon le client déjà connu.
    let compte = match o["metadata"]["compte"]
        .as_str()
        .and_then(|c| c.parse::<i64>().ok())
    {
        Some(compte) => Some(compte),
        None => {
            sqlx::query_scalar("SELECT compte_id FROM abonnements WHERE client_stripe = ?")
                .bind(client)
                .fetch_optional(&mut *db)
                .await?
        }
    };
    let Some(compte) = compte else {
        tracing::warn!("abonnement Stripe d'un client inconnu : ignoré");
        return Ok(());
    };
    if !compte_concerne(db, compte).await? {
        tracing::warn!(
            compte,
            "abonnement Stripe d'un compte qui ne peut pas s'abonner : ignoré"
        );
        return Ok(());
    }
    // Depuis l'API 2025-03-31, la fin de période est sur l'élément.
    let element = &o["items"]["data"][0];
    let prix = element["price"]["id"].as_str();
    let fin = element["current_period_end"]
        .as_i64()
        .or(o["current_period_end"].as_i64());
    let termine_le = termine(statut).then(|| o["ended_at"].as_i64().unwrap_or(now));
    let applique = sqlx::query(
        "INSERT INTO abonnements (compte_id, client_stripe, abonnement_stripe, statut, prix,
                                  fin_periode, resilie_fin_periode, termine_le, evenement_le, maj_le,
                                  debut)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT (compte_id) DO UPDATE SET
           client_stripe = excluded.client_stripe,
           abonnement_stripe = excluded.abonnement_stripe,
           statut = excluded.statut,
           prix = excluded.prix,
           fin_periode = excluded.fin_periode,
           resilie_fin_periode = excluded.resilie_fin_periode,
           termine_le = excluded.termine_le,
           paiement_refuse_le = CASE WHEN excluded.statut = 'active' THEN NULL
                                     ELSE paiement_refuse_le END,
           evenement_le = excluded.evenement_le,
           maj_le = excluded.maj_le,
           debut = coalesce(excluded.debut, debut)
         WHERE abonnements.evenement_le <= excluded.evenement_le",
    )
    .bind(compte)
    .bind(client)
    .bind(o["id"].as_str())
    .bind(statut)
    .bind(prix)
    .bind(fin)
    .bind(o["cancel_at_period_end"].as_bool().unwrap_or(false))
    .bind(termine_le)
    .bind(cree)
    .bind(now)
    .bind(o["start_date"].as_i64())
    .execute(&mut *db)
    .await?
    .rows_affected();
    if applique == 0 {
        tracing::info!(
            compte,
            "événement Stripe plus ancien que l'état connu : ignoré"
        );
        return Ok(());
    }
    if !actif(statut) {
        // Fin : lecture seule (`essai::fin`), quota inchangé, rien de supprimé.
        return Ok(());
    }
    let Some(palier) = prix.and_then(|p| palier_du_prix(stripe, p)) else {
        tracing::warn!(compte, "prix Stripe inconnu : quota inchangé");
        return Ok(());
    };
    let (email, propre, organisation): (String, Option<i64>, bool) = sqlx::query_as(
        "SELECT email, quota_bytes, organisation_id IS NOT NULL FROM users WHERE id = ?",
    )
    .bind(compte)
    .fetch_one(&mut *db)
    .await?;
    let actuel = propre.unwrap_or(i64::try_from(defaut).unwrap_or(i64::MAX));
    // Une école garde son plafond s'il est plus haut que le palier.
    let cible = if organisation {
        actuel.max(palier.octets())
    } else {
        palier.octets()
    };
    if Some(cible) != propre {
        crate::files::quota::write_cap(db, compte, &email, propre, Some(cible)).await?;
    }
    Ok(())
}

// ---------------------------------------------------------------------
// Checkout et portail
// ---------------------------------------------------------------------

/// Le compte peut payer : paiement allumé et compte concerné, sinon 404.
async fn exiger<'a>(state: &'a AppState, ctx: &Ctx) -> AppResult<&'a StripeConfig> {
    let stripe = state.config.stripe.as_ref().ok_or(AppError::NotFound)?;
    if !ecole(&state.db, ctx.user.id).await?.concerne() {
        return Err(AppError::NotFound);
    }
    Ok(stripe)
}

/// Appelle l'API de Stripe (formulaire) et rend l'adresse de la page
/// hébergée, si elle est bien chez Stripe (`prefixe`).
async fn page_stripe(
    state: &AppState,
    stripe: &StripeConfig,
    chemin: &str,
    champs: &[(&str, &str)],
    prefixe: &str,
) -> AppResult<String> {
    let json = api(state, stripe, reqwest::Method::POST, chemin, champs).await?;
    json["url"]
        .as_str()
        .filter(|url| url.starts_with(prefixe))
        .map(String::from)
        .ok_or_else(indisponible)
}

#[derive(Deserialize)]
pub struct PayerForm {
    palier: String,
    /// La case « début immédiat » (obligatoire).
    demande: Option<String>,
}

/// `POST /settings/abonnement/payer` : une Checkout Session (abonnement), le
/// compte en `client_reference_id` et en métadonnée, l'adresse pré-remplie.
pub async fn payer(
    ctx: Ctx,
    State(state): State<AppState>,
    Form(form): Form<PayerForm>,
) -> AppResult<Response> {
    let stripe = exiger(&state, &ctx).await?;
    let ecole = ctx.user.organisation_id.is_some();
    let i = PALIERS
        .iter()
        .position(|p| p.code == form.palier && proposes(ecole).any(|q| q.code == p.code))
        .ok_or_else(|| AppError::BadRequest("Palier inconnu.".into()))?;
    if form.demande.is_none() {
        ctx.flash_error("Coche la case : ton abonnement commence tout de suite.")
            .await?;
        return Ok(see_other("/settings/abonnement"));
    }
    let ligne = lire(&state.db, ctx.user.id).await?;
    if actif(&ligne.statut) {
        ctx.flash_error("Tu es déjà abonné : change de palier depuis « Gérer mon abonnement ».")
            .await?;
        return Ok(see_other("/settings/abonnement"));
    }
    sqlx::query("INSERT INTO abonnement_demandes (compte_id, palier, demande_le) VALUES (?, ?, ?)")
        .bind(ctx.user.id)
        .bind(PALIERS[i].code)
        .bind(time::now())
        .execute(&state.db)
        .await?;
    let compte = ctx.user.id.to_string();
    let succes = format!("{}/settings/abonnement?paiement=ok", state.config.base_url);
    let retour = format!("{}/settings/abonnement", state.config.base_url);
    let mut champs = vec![
        ("mode", "subscription"),
        ("line_items[0][price]", stripe.prix[i].as_str()),
        ("line_items[0][quantity]", "1"),
        ("client_reference_id", compte.as_str()),
        ("metadata[compte]", compte.as_str()),
        ("subscription_data[metadata][compte]", compte.as_str()),
        ("success_url", succes.as_str()),
        ("cancel_url", retour.as_str()),
        ("locale", "fr"),
    ];
    // Un client déjà connu (réabonnement) : pas de second client Stripe.
    match &ligne.client {
        Some(client) => champs.push(("customer", client.as_str())),
        None => champs.push(("customer_email", ctx.user.email.as_str())),
    }
    let url = page_stripe(
        &state,
        stripe,
        "/v1/checkout/sessions",
        &champs,
        "https://checkout.stripe.com/",
    )
    .await?;
    Ok(see_other(&url))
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
    let retour = format!("{}/settings/abonnement", state.config.base_url);
    let url = page_stripe(
        &state,
        stripe,
        "/v1/billing_portal/sessions",
        &[
            ("customer", client.as_str()),
            ("return_url", retour.as_str()),
        ],
        "https://billing.stripe.com/",
    )
    .await?;
    Ok(see_other(&url))
}

/// Appel à l'API de Stripe : le JSON de la réponse, ou `Unavailable`.
async fn api(
    state: &AppState,
    stripe: &StripeConfig,
    methode: reqwest::Method,
    chemin: &str,
    champs: &[(&str, &str)],
) -> AppResult<serde_json::Value> {
    let corps = form_urlencoded::Serializer::new(String::new())
        .extend_pairs(champs)
        .finish();
    let reponse = state
        .http
        .request(methode, format!("{}{chemin}", stripe.api))
        .bearer_auth(&stripe.secret_key)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(corps)
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
        .map_err(|error| {
            tracing::warn!(%error, chemin, "Stripe injoignable");
            indisponible()
        })?;
    let statut = reponse.status();
    let json: serde_json::Value = reponse.json().await.unwrap_or_default();
    if !statut.is_success() {
        tracing::warn!(%statut, chemin, erreur = %json["error"]["message"], "Stripe a refusé");
        return Err(indisponible());
    }
    Ok(json)
}

fn indisponible() -> AppError {
    AppError::Unavailable(
        "Le paiement ne répond pas pour l'instant : réessaie dans quelques minutes.".into(),
    )
}

/// `POST /settings/abonnement/retracter` : rétractation dans les 14 jours
/// (distincte de la résiliation du portail). Rembourse au prorata la
/// dernière facture payée, puis coupe l'abonnement tout de suite.
pub async fn retracter(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    let stripe = exiger(&state, &ctx).await?;
    let now = time::now();
    let ligne = lire(&state.db, ctx.user.id).await?;
    let (true, Some(sub), Some(debut)) = (ligne.retractable(now), &ligne.abonnement, ligne.debut)
    else {
        ctx.flash_error(
            "Le délai de rétractation de 14 jours est passé, ou rien n'est à rétracter.",
        )
        .await?;
        return Ok(see_other("/settings/abonnement"));
    };
    let factures = api(
        &state,
        stripe,
        reqwest::Method::GET,
        &format!("/v1/invoices?subscription={sub}&status=paid&limit=1&expand[]=data.payments"),
        &[],
    )
    .await?;
    let facture = &factures["data"][0];
    let paye = facture["amount_paid"].as_i64().unwrap_or(0);
    // Depuis l'API 2025-03-31, le paiement est dans `payments` ; avant, sur la facture.
    let paiement = facture["payments"]["data"][0]["payment"]["payment_intent"]
        .as_str()
        .or(facture["payment_intent"].as_str());
    let fin = ligne.fin_periode.unwrap_or(debut);
    let rembourse = prorata(paye, debut, fin, now);
    if rembourse > 0 {
        let Some(paiement) = paiement else {
            tracing::warn!(compte = ctx.user.id, "rétractation : paiement introuvable");
            return Err(indisponible());
        };
        let montant = rembourse.to_string();
        api(
            &state,
            stripe,
            reqwest::Method::POST,
            "/v1/refunds",
            &[
                ("payment_intent", paiement),
                ("amount", montant.as_str()),
                ("reason", "requested_by_customer"),
                ("metadata[motif]", "retractation"),
            ],
        )
        .await?;
    }
    api(
        &state,
        stripe,
        reqwest::Method::DELETE,
        &format!("/v1/subscriptions/{sub}"),
        &[],
    )
    .await?;
    // Le webhook `customer.subscription.deleted` suivra ; l'état change
    // déjà ici pour que la page le montre.
    sqlx::query(
        "UPDATE abonnements SET statut = 'canceled', termine_le = ?1, retracte_le = ?1, maj_le = ?1
          WHERE compte_id = ?2",
    )
    .bind(now)
    .bind(ctx.user.id)
    .execute(&state.db)
    .await?;
    tracing::info!(compte = ctx.user.id, rembourse, "rétractation");
    ctx.flash_ok(format!(
        "Rétractation faite : {} remboursés sur ta carte, abonnement arrêté.",
        euros(rembourse)
    ))
    .await?;
    Ok(see_other("/settings/abonnement"))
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
    let ["etat", email] = args else {
        anyhow::bail!("usage : dashu abonnement etat <email>");
    };
    let env = crate::config::Env::load();
    let url = env
        .get("DATABASE_URL")
        .unwrap_or_else(|| "sqlite://dashu.db".into());
    let db = crate::db::connect(&url).await?;
    let texte = etat(&db, email).await;
    db.close().await;
    print!("{}", texte?);
    Ok(())
}

/// Le texte de `dashu abonnement etat` : ce que le support doit savoir, sans
/// rien de la carte (Stripe la garde).
pub async fn etat(db: &SqlitePool, email: &str) -> anyhow::Result<String> {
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
    let lecture_seule = if crate::essai::termine(essai, time::now()) {
        format!("oui (depuis le {})", iso(essai))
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
        assert_eq!(proposes(false).count(), 6);
        assert!(proposes(true).all(|p| !p.annuel));
        assert_eq!(proposes(true).count(), 3);
        assert_eq!(euros(346), "3,46 €");
    }

    #[test]
    fn hex_refuse_le_mal_forme() {
        assert_eq!(hex("0aff"), Some(vec![0x0a, 0xff]));
        assert_eq!(hex("0af"), None);
        assert_eq!(hex("zz"), None);
        assert_eq!(hex("é0"), None);
    }
}
