//! Inviter quelqu'un, et le parrainage qui en résulte.
//!
//! 1. `GET`/`POST /inviter` (tout compte connecté, sauf un compte d'école
//!    pendant le pilote : 404, voir [`pilote_ecole`]) : un champ
//!    d'adresse. La réponse est **la même** que l'adresse ait déjà un compte,
//!    une invitation en attente ou aucun des deux : personne ne sonde qui est
//!    inscrit (ou d'une école), et rien ne part dans ces cas : une ligne
//!    **leurre** (adresse vide) compte alors dans les plafonds comme une vraie
//!    invitation, pour que ni le compteur « en attente » ni le plafond du jour
//!    ne bougent différemment selon l'adresse. Seule exception, tout aussi
//!    muette : le même compte peut renvoyer une fois son invitation à la même
//!    adresse ([`PAR_ADRESSE`]) ; les deux liens marchent, un seul sert.
//!    Seuls les plafonds se disent, et aucun ne dépend de l'adresse : les
//!    [`COUPONS`] du compte qui invite, les places de Survol ([`PLACES`]) et les
//!    envois du jour de l'instance. L'administrateur n'a que le dernier.
//!    Un coupon est pris par une invitation en attente, puis par le compte
//!    qu'elle a créé ; sans réponse, il revient après 14 jours.
//! 2. Le jeton (64 hexadécimaux, 14 jours) n'existe en clair que dans le
//!    courriel ; la base n'a que son empreinte (`invitations`). Le courriel part
//!    en tâche de fond, après la réponse.
//! 3. `GET /invitation/confirmer?t=` vérifie sans consommer (les messageries
//!    ouvrent les liens avant la personne) ; `POST` consomme le jeton et crée
//!    un compte **personnel** à l'adresse invitée, avec `parraine_par`. La
//!    ligne de l'invitation disparaît avec l'usage. Par Google : le jeton passe
//!    par la session et le retour de Google le consomme si l'adresse vérifiée
//!    par Google est celle de l'invitation (`inscrire_google`).
//! 4. L'invitation peut porter un groupe (« L'inviter aussi dans ») : le compte
//!    créé trouve l'invitation à cet espace sur son Accueil, jamais membre
//!    d'office. Le droit d'y inviter est relu à l'envoi et à la création
//!    ([`inviter_au_groupe`]) ; perdu entre-temps, le compte naît sans elle.
//!    Une adresse déjà inscrite n'est pas invitée au groupe, et rien ne le dit.
//!
//! Le compte n'est créé que par ce jeton : l'adresse n'est autorisée
//! (`allowed_emails`) qu'à l'instant de la création, jamais à l'invitation.

use askama::Template;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Deserialize;
use sqlx::SqlitePool;
use tower_sessions::Session;

use crate::AppState;
use crate::auth::password;
use crate::auth::session::{Ctx, Shell, sign_in};
use crate::auth::tokens::hash;
use crate::courrier::{Echec, Rang, gabarits};
use crate::rejoindre::{lien_mort, message, prive};
use crate::web::{self, AppError, AppResult, csrf, see_other};

/// Personnes qu'un compte peut inviter, en tout (décision de Rémi du 29 déc. 2026).
pub const COUPONS: i64 = 3;
/// Comptes hors école que Survol accueille par invitation, celles en attente
/// comprises : le disque du serveur est petit.
pub const PLACES: i64 = 30;
/// Longueur du petit mot joint à l'invitation (celle que garde `gabarits::nettoyer`).
const MOT_MAX: usize = 100;
/// Invitations valables d'un compte à une même adresse : la première et un renvoi.
pub const PAR_ADRESSE: i64 = 2;
/// Validité d'une invitation, et durée de garde de l'adresse invitée.
pub const VALIDITE: i64 = 14 * 24 * 3600;
/// Clé de session du jeton, entre le bouton « Continuer avec Google » et le
/// retour de Google.
pub const SESSION: &str = "invitation";

/// La réponse du formulaire, quelle que soit l'adresse.
const NEUTRE: &str =
    "Si cette adresse peut être invitée, un e-mail vient de partir. Il est valable 14 jours.";
const SANS_COUPON: &str = "Tes 3 coupons sont pris. Un coupon envoyé revient après 14 jours si la personne ne crée pas son compte.";
const COMPLET: &str = "Survol est complet pour l'instant : les invitations reprendront quand il y aura de la place. Tes coupons restent à toi.";
const MOT_REFUSE: &str =
    "Ton petit mot : 100 caractères au plus, sans lien, numéro de téléphone ni insulte.";
const TROP_PAR_INSTANCE: &str =
    "Beaucoup d'invitations sont parties aujourd'hui sur Survol : réessaie demain.";
const ADRESSE_INVALIDE: &str = "Cette adresse e-mail n'est pas valable.";
const GROUPE_REFUSE: &str = "Tu ne peux pas inviter dans ce groupe : choisis-en un autre.";
const FERME: &str = "Les inscriptions ne sont pas ouvertes sur ce serveur.";

/// Ce qu'a donné une demande d'invitation.
#[derive(Debug, PartialEq, Eq)]
pub enum Demande {
    /// Une ligne est créée : le jeton en clair, à mettre dans le courriel.
    Creee(String),
    /// Adresse déjà inscrite, déjà invitée il y a moins de 14 jours (par un autre
    /// compte, ou deux fois par celui-ci), ou d'une école : une ligne leurre (adresse vide) prend la
    /// place d'une invitation, rien ne part, et la réponse ne le dit pas.
    Neutre,
    SansCoupon,
    /// Plus de place sur Survol.
    Complet,
    /// Le plafond de l'instance (un cinquième des envois du jour).
    Instance,
}

/// Invitations de toute l'instance par 24 heures : un cinquième du plafond
/// d'envois (`SMTP_MAX_PER_DAY`), pour que les invitations ne mangent pas les
/// courriels de connexion. Au moins une.
pub fn plafond_instance(max_par_jour: u32) -> i64 {
    i64::from(max_par_jour / 5).max(1)
}

