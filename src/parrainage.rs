//! Inviter quelqu'un, et le parrainage qui en résulte.
//!
//! 1. `GET`/`POST /inviter` (tout compte connecté, école ou non) : un champ
//!    d'adresse. La réponse est **la même** que l'adresse ait déjà un compte,
//!    une invitation en attente ou aucun des deux : personne ne sonde qui est
//!    inscrit, et rien ne part dans les deux premiers cas. Seuls les plafonds
//!    du compte qui invite (5 par jour, 20 en attente) se disent, car ils ne
//!    dépendent pas de l'adresse.
//! 2. Le jeton (64 hexadécimaux, 14 jours) n'existe en clair que dans le
//!    courriel ; la base n'a que son empreinte (`invitations`). Le courriel part
//!    en tâche de fond, après la réponse.
//! 3. `GET /invitation/confirmer?t=` vérifie sans consommer (les messageries
//!    ouvrent les liens avant la personne) ; `POST` consomme le jeton et crée
//!    un compte **personnel** à l'adresse invitée, avec `parraine_par`. La
//!    ligne de l'invitation disparaît avec l'usage. Par Google : le jeton passe
//!    par la session et le retour de Google le consomme si l'adresse vérifiée
//!    par Google est celle de l'invitation (`inscrire_google`).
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
use crate::courrier::{Echec, gabarits};
use crate::rejoindre::{message, prive};
use crate::web::{self, AppError, AppResult, csrf, see_other};

/// Invitations qu'un compte peut lancer en 24 heures.
pub const PAR_JOUR: i64 = 5;
/// Invitations d'un compte qui attendent encore une réponse.
pub const EN_ATTENTE: i64 = 20;
/// Validité d'une invitation, et durée de garde de l'adresse invitée.
pub const VALIDITE: i64 = 14 * 24 * 3600;
/// Clé de session du jeton, entre le bouton « Continuer avec Google » et le
/// retour de Google.
pub const SESSION: &str = "invitation";

/// La réponse du formulaire, quelle que soit l'adresse.
const NEUTRE: &str =
    "Si cette adresse peut être invitée, un e-mail vient de partir. Il est valable 14 jours.";
const TROP_PAR_JOUR: &str = "Tu as déjà lancé 5 invitations aujourd'hui : réessaie demain.";
const TROP_EN_ATTENTE: &str = "Tu as 20 invitations qui attendent une réponse : patiente qu'elles soient acceptées ou expirées.";
const ADRESSE_INVALIDE: &str = "Cette adresse e-mail n'est pas valable.";
const FERME: &str = "Les inscriptions ne sont pas ouvertes sur ce serveur.";

/// Ce qu'a donné une demande d'invitation.
#[derive(Debug, PartialEq, Eq)]
pub enum Demande {
    /// Une ligne est créée : le jeton en clair, à mettre dans le courriel.
    Creee(String),
    /// Adresse déjà inscrite ou déjà invitée (par quiconque) il y a moins de
    /// 14 jours : rien n'est écrit, et la réponse ne le dit pas.
    Neutre,
    ParJour,
    EnAttente,
}

/// Le plafond et les doublons se décident dans la requête même qui insère :
/// deux demandes simultanées ne dépassent aucun des deux plafonds, et une
/// même adresse n'est invitée qu'une fois, par n'importe quel compte.
pub async fn demander(
    db: &SqlitePool,
    invitant: i64,
    email: &str,
    now: i64,
) -> sqlx::Result<Demande> {
    let clair = csrf::random_token();
    let inseres = sqlx::query(
        "INSERT INTO invitations (token_hash, invitant_id, email, created_at, expires_at)
         SELECT ?1, ?2, ?3, ?4, ?5
          WHERE (SELECT COUNT(*) FROM invitations
                  WHERE invitant_id = ?2 AND created_at > ?4 - 86400) < ?6
            AND (SELECT COUNT(*) FROM invitations
                  WHERE invitant_id = ?2 AND expires_at > ?4) < ?7
            AND NOT EXISTS (SELECT 1 FROM invitations WHERE email = ?3 AND expires_at > ?4)
            AND NOT EXISTS (SELECT 1 FROM users WHERE email = ?3)",
    )
    .bind(hash(&clair))
    .bind(invitant)
    .bind(email)
    .bind(now)
    .bind(now + VALIDITE)
    .bind(PAR_JOUR)
    .bind(EN_ATTENTE)
    .execute(db)
    .await?
    .rows_affected();
    if inseres == 1 {
        return Ok(Demande::Creee(clair));
    }
    // Les plafonds d'abord : ils ne dépendent pas de l'adresse.
    let (jour, attente): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM invitations WHERE invitant_id = ?1 AND created_at > ?2 - 86400),
                (SELECT COUNT(*) FROM invitations WHERE invitant_id = ?1 AND expires_at > ?2)",
    )
    .bind(invitant)
    .bind(now)
    .fetch_one(db)
    .await?;
    Ok(if jour >= PAR_JOUR {
        Demande::ParJour
    } else if attente >= EN_ATTENTE {
        Demande::EnAttente
    } else {
        Demande::Neutre
    })
}