/// Les plafonds et les doublons se décident dans la requête même qui insère :
/// deux demandes simultanées ne dépassent aucun plafond, et une même adresse
/// n'est invitée que par un compte à la fois. Le même compte peut la réinviter
/// une fois ([`PAR_ADRESSE`]) : les deux lignes comptent dans les plafonds.
/// Adresse déjà inscrite, invitée par un autre compte, déjà réinvitée ou d'une
/// école : la même ligne est écrite, avec une adresse vide (le leurre) ;
/// `RETURNING` rend l'adresse écrite, vide ou non.
pub async fn demander(
    db: &SqlitePool,
    invitant: i64,
    email: &str,
    now: i64,
    par_instance: i64,
) -> sqlx::Result<Demande> {
    let clair = csrf::random_token();
    let domaine = email.rsplit_once('@').map_or("", |(_, d)| d);
    let ecrite: Option<String> = sqlx::query_scalar(
        "INSERT INTO invitations (token_hash, invitant_id, email, created_at, expires_at)
         SELECT ?1, ?2,
                CASE WHEN EXISTS (SELECT 1 FROM invitations WHERE email = ?3 AND expires_at > ?4
                                                                AND invitant_id != ?2)
                       OR (SELECT COUNT(*) FROM invitations
                            WHERE email = ?3 AND expires_at > ?4 AND invitant_id = ?2) >= ?10
                       OR EXISTS (SELECT 1 FROM users WHERE email = ?3)
                       OR EXISTS (SELECT 1 FROM organisation_domaines WHERE domaine = ?8)
                     THEN '' ELSE ?3 END,
                ?4, ?5
          WHERE (EXISTS (SELECT 1 FROM users WHERE id = ?2 AND is_admin = 1)
                 OR ((SELECT COUNT(*) FROM users WHERE parraine_par = ?2)
                     + (SELECT COUNT(*) FROM invitations
                         WHERE invitant_id = ?2 AND expires_at > ?4) < ?6
                     AND (SELECT COUNT(*) FROM users WHERE organisation_id IS NULL)
                     + (SELECT COUNT(*) FROM invitations WHERE expires_at > ?4) < ?7))
            AND (SELECT COUNT(*) FROM invitations
                  WHERE created_at > ?4 - 86400) < ?9
         RETURNING email",
    )
    .bind(hash(&clair))
    .bind(invitant)
    .bind(email)
    .bind(now)
    .bind(now + VALIDITE)
    .bind(COUPONS)
    .bind(PLACES)
    .bind(domaine)
    .bind(par_instance)
    .bind(PAR_ADRESSE)
    .fetch_optional(db)
    .await?;
    match ecrite {
        Some(adresse) if adresse.is_empty() => return Ok(Demande::Neutre),
        Some(_) => return Ok(Demande::Creee(clair)),
        None => {}
    }
    // Aucune ligne : un plafond. Lequel ne dépend pas de l'adresse.
    let carnet = carnet(db, invitant, now).await?;
    Ok(if carnet.admin {
        Demande::Instance
    } else if carnet.libres() == 0 {
        Demande::SansCoupon
    } else if carnet.complet {
        Demande::Complet
    } else {
        Demande::Instance
    })
}

/// Les coupons d'un compte.
#[derive(sqlx::FromRow)]
struct Carnet {
    /// L'administrateur invite sans coupon.
    admin: bool,
    /// Comptes créés par ses invitations.
    utilises: i64,
    /// Invitations en attente, leurres compris.
    envoyes: i64,
    /// Plus de place sur Survol.
    complet: bool,
}

impl Carnet {
    fn libres(&self) -> i64 {
        (COUPONS - self.utilises - self.envoyes).max(0)
    }
}

async fn carnet(db: &SqlitePool, user: i64, now: i64) -> sqlx::Result<Carnet> {
    sqlx::query_as(
        "SELECT is_admin AS admin,
                (SELECT COUNT(*) FROM users WHERE parraine_par = ?1) AS utilises,
                (SELECT COUNT(*) FROM invitations
                  WHERE invitant_id = ?1 AND expires_at > ?2) AS envoyes,
                (SELECT COUNT(*) FROM users WHERE organisation_id IS NULL)
                + (SELECT COUNT(*) FROM invitations WHERE expires_at > ?2) >= ?3 AS complet
           FROM users WHERE id = ?1",
    )
    .bind(user)
    .bind(now)
    .bind(PLACES)
    .fetch_one(db)
    .await
}

/// Un compte né d'une invitation a 30 jours d'essai gratuit (`essai`), qui ne
/// finissent que paiement ouvert.
fn fin_d_essai(now: i64) -> i64 {
    now + crate::essai::JOURS * 24 * 3600
}

/// Qui invite, tel que le courriel le dit : « Prénom Nom (@nom) », ou ce qui
/// existe des deux, ou « Quelqu'un ». Nettoyé : c'est du texte d'un tiers. Un
/// prénom ou un nom qui ferait un lien ([`gabarits::cliquable`]) ne part pas.
pub fn presentation(prenom: &str, nom: &str, username: Option<&str>) -> String {
    let noms = gabarits::nettoyer(&format!("{prenom} {nom}"));
    match (
        noms.is_empty() || gabarits::cliquable(&noms),
        username.map(arobase),
    ) {
        (false, Some(a)) => format!("{noms} ({a})"),
        (false, None) => noms,
        (true, Some(a)) => a,
        (true, None) => "Quelqu'un".into(),
    }
}

/// « @nom ». S'il ressemble à une adresse web, un signe invisible (U+2060) suit
/// chaque point : il se lit pareil, et les messageries n'en font pas un lien.
fn arobase(username: &str) -> String {
    let nom = format!("@{}", gabarits::nettoyer(username));
    if gabarits::cliquable(&nom) {
        nom.replace('.', ".\u{2060}")
    } else {
        nom
    }
}

/// Pose le groupe choisi sur l'invitation créée, et sur celle d'avant si c'est
/// un renvoi : les deux liens mènent au même. Sans choix, un renvoi garde le
/// groupe d'avant. Rend son nom, pour le courriel ; `None` sans groupe, ou si
/// l'invitant ne peut plus y inviter.
async fn poser_le_groupe(
    db: &SqlitePool,
    invitant: i64,
    email: &str,
    choisi: Option<i64>,
    now: i64,
) -> AppResult<Option<String>> {
    let posees: Vec<Option<i64>> = sqlx::query_scalar(
        "UPDATE invitations
            SET space_id = coalesce(?1, (SELECT a.space_id FROM invitations a
                                          WHERE a.email = ?2 AND a.invitant_id = ?3
                                            AND a.expires_at > ?4 AND a.space_id IS NOT NULL
                                          LIMIT 1))
          WHERE email = ?2 AND invitant_id = ?3 AND expires_at > ?4
         RETURNING space_id",
    )
    .bind(choisi)
    .bind(email)
    .bind(invitant)
    .bind(now)
    .fetch_all(db)
    .await?;
    let Some(pose) = posees.into_iter().flatten().next() else {
        return Ok(None);
    };
    let ouverts = crate::spaces::ou_inviter(db, invitant).await?;
    Ok(ouverts
        .into_iter()
        .find_map(|(id, nom)| (id == pose).then_some(nom)))
}

/// Envoie le courriel d'une invitation créée. Quand rien ne part (plafond
/// d'envoi, relais en panne), l'adresse est effacée de la ligne, qui devient
/// un leurre : elle ne bloque pas l'adresse 14 jours pour rien, et les
/// compteurs ne bougent pas (la personne qui invite a vu la même réponse).
///
/// Un renvoi ne coupe pas le premier lien : le relais peut livrer l'un ou l'autre
/// en retard. Les deux vont à la même boîte, et [`consommer`] n'en laisse servir qu'un.
#[allow(clippy::too_many_arguments)]
async fn envoyer(
    state: &AppState,
    now: i64,
    email: &str,
    clair: &str,
    invitant: &str,
    court: &str,
    groupe: Option<&str>,
    mot: &str,
) -> Result<(), Echec> {
    let base = &state.config.base_url;
    let lien = format!("{base}/invitation/confirmer?t={clair}");
    let rendu = gabarits::invitation(
        base,
        invitant,
        groupe,
        mot,
        court,
        &lien,
        now + VALIDITE,
        state.config.stripe.is_some(),
    );
    let resultat = match state
        .courrier
        .reserver(&state.db, now, email, Rang::Invitation)
        .await
    {
        Ok(()) => state.courrier.transmettre(email, rendu).await.1,
        Err(echec) => Err(echec),
    };
    if resultat.is_err() {
        sqlx::query("UPDATE invitations SET email = '', space_id = NULL WHERE token_hash = ?")
            .bind(hash(clair))
            .execute(&state.db)
            .await?;
    }
    resultat
}

/// L'invitation en exemple (Réglages › Instance) : le vrai message, envoyé à
/// `email` seul. Le lien n'a aucun jeton valable et rien n'est écrit dans
/// `invitations` ; les plafonds et le journal des envois sont ceux des autres.
pub async fn envoyer_exemple(state: &AppState, now: i64, email: &str) -> Result<(), Echec> {
    let base = &state.config.base_url;
    let mut rendu = gabarits::invitation(
        base,
        "Camille Durand (@camille.d)",
        None,
        "",
        "@camille.d",
        &format!("{base}/invitation/confirmer?t=exemple"),
        now + VALIDITE,
        state.config.stripe.is_some(),
    );
    rendu.objet = format!("Exemple : {}", rendu.objet);
    state
        .courrier
        .envoyer(&state.db, now, email, Rang::Invitation, rendu)
        .await
}

/// Pendant le pilote, un compte d'école n'invite personne sur Survol. Les autres
/// invitations ne passent pas ici et ne changent pas : la personne référente
/// invite les classes (« Gérer l'école »), chacun invite dans ses espaces.
///
/// raccourci : tout compte d'école, référente comprise ; à lever après le pilote.
fn pilote_ecole(ctx: &Ctx) -> AppResult<()> {
    if ctx.user.organisation_id.is_some() {
        return Err(AppError::NotFound);
    }
    Ok(())
}

#[derive(Template)]
#[template(path = "invitation/inviter.html")]
struct InviterPage {
    shell: Shell,
    /// Rien ne peut partir : le motif, sans formulaire.
    ferme: Option<&'static str>,
    en_attente: i64,
    /// Ses coupons, dans l'ordre : utilisés, envoyés, libres. Vide pour
    /// l'administrateur, qui n'en a pas besoin.
    coupons: Vec<&'static str>,
    libres: i64,
    /// Où l'inviter aussi : numéro et nom.
    groupes: Vec<(i64, String)>,
}

/// `GET /inviter`
pub async fn page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    pilote_ecole(&ctx)?;
    let carnet = carnet(&state.db, ctx.user.id, crate::time::now()).await?;
    let ferme = if !crate::essai::peut_inviter(state.config.stripe.is_some(), ctx.essai) {
        Some(crate::essai::SANS_INVITATION)
    } else if state.config.from_env.allowed_emails {
        Some(FERME)
    } else if !state.courrier.configure() {
        Some(
            "L'envoi d'e-mails n'est pas réglé sur ce serveur : on ne peut pas inviter pour l'instant.",
        )
    } else if !carnet.admin && carnet.libres() == 0 {
        Some(SANS_COUPON)
    } else if !carnet.admin && carnet.complet {
        Some(COMPLET)
    } else {
        None
    };
    let coupons = if carnet.admin {
        Vec::new()
    } else {
        let mut etats = vec!["Coupon utilisé"; carnet.utilises as usize];
        etats.extend(vec!["Coupon envoyé"; carnet.envoyes as usize]);
        etats.resize(COUPONS as usize, "Coupon libre");
        etats
    };
    Ok(web::html(InviterPage {
        shell: ctx.shell("settings").await?,
        ferme,
        en_attente: carnet.envoyes,
        coupons,
        libres: carnet.libres(),
        groupes: crate::spaces::ou_inviter(&state.db, ctx.user.id).await?,
    }))
}

#[derive(Deserialize)]
pub struct InviterForm {
    email: String,
    /// Le numéro du groupe ; vide : aucun.
    #[serde(default)]
    groupe: String,
    /// Un petit mot, dans l'e-mail seulement : il n'est gardé nulle part.
    #[serde(default)]
    mot: String,
}