/// Qui invite, tel que le courriel le dit : « Prénom Nom (@nom) », ou ce qui
/// existe des deux, ou « Quelqu'un ». Nettoyé : c'est du texte d'un tiers.
pub fn presentation(prenom: &str, nom: &str, username: Option<&str>) -> String {
    let noms = gabarits::nettoyer(&format!("{prenom} {nom}"));
    let arobase = username.map(|u| format!("@{}", gabarits::nettoyer(u)));
    match (noms.is_empty(), arobase) {
        (false, Some(a)) => format!("{noms} ({a})"),
        (false, None) => noms,
        (true, Some(a)) => a,
        (true, None) => "Quelqu'un".into(),
    }
}

/// Envoie le courriel d'une invitation créée. Quand rien ne part (plafond
/// d'envoi, relais en panne), la ligne est effacée : elle ne bloquerait pas
/// l'adresse pendant 14 jours pour rien.
async fn envoyer(
    state: &AppState,
    now: i64,
    email: &str,
    clair: &str,
    invitant: &str,
    court: &str,
) -> Result<(), Echec> {
    let base = &state.config.base_url;
    let lien = format!("{base}/invitation/confirmer?t={clair}");
    let rendu = gabarits::invitation(base, invitant, court, &lien, now + VALIDITE);
    let resultat = match state.courrier.reserver(&state.db, now, email).await {
        Ok(()) => state.courrier.transmettre(email, rendu).await.1,
        Err(echec) => Err(echec),
    };
    if resultat.is_err() {
        sqlx::query("DELETE FROM invitations WHERE token_hash = ?")
            .bind(hash(clair))
            .execute(&state.db)
            .await?;
    }
    resultat
}

#[derive(Template)]
#[template(path = "invitation/inviter.html")]
struct InviterPage {
    shell: Shell,
    /// Rien ne peut partir : le motif, sans formulaire.
    ferme: Option<&'static str>,
    en_attente: i64,
}

/// `GET /inviter`
pub async fn page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    let ferme = if state.config.from_env.allowed_emails {
        Some(FERME)
    } else if !state.courrier.configure() {
        Some(
            "L'envoi de courriels n'est pas réglé sur ce serveur : on ne peut pas inviter pour l'instant.",
        )
    } else {
        None
    };
    let en_attente: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM invitations WHERE invitant_id = ? AND expires_at > ?",
    )
    .bind(ctx.user.id)
    .bind(crate::time::now())
    .fetch_one(&state.db)
    .await?;
    Ok(web::html(InviterPage {
        shell: ctx.shell("settings").await?,
        ferme,
        en_attente,
    }))
}

#[derive(Deserialize)]
pub struct InviterForm {
    email: String,
}