/// `POST /inviter` : la protection CSRF est celle de tout `POST` connecté.
pub async fn inviter(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<InviterForm>,
) -> AppResult<Response> {
    pilote_ecole(&ctx)?;
    let retour = || see_other("/inviter");
    // Paiement ouvert, un compte en essai n'invite pas (pas de chaîne de comptes
    // gratuits) : le refus ne dépend pas de l'adresse, donc ne dit rien d'elle.
    if !crate::essai::peut_inviter(state.config.stripe.is_some(), ctx.essai) {
        ctx.flash_error(crate::essai::SANS_INVITATION).await?;
        return Ok(retour());
    }
    if state.config.from_env.allowed_emails || !state.courrier.configure() {
        return Ok(retour());
    }
    let Some(email) = crate::organisations::adresse_canonique(&form.email) else {
        ctx.flash_error(ADRESSE_INVALIDE).await?;
        return Ok(retour());
    };
    // Texte libre envoyé à un inconnu : ni lien, ni téléphone, ni insulte.
    let mot = gabarits::nettoyer(&form.mot);
    if form.mot.trim().chars().count() > MOT_MAX
        || gabarits::cliquable(&mot)
        || crate::mots::interdit(&mot)
    {
        ctx.flash_error(MOT_REFUSE).await?;
        return Ok(retour());
    }
    // Groupe choisi : le droit d'y inviter et le plafond des invitations à un
    // groupe (`noms`) se vérifient ici, avant de regarder l'adresse.
    let groupe = match form.groupe.as_str() {
        "" => None,
        choisi => {
            let ouverts = crate::spaces::ou_inviter(&state.db, ctx.user.id).await?;
            let Some((id, _)) = ouverts.iter().find(|(id, _)| id.to_string() == choisi) else {
                ctx.flash_error(GROUPE_REFUSE).await?;
                return Ok(retour());
            };
            if !crate::noms::recherche_permise(&state.db, ctx.user.id).await? {
                ctx.flash_error(crate::noms::RECHERCHES_EPUISEES).await?;
                return Ok(retour());
            }
            Some(*id)
        }
    };
    let now = crate::time::now();
    // Lu avant la demande : le temps de réponse ne dit rien de l'adresse.
    let username = crate::noms::reglages(&state.db, ctx.user.id).await?.0;
    let par_instance = plafond_instance(state.config.smtp.as_ref().map_or(0, |s| s.max_per_day));
    match demander(&state.db, ctx.user.id, &email, now, par_instance).await? {
        Demande::SansCoupon => ctx.flash_error(SANS_COUPON).await?,
        Demande::Complet => ctx.flash_error(COMPLET).await?,
        Demande::Instance => ctx.flash_error(TROP_PAR_INSTANCE).await?,
        Demande::Neutre => ctx.flash_ok(NEUTRE).await?,
        Demande::Creee(clair) => {
            let invitant = presentation(
                &ctx.user.first_name,
                &ctx.user.last_name,
                username.as_deref(),
            );
            let court = match &username {
                Some(nom) => arobase(nom),
                None => invitant.clone(),
            };
            let moi = ctx.user.id;
            ctx.flash_ok(NEUTRE).await?;
            // Après la réponse : le délai du relais ne dit rien de l'adresse.
            tokio::spawn(async move {
                let groupe = poser_le_groupe(&state.db, moi, &email, groupe, now)
                    .await
                    .unwrap_or_else(|error| {
                        signaler(error);
                        None
                    });
                let groupe = groupe.as_deref();
                let envoi = envoyer(&state, now, &email, &clair, &invitant, &court, groupe, &mot);
                if let Err(echec) = envoi.await {
                    // Jamais l'adresse : seulement le code court.
                    tracing::warn!(code = echec.code(), "invitation : courriel non envoyé");
                }
            });
        }
    }
    Ok(retour())
}

/// Une invitation à un groupe qui rate ne bloque ni le courriel ni le compte.
fn signaler(error: AppError) {
    if let AppError::Internal(error) = error {
        tracing::warn!(error = %error, "invitation : groupe laissé de côté");
    }
}

// ---------------------------------------------------------------- Inscription

#[derive(Template)]
#[template(path = "invitation/confirmer.html")]
struct ConfirmerPage<'a> {
    csrf: &'a str,
    email: &'a str,
    jeton: &'a str,
    username: &'a str,
    google: bool,
    /// Paiement ouvert : l'essai a une fin (`essai`).
    paiement: bool,
    error: Option<&'a str>,
    partage: bool,
}

#[derive(Deserialize)]
pub struct JetonQuery {
    t: String,
}

/// L'adresse d'un jeton valable (ni inconnu, ni expiré) : 404 sinon, le même
/// pour tous les cas. Ne consomme rien.
async fn adresse_du_jeton(db: &SqlitePool, clair: &str, now: i64) -> AppResult<String> {
    if !crate::courrier::jetons::forme_valable(clair) {
        return Err(AppError::NotFound);
    }
    sqlx::query_scalar(
        "SELECT email FROM invitations WHERE token_hash = ? AND expires_at > ? AND email != ''",
    )
    .bind(hash(clair))
    .bind(now)
    .fetch_optional(db)
    .await?
    .ok_or(AppError::NotFound)
}

/// `GET /invitation/confirmer?t=`
pub async fn confirmer_page(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<JetonQuery>,
) -> AppResult<Response> {
    ouvert(&state)?;
    let email = match adresse_du_jeton(&state.db, &query.t, crate::time::now()).await {
        Err(AppError::NotFound) => return lien_mort(&state, &session).await,
        autre => autre?,
    };
    let csrf = crate::auth::csrf_anonyme(&session).await?;
    let username = crate::noms::proposer(&state.db, &email).await?;
    Ok(prive(
        StatusCode::OK,
        web::html(ConfirmerPage {
            csrf: &csrf,
            email: &email,
            jeton: &query.t,
            username: &username,
            google: state.google.is_some(),
            paiement: state.config.stripe.is_some(),
            error: None,
            partage: false,
        }),
    ))
}

#[derive(Deserialize)]
pub struct ConfirmerForm {
    t: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    password2: String,
    #[serde(default)]
    username: String,
    /// Cases à cocher : présentes (« on ») seulement si cochées.
    adulte: Option<String>,
    cgu: Option<String>,
    /// « Ordinateur partagé » (`auth::partage`).
    partage: Option<String>,
}

/// Le jeton ne sert qu'à un serveur dont la liste des adresses est en base
/// (comme le lien d'une école) : sinon le compte ne pourrait pas se connecter.
fn ouvert(state: &AppState) -> AppResult<()> {
    if state.config.from_env.allowed_emails {
        return Err(AppError::Unavailable(FERME.into()));
    }
    Ok(())
}

/// `POST /invitation/confirmer` : consomme le jeton et crée le compte dans la
/// même transaction. Le mot de passe est haché avant (Argon2 est lent).
pub async fn confirmer(
    State(state): State<AppState>,
    session: Session,
    axum::Form(form): axum::Form<ConfirmerForm>,
) -> AppResult<Response> {
    let now = crate::time::now();
    let email = adresse_du_jeton(&state.db, &form.t, now).await?;
    ouvert(&state)?;
    let nom = crate::noms::a_la_creation(&state.db, &form.username, &email).await?;
    let erreur = if form.adulte.is_none() || form.cgu.is_none() {
        Some("Coche les deux cases pour continuer.")
    } else if form.password.chars().count() < password::MIN_LENGTH {
        Some("Le mot de passe doit faire au moins 12 caractères.")
    } else if form.password != form.password2 {
        Some("Les deux mots de passe ne correspondent pas.")
    } else {
        nom.as_ref().err().copied()
    };
    let formulaire = async |erreur: &str| -> AppResult<Response> {
        // Le jeton n'est pas touché : la personne corrige et renvoie.
        let csrf = crate::auth::csrf_anonyme(&session).await?;
        Ok(prive(
            StatusCode::BAD_REQUEST,
            web::html(ConfirmerPage {
                csrf: &csrf,
                email: &email,
                jeton: &form.t,
                username: &form.username,
                google: state.google.is_some(),
                paiement: state.config.stripe.is_some(),
                error: Some(erreur),
                partage: form.partage.is_some(),
            }),
        ))
    };
    if let Some(erreur) = erreur {
        return formulaire(erreur).await;
    }
    let hash_mdp = password::hash(form.password.clone()).await?;
    let nom = nom.expect("un refus du nom a déjà renvoyé la page");

    let mut tx = state.db.begin().await?;
    // Écriture d'abord : deux confirmations simultanées ne réussissent pas
    // toutes les deux.
    let Some((email, parrain, groupe)) = consommer(&mut tx, &form.t, now).await? else {
        return Err(AppError::NotFound);
    };
    // Le jeton reçu par courriel prouve l'adresse. Il n'est pas consommé.
    if crate::empreintes::refusee(&mut tx, &email, now).await? {
        return Ok(message(
            StatusCode::OK,
            crate::empreintes::TITRE,
            crate::empreintes::REFUS,
            false,
        ));
    }
    let cree = sqlx::query(
        // `session_epoch` au hasard : voir `auth::set_password`.
        "INSERT INTO users (email, password_hash, created_at, session_epoch,
                            adult_confirmed_at, terms_accepted_at, parraine_par,
                            essai_jusqu_au)
         VALUES (?, ?, ?, 1 + abs(random() % 1000000000000), ?, ?, ?, ?)",
    )
    .bind(&email)
    .bind(&hash_mdp)
    .bind(now)
    .bind(now)
    .bind(now)
    .bind(parrain)
    .bind(fin_d_essai(now))
    .execute(&mut *tx)
    .await;
    let user = match cree {
        Ok(done) => done.last_insert_rowid(),
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            return Ok(message(
                StatusCode::OK,
                "Compte existant",
                "Ce compte existe déjà : connecte-toi.",
                true,
            ));
        }
        Err(error) => return Err(error.into()),
    };
    // Nom pris à l'instant : la transaction s'annule, le jeton reste valable.
    if !crate::noms::poser_a_la_creation(&mut tx, user, &nom, &form.username).await? {
        // La page se refait sur d'autres connexions : celle-ci se libère d'abord.
        tx.rollback().await?;
        return formulaire(crate::noms::REFUS).await;
    }
    crate::instance::allow(&mut *tx, &email, None).await?;
    tx.commit().await?;
    let paiement = state.config.stripe.is_some();
    inviter_au_groupe(&state.db, paiement, parrain, groupe, user, now)
        .await
        .unwrap_or_else(signaler);

    tracing::info!("compte créé par une invitation");
    sign_in(&state, &session, user, form.partage.is_some()).await?;
    let app = crate::appli::connexion::suite(&session).await?;
    Ok(see_other(app.unwrap_or("/")))
}

/// Le compte `user` vient de naître d'une invitation qui portait un groupe : il
/// y est invité, à lui d'accepter. Rien si l'invitant ne peut plus y inviter
/// (espace archivé, supprimé, plus à lui), s'il ne peut plus inviter sur Survol
/// (suspendu, retiré, essai ou abonnement fini, comme `POST /inviter`), ou si
/// la base refuse (autre école, blocage).
async fn inviter_au_groupe(
    db: &SqlitePool,
    paiement: bool,
    invitant: i64,
    groupe: Option<i64>,
    user: i64,
    now: i64,
) -> AppResult<()> {
    let Some(groupe) = groupe else {
        return Ok(());
    };
    let actif: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users u JOIN allowed_emails a ON a.email = u.email
                         WHERE u.id = ? AND u.suspended_at IS NULL)",
    )
    .bind(invitant)
    .fetch_one(db)
    .await?;
    if !actif || !crate::essai::peut_inviter(paiement, crate::essai::fin(db, invitant).await?) {
        return Ok(());
    }
    let ouverts = crate::spaces::ou_inviter(db, invitant).await?;
    if !ouverts.iter().any(|(id, _)| *id == groupe) {
        return Ok(());
    }
    let invite = sqlx::query(
        "INSERT INTO space_invitations (space_id, user_id, invited_by, created_at)
         VALUES (?, ?, ?, ?)",
    )
    .bind(groupe)
    .bind(user)
    .bind(invitant)
    .bind(now)
    .execute(db)
    .await;
    match invite {
        Err(error) if !crate::organisations::refus_de_la_base(&error) => Err(error.into()),
        _ => Ok(()),
    }
}

/// Consomme le jeton, une seule fois : l'adresse, l'invitant et le groupe, ou `None` s'il
/// est inconnu, expiré, déjà pris, un leurre, ou d'une adresse devenue celle
/// d'une école (son compte bloquerait `/rejoindre` et Microsoft). La ligne est
/// effacée avec l'usage, et celle d'un renvoi aussi : son lien meurt et son
/// coupon revient.
async fn consommer(
    db: &mut sqlx::SqliteConnection,
    clair: &str,
    now: i64,
) -> sqlx::Result<Option<(String, i64, Option<i64>)>> {
    if !crate::courrier::jetons::forme_valable(clair) {
        return Ok(None);
    }
    let pris: Option<(String, i64, Option<i64>)> = sqlx::query_as(
        "DELETE FROM invitations
          WHERE token_hash = ? AND expires_at > ? AND email != ''
            AND NOT EXISTS (SELECT 1 FROM organisation_domaines
                             WHERE domaine = substr(email, instr(email, '@') + 1))
         RETURNING email, invitant_id, space_id",
    )
    .bind(hash(clair))
    .bind(now)
    .fetch_optional(&mut *db)
    .await?;
    if let Some((email, ..)) = &pris {
        sqlx::query("DELETE FROM invitations WHERE email = ?")
            .bind(email)
            .execute(db)
            .await?;
    }
    Ok(pris)
}