/// `POST /inviter` : la protection CSRF est celle de tout `POST` connecté.
pub async fn inviter(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<InviterForm>,
) -> AppResult<Response> {
    let retour = || see_other("/inviter");
    if state.config.from_env.allowed_emails || !state.courrier.configure() {
        return Ok(retour());
    }
    let Some(email) = crate::organisations::adresse_canonique(&form.email) else {
        ctx.flash_error(ADRESSE_INVALIDE).await?;
        return Ok(retour());
    };
    let now = crate::time::now();
    match demander(&state.db, ctx.user.id, &email, now).await? {
        Demande::ParJour => ctx.flash_error(TROP_PAR_JOUR).await?,
        Demande::EnAttente => ctx.flash_error(TROP_EN_ATTENTE).await?,
        Demande::Neutre => ctx.flash_ok(NEUTRE).await?,
        Demande::Creee(clair) => {
            let username = crate::noms::reglages(&state.db, ctx.user.id).await?.0;
            let invitant = presentation(
                &ctx.user.first_name,
                &ctx.user.last_name,
                username.as_deref(),
            );
            let court = match &username {
                Some(nom) => format!("@{}", gabarits::nettoyer(nom)),
                None => invitant.clone(),
            };
            // Après la réponse : le délai du relais ne dit rien de l'adresse.
            tokio::spawn(async move {
                if let Err(echec) = envoyer(&state, now, &email, &clair, &invitant, &court).await {
                    // Jamais l'adresse : seulement le code court.
                    tracing::warn!(code = echec.code(), "invitation : courriel non envoyé");
                }
            });
            ctx.flash_ok(NEUTRE).await?;
        }
    }
    Ok(retour())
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
    error: Option<&'a str>,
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
    sqlx::query_scalar("SELECT email FROM invitations WHERE token_hash = ? AND expires_at > ?")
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
    let email = adresse_du_jeton(&state.db, &query.t, crate::time::now()).await?;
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
            error: None,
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
                error: Some(erreur),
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
    let Some((email, parrain)) = consommer(&mut tx, &form.t, now).await? else {
        return Err(AppError::NotFound);
    };
    let cree = sqlx::query(
        // `session_epoch` au hasard : voir `auth::set_password`.
        "INSERT INTO users (email, password_hash, created_at, session_epoch,
                            adult_confirmed_at, terms_accepted_at, parraine_par)
         VALUES (?, ?, ?, 1 + abs(random() % 1000000000000), ?, ?, ?)",
    )
    .bind(&email)
    .bind(&hash_mdp)
    .bind(now)
    .bind(now)
    .bind(now)
    .bind(parrain)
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
    if !crate::noms::poser_a_la_creation(&mut *tx, user, &nom).await? {
        return formulaire(crate::noms::REFUS).await;
    }
    crate::instance::allow(&mut *tx, &email, None).await?;
    tx.commit().await?;

    tracing::info!(user_id = user, "compte créé par une invitation");
    sign_in(&state, &session, user).await?;
    Ok(see_other("/"))
}

/// Consomme le jeton, une seule fois : l'adresse et l'invitant, ou `None` s'il
/// est inconnu, expiré ou déjà pris. La ligne est effacée avec l'usage.
async fn consommer(
    db: &mut sqlx::SqliteConnection,
    clair: &str,
    now: i64,
) -> sqlx::Result<Option<(String, i64)>> {
    if !crate::courrier::jetons::forme_valable(clair) {
        return Ok(None);
    }
    sqlx::query_as(
        "DELETE FROM invitations WHERE token_hash = ? AND expires_at > ?
         RETURNING email, invitant_id",
    )
    .bind(hash(clair))
    .bind(now)
    .fetch_optional(db)
    .await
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
                error: Some("Coche les deux cases pour continuer."),
            }),
        ));
    }
    session.insert(SESSION, form.t).await?;
    Ok(see_other("/auth/google"))
}

/// Au retour de Google : si la session porte un jeton d'invitation et que
/// Google a vérifié **la même adresse**, le compte personnel est créé ici
/// (consommation du jeton et création dans une transaction), puis la
/// connexion se poursuit comme pour tout compte Google. Rend `true` si le
/// compte vient d'être créé. Sans jeton valable ou avec une autre adresse, rien
/// n'est écrit et le jeton reste intact.
pub async fn inscrire_google(
    db: &SqlitePool,
    clair: &str,
    email: &str,
    sub: &str,
) -> sqlx::Result<bool> {
    let now = crate::time::now();
    let mut tx = db.begin().await?;
    let Some((adresse, parrain)) = consommer(&mut tx, clair, now).await? else {
        return Ok(false);
    };
    // Une autre adresse chez Google : la transaction s'annule, le jeton reste.
    if adresse != email {
        return Ok(false);
    }
    let cree = sqlx::query(
        "INSERT INTO users (email, google_sub, created_at, session_epoch,
                            adult_confirmed_at, terms_accepted_at, parraine_par)
         VALUES (?, ?, ?, 1 + abs(random() % 1000000000000), ?, ?, ?)",
    )
    .bind(email)
    .bind(sub)
    .bind(now)
    .bind(now)
    .bind(now)
    .bind(parrain)
    .execute(&mut *tx)
    .await;
    match cree {
        Ok(_) => {}
        // Un compte existe déjà à cette adresse : connexion ordinaire.
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => return Ok(false),
        Err(error) => return Err(error),
    }
    crate::instance::allow(&mut *tx, email, None).await?;
    tx.commit().await?;
    tracing::info!("compte créé par une invitation, avec Google");
    Ok(true)
}

/// Efface les invitations expirées (adresse comprise). Rend leur nombre.
/// Lancée chaque heure (`main.rs`).
pub async fn purger(db: &SqlitePool, now: i64) -> sqlx::Result<u64> {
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
    }

    #[tokio::test]
    async fn les_plafonds_par_jour_en_attente_et_par_adresse() {
        let (db, path) = base("plafonds").await;
        let now = 1_800_000_000;
        // 5 par 24 heures, puis refus ; le lendemain, on reprend.
        for n in 0..PAR_JOUR {
            let r = demander(&db, 1, &format!("p{n}@y.test"), now)
                .await
                .unwrap();
            assert!(matches!(r, Demande::Creee(_)), "{n} : {r:?}");
        }
        assert_eq!(
            demander(&db, 1, "p9@y.test", now).await.unwrap(),
            Demande::ParJour
        );
        assert!(matches!(
            demander(&db, 1, "p9@y.test", now + 86_401).await.unwrap(),
            Demande::Creee(_)
        ));
        // Le plafond est celui du compte : un autre invite sans gêne.
        assert!(matches!(
            demander(&db, 2, "q@y.test", now).await.unwrap(),
            Demande::Creee(_)
        ));
        // Une même adresse, déjà invitée par n'importe qui : neutre, rien d'écrit.
        assert_eq!(
            demander(&db, 2, "p0@y.test", now).await.unwrap(),
            Demande::Neutre
        );
        // Un compte existant : neutre aussi.
        assert_eq!(
            demander(&db, 2, "a@x.test", now).await.unwrap(),
            Demande::Neutre
        );
        // 20 en attente : le plafond « par jour » ne joue plus (lignes anciennes).
        sqlx::query("UPDATE invitations SET created_at = ? WHERE invitant_id = 1")
            .bind(now - 2 * 86_400)
            .execute(&db)
            .await
            .unwrap();
        for n in 0..(EN_ATTENTE - 6) {
            sqlx::query("INSERT INTO invitations VALUES (?, 1, ?, ?, ?)")
                .bind(format!("{n:064}"))
                .bind(format!("z{n}@y.test"))
                .bind(now - 2 * 86_400)
                .bind(now + 5 * 86_400)
                .execute(&db)
                .await
                .unwrap();
        }
        assert_eq!(
            demander(&db, 1, "w@y.test", now + 86_401).await.unwrap(),
            Demande::EnAttente
        );
        // Après 14 jours la ligne est expirée : la même adresse peut revenir.
        assert!(matches!(
            demander(&db, 2, "p0@y.test", now + VALIDITE + 1)
                .await
                .unwrap(),
            Demande::Creee(_)
        ));
        db.close().await;
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn google_ne_cree_le_compte_que_pour_l_adresse_invitee_et_une_fois() {
        let (db, path) = base("google").await;
        let now = crate::time::now();
        let Demande::Creee(jeton) = demander(&db, 1, "invitee@y.test", now).await.unwrap() else {
            panic!("invitation non créée");
        };
        // Une autre adresse chez Google : rien n'est écrit, le jeton reste.
        assert!(
            !inscrire_google(&db, &jeton, "autre@y.test", "g1")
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
            inscrire_google(&db, &jeton, "invitee@y.test", "g2")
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
            !inscrire_google(&db, &jeton, "invitee@y.test", "g3")
                .await
                .unwrap()
        );
        db.close().await;
        let _ = std::fs::remove_file(&path);
    }
}