/// `POST /invitation/google` : les cases cochées, puis le départ chez Google.
/// Le jeton reste dans la session ; il n'est consommé qu'au retour.
pub async fn google(
    State(state): State<AppState>,
    session: Session,
    axum::Form(form): axum::Form<ConfirmerForm>,
) -> AppResult<Response> {
    let email = adresse_du_jeton(&state.db, &form.t, crate::time::now()).await?;
    ouvert(&state)?;
    if state.google.is_none() {
        return Err(AppError::NotFound);
    }
    if form.adulte.is_none() || form.cgu.is_none() {
        let csrf = crate::auth::csrf_anonyme(&session).await?;
        return Ok(prive(
            StatusCode::BAD_REQUEST,
            web::html(ConfirmerPage {
                csrf: &csrf,
                email: &email,
                jeton: &form.t,
                username: &form.username,
                google: true,
                paiement: state.config.stripe.is_some(),
                error: Some("Coche les deux cases pour continuer."),
                partage: form.partage.is_some(),
            }),
        ));
    }
    session.insert(SESSION, form.t).await?;
    Ok(see_other(if form.partage.is_some() {
        "/auth/google?partage=on"
    } else {
        "/auth/google"
    }))
}

/// Au retour de Google : si la session porte un jeton d'invitation et que
/// Google a vérifié **la même adresse**, le compte personnel est créé ici
/// (consommation du jeton et création dans une transaction), puis la
/// connexion se poursuit comme pour tout compte Google. Rend `true` si le
/// compte vient d'être créé. Sans jeton valable ou avec une autre adresse, rien
/// n'est écrit et le jeton reste intact.
pub async fn inscrire_google(
    db: &SqlitePool,
    paiement: bool,
    clair: &str,
    email: &str,
    sub: &str,
) -> sqlx::Result<bool> {
    let now = crate::time::now();
    let mut tx = db.begin().await?;
    let Some((adresse, parrain, groupe)) = consommer(&mut tx, clair, now).await? else {
        return Ok(false);
    };
    // Une autre adresse chez Google : la transaction s'annule, le jeton reste.
    if adresse != email {
        return Ok(false);
    }
    // La suite du retour de Google le dit à la personne (`auth::google`).
    if crate::empreintes::refusee(&mut tx, email, now).await? {
        return Ok(false);
    }
    let cree = sqlx::query(
        "INSERT INTO users (email, google_sub, created_at, session_epoch,
                            adult_confirmed_at, terms_accepted_at, parraine_par,
                            essai_jusqu_au)
         VALUES (?, ?, ?, 1 + abs(random() % 1000000000000), ?, ?, ?, ?)",
    )
    .bind(email)
    .bind(sub)
    .bind(now)
    .bind(now)
    .bind(now)
    .bind(parrain)
    .bind(fin_d_essai(now))
    .execute(&mut *tx)
    .await;
    let user = match cree {
        Ok(done) => done.last_insert_rowid(),
        // Un compte existe déjà à cette adresse : connexion ordinaire.
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => return Ok(false),
        Err(error) => return Err(error),
    };
    crate::instance::allow(&mut *tx, email, None).await?;
    tx.commit().await?;
    inviter_au_groupe(db, paiement, parrain, groupe, user, now)
        .await
        .unwrap_or_else(signaler);
    tracing::info!("compte créé par une invitation, avec Google");
    Ok(true)
}

/// Efface les invitations expirées (adresse comprise), et rend leur nombre ;
/// efface aussi l'adresse invitée qui a maintenant un compte.
/// Lancée chaque heure (`main.rs`).
pub async fn purger(db: &SqlitePool, now: i64) -> sqlx::Result<u64> {
    // Compte créé autrement (école, Microsoft) : l'adresse part aussi, la ligne reste un leurre.
    sqlx::query(
        "UPDATE invitations SET email = '', space_id = NULL
          WHERE email != '' AND EXISTS (SELECT 1 FROM users WHERE users.email = invitations.email)",
    )
    .execute(db)
    .await?;
    Ok(sqlx::query("DELETE FROM invitations WHERE expires_at < ?")
        .bind(now)
        .execute(db)
        .await?
        .rows_affected())
}

/// Combien de comptes ce compte a parrainés (pour lui seul).
pub async fn compter(db: &SqlitePool, user: i64) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE parraine_par = ?")
        .bind(user)
        .fetch_one(db)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plafond d'instance qui ne gêne pas.
    const GRAND: i64 = 1000;

    async fn base(nom: &str) -> (SqlitePool, std::path::PathBuf) {
        let path =
            std::env::temp_dir().join(format!("dashu-parrainage-{nom}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = crate::db::connect(&format!("sqlite://{}", path.display()))
            .await
            .unwrap();
        for sql in [
            "INSERT INTO users (id, email, created_at) VALUES (1, 'a@x.test', 0)",
            "INSERT INTO users (id, email, created_at) VALUES (2, 'b@x.test', 0)",
        ] {
            sqlx::query(sql).execute(&db).await.unwrap();
        }
        (db, path)
    }

    #[test]
    fn la_presentation_dit_ce_qui_existe_et_nettoie() {
        assert_eq!(
            presentation("Alice", "Martin", Some("alice.m")),
            "Alice Martin (@alice.m)"
        );
        assert_eq!(presentation("Alice", "", None), "Alice");
        assert_eq!(presentation("", "", Some("alice.m")), "@alice.m");
        assert_eq!(presentation(" ", "", None), "Quelqu'un");
        // Un nom ne crée ni saut de ligne ni en-tête.
        assert_eq!(presentation("Al\r\nBcc: x", "M", None), "Al Bcc: x M");
        // Ni lien : le prénom et le nom s'effacent, le @nom reste lisible.
        for (prenom, nom) in [
            ("faux-survol.dev", ""),
            ("Va sur", "https://faux"),
            ("Appelle", "08 99 12 34 56"),
        ] {
            assert_eq!(presentation(prenom, nom, Some("al")), "@al");
            assert_eq!(presentation(prenom, nom, None), "Quelqu'un");
        }
        assert_eq!(
            presentation("Alice", "", Some("faux.survol.dev")),
            "Alice (@faux.\u{2060}survol.\u{2060}dev)"
        );
    }

    #[tokio::test]
    async fn les_coupons_les_places_et_les_adresses() {
        let (db, path) = base("plafonds").await;
        let now = 1_800_000_000;
        // 3 en tout, puis refus, le lendemain aussi.
        for n in 0..COUPONS {
            let r = demander(&db, 1, &format!("p{n}@y.test"), now, GRAND)
                .await
                .unwrap();
            assert!(matches!(r, Demande::Creee(_)), "{n} : {r:?}");
        }
        for quand in [now, now + 86_401] {
            assert_eq!(
                demander(&db, 1, "p9@y.test", quand, GRAND).await.unwrap(),
                Demande::SansCoupon
            );
        }
        // Le plafond est celui du compte : un autre invite sans gêne.
        assert!(matches!(
            demander(&db, 2, "q@y.test", now, GRAND).await.unwrap(),
            Demande::Creee(_)
        ));
        // Une adresse déjà invitée par un autre compte : neutre, un leurre est écrit.
        assert_eq!(
            demander(&db, 2, "p0@y.test", now, GRAND).await.unwrap(),
            Demande::Neutre
        );
        // Un compte existant : neutre aussi.
        assert_eq!(
            demander(&db, 2, "a@x.test", now, GRAND).await.unwrap(),
            Demande::Neutre
        );
        // Après 14 jours, les coupons reviennent et la même adresse aussi ; un
        // compte créé en garde un pour toujours.
        let plus_tard = now + VALIDITE + 1;
        sqlx::query(
            "INSERT INTO users (id, email, created_at, parraine_par) VALUES (3, 'f@y.test', 0, 1)",
        )
        .execute(&db)
        .await
        .unwrap();
        for attendu in [true, true, false] {
            let r = demander(&db, 1, "p0@y.test", plus_tard, GRAND)
                .await
                .unwrap();
            assert_eq!(matches!(r, Demande::Creee(_)), attendu, "{r:?}");
        }
        // Survol plein : 3 comptes, 2 invitations en attente, le reste en
        // comptes ordinaires. Un compte d'école n'y prend pas de place.
        for sql in [
            "INSERT INTO organisations (id, nom, created_at) VALUES (1, 'E', 0)".to_string(),
            "INSERT INTO users (email, created_at, organisation_id) VALUES ('e@e.test', 0, 1)"
                .to_string(),
            format!(
                "WITH RECURSIVE t(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM t WHERE i < {})
                 INSERT INTO users (email, created_at) SELECT 'plein' || i || '@y.test', 0 FROM t",
                PLACES - 6
            ),
        ] {
            sqlx::query(&sql).execute(&db).await.unwrap();
        }
        assert!(matches!(
            demander(&db, 2, "dernier@y.test", plus_tard, GRAND)
                .await
                .unwrap(),
            Demande::Creee(_)
        ));
        assert_eq!(
            demander(&db, 2, "trop@y.test", plus_tard, GRAND)
                .await
                .unwrap(),
            Demande::Complet
        );
        // L'administrateur n'a ni coupon ni place à attendre.
        sqlx::query("UPDATE users SET is_admin = 1 WHERE id = 1")
            .execute(&db)
            .await
            .unwrap();
        assert!(matches!(
            demander(&db, 1, "trop@y.test", plus_tard, GRAND)
                .await
                .unwrap(),
            Demande::Creee(_)
        ));
        db.close().await;
        let _ = std::fs::remove_file(&path);
    }

    /// Le comportement de `RETURNING` sur un `INSERT … SELECT` : une ligne
    /// écrite la rend, une sélection vide ne rend rien (et n'écrit rien).
    #[tokio::test]
    async fn returning_rend_la_ligne_ecrite_et_rien_si_la_selection_est_vide() {
        let (db, path) = base("returning").await;
        let rendu: Option<String> = sqlx::query_scalar(
            "INSERT INTO invitations (token_hash, invitant_id, email, created_at, expires_at)
             SELECT 'h1', 1, 'r@y.test', 0, 9 WHERE 1 = 1 RETURNING email",
        )
        .fetch_optional(&db)
        .await
        .unwrap();
        assert_eq!(rendu.as_deref(), Some("r@y.test"));
        let vide: Option<String> = sqlx::query_scalar(
            "INSERT INTO invitations (token_hash, invitant_id, email, created_at, expires_at)
             SELECT 'h2', 1, 'r2@y.test', 0, 9 WHERE 1 = 0 RETURNING email",
        )
        .fetch_optional(&db)
        .await
        .unwrap();
        assert_eq!(vide, None);
        let lignes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM invitations")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(lignes, 1);
        db.close().await;
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn un_cas_neutre_ecrit_un_leurre_qui_compte_dans_les_plafonds() {
        let (db, path) = base("leurre").await;
        let now = 1_800_000_000;
        sqlx::query("INSERT INTO organisations (id, nom, created_at) VALUES (1, 'E', 0)")
            .execute(&db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO organisation_domaines VALUES (1, 'ecole.test')")
            .execute(&db)
            .await
            .unwrap();
        let compteur = async || -> (i64, i64, i64) {
            sqlx::query_as(
                "SELECT COUNT(*), COUNT(*) FILTER (WHERE email = ''),
                        COUNT(*) FILTER (WHERE email != '') FROM invitations",
            )
            .fetch_one(&db)
            .await
            .unwrap()
        };
        // Adresse inscrite, adresse d'école, vraie adresse : trois lignes, le
        // même compteur ; seule la vraie rend un jeton.
        assert_eq!(
            demander(&db, 1, "a@x.test", now, GRAND).await.unwrap(),
            Demande::Neutre
        );
        assert_eq!(
            demander(&db, 1, "eleve@ecole.test", now, GRAND)
                .await
                .unwrap(),
            Demande::Neutre
        );
        assert!(matches!(
            demander(&db, 1, "n@y.test", now, GRAND).await.unwrap(),
            Demande::Creee(_)
        ));
        assert_eq!(compteur().await, (3, 2, 1));
        // Une adresse déjà invitée par une autre personne : leurre aussi.
        assert_eq!(
            demander(&db, 2, "n@y.test", now, GRAND).await.unwrap(),
            Demande::Neutre
        );
        assert_eq!(compteur().await, (4, 3, 1));
        // Un leurre n'est pas un lien : il ne se consomme pas.
        let mut tx = db.begin().await.unwrap();
        let rien = consommer(&mut tx, &"0".repeat(64), now).await.unwrap();
        assert!(rien.is_none());
        db.close().await;
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn un_compte_renvoie_une_seule_fois_meme_en_simultane() {
        let (db, path) = base("renvoi").await;
        let now = 1_800_000_000;
        let demande = || demander(&db, 1, "n@y.test", now, GRAND);
        let (a, b, c, d) = tokio::join!(demande(), demande(), demande(), demande());
        let creees = [a, b, c, d]
            .into_iter()
            .filter(|r| matches!(r.as_ref().unwrap(), Demande::Creee(_)))
            .count();
        assert_eq!(creees, 2);
        // Un renvoi et un leurre prennent chacun un coupon ; il n'en reste pas.
        assert_eq!(demande().await.unwrap(), Demande::SansCoupon);
        // Les deux premières expirées, l'adresse peut être réinvitée.
        assert!(matches!(
            demander(&db, 1, "n@y.test", now + VALIDITE + 1, GRAND)
                .await
                .unwrap(),
            Demande::Creee(_)
        ));
        db.close().await;
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn un_compte_cree_autrement_fait_effacer_l_adresse_invitee() {
        let (db, path) = base("autrement").await;
        let now = 1_800_000_000;
        demander(&db, 1, "n@y.test", now, GRAND).await.unwrap();
        demander(&db, 1, "autre@y.test", now, GRAND).await.unwrap();
        sqlx::query("INSERT INTO users (id, email, created_at) VALUES (3, 'N@y.test', 0)")
            .execute(&db)
            .await
            .unwrap();
        assert_eq!(purger(&db, now).await.unwrap(), 0);
        let adresses: Vec<String> =
            sqlx::query_scalar("SELECT email FROM invitations ORDER BY email")
                .fetch_all(&db)
                .await
                .unwrap();
        assert_eq!(adresses, ["", "autre@y.test"]);
        db.close().await;
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn le_plafond_de_l_instance_se_dit_sans_dependre_de_l_adresse() {
        let (db, path) = base("instance").await;
        let now = 1_800_000_000;
        assert_eq!(plafond_instance(250), 50);
        assert_eq!(plafond_instance(3), 1);
        for (invitant, adresse) in [(1, "a1@y.test"), (2, "a2@y.test")] {
            assert!(matches!(
                demander(&db, invitant, adresse, now, 2).await.unwrap(),
                Demande::Creee(_)
            ));
        }
        // Une adresse inscrite ou une nouvelle : même refus.
        for adresse in ["a@x.test", "nouvelle@y.test"] {
            assert_eq!(
                demander(&db, 1, adresse, now, 2).await.unwrap(),
                Demande::Instance
            );
        }
        db.close().await;
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn la_consommation_refuse_une_adresse_devenue_celle_d_une_ecole() {
        let (db, path) = base("domaine").await;
        let now = 1_800_000_000;
        let Demande::Creee(jeton) = demander(&db, 1, "e@ecole.test", now, GRAND).await.unwrap()
        else {
            panic!("invitation non créée");
        };
        sqlx::query("INSERT INTO organisations (id, nom, created_at) VALUES (1, 'E', 0)")
            .execute(&db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO organisation_domaines VALUES (1, 'ecole.test')")
            .execute(&db)
            .await
            .unwrap();
        let mut tx = db.begin().await.unwrap();
        assert!(consommer(&mut tx, &jeton, now).await.unwrap().is_none());
        drop(tx);
        assert!(
            !inscrire_google(&db, false, &jeton, "e@ecole.test", "g")
                .await
                .unwrap()
        );
        db.close().await;
        let _ = std::fs::remove_file(&path);
    }

    /// La base refuse un blocage ou deux écoles : pas de carte, pas d'erreur.
    #[tokio::test]
    async fn un_blocage_ou_une_autre_ecole_ne_laisse_pas_de_carte() {
        let (db, path) = base("carte").await;
        let faire = async |sql: &str| {
            sqlx::query(sql).execute(&db).await.unwrap();
        };
        let cartes = async || -> i64 {
            assert!(
                inviter_au_groupe(&db, false, 1, Some(7), 2, 0)
                    .await
                    .is_ok()
            );
            sqlx::query_scalar("SELECT COUNT(*) FROM space_invitations")
                .fetch_one(&db)
                .await
                .unwrap()
        };
        faire("INSERT INTO allowed_emails VALUES ('a@x.test', 0, NULL)").await;
        faire(
            "INSERT INTO spaces (id, user_id, slug, name, color, icon, position)
             VALUES (7, 1, 'asso', 'Asso', 'blue', 'users', 0)",
        )
        .await;
        faire("INSERT INTO blocages VALUES (2, 1, 0)").await;
        assert_eq!(cartes().await, 0);
        faire("DELETE FROM blocages").await;
        faire("INSERT INTO organisations (id, nom, created_at) VALUES (1, 'E', 0)").await;
        faire("UPDATE users SET organisation_id = 1 WHERE id = 2").await;
        assert_eq!(cartes().await, 0);
        faire("UPDATE users SET organisation_id = NULL WHERE id = 2").await;
        assert_eq!(cartes().await, 1);
        db.close().await;
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn google_ne_cree_le_compte_que_pour_l_adresse_invitee_et_une_fois() {
        let (db, path) = base("google").await;
        let now = crate::time::now();
        let Demande::Creee(jeton) = demander(&db, 1, "invitee@y.test", now, GRAND)
            .await
            .unwrap()
        else {
            panic!("invitation non créée");
        };
        // Une autre adresse chez Google : rien n'est écrit, le jeton reste.
        assert!(
            !inscrire_google(&db, false, &jeton, "autre@y.test", "g1")
                .await
                .unwrap()
        );
        let (comptes, lignes): (i64, i64) = sqlx::query_as(
            "SELECT (SELECT COUNT(*) FROM users WHERE email = 'autre@y.test'),
                    (SELECT COUNT(*) FROM invitations)",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!((comptes, lignes), (0, 1));
        // La bonne adresse : compte personnel lié au parrain, adresse autorisée.
        assert!(
            inscrire_google(&db, false, &jeton, "invitee@y.test", "g2")
                .await
                .unwrap()
        );
        let (organisation, parrain, sub, autorise): (Option<i64>, Option<i64>, String, i64) =
            sqlx::query_as(
                "SELECT organisation_id, parraine_par, google_sub,
                        (SELECT COUNT(*) FROM allowed_emails WHERE email = 'invitee@y.test')
                   FROM users WHERE email = 'invitee@y.test'",
            )
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(
            (organisation, parrain, sub.as_str(), autorise),
            (None, Some(1), "g2", 1)
        );
        // Une seule fois.
        assert!(
            !inscrire_google(&db, false, &jeton, "invitee@y.test", "g3")
                .await
                .unwrap()
        );
        db.close().await;
        let _ = std::fs::remove_file(&path);
    }
}
