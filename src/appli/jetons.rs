//! Les jetons de l'app iPhone (ios/ARCHITECTURE.md § 2.2) : un code de 60
//! secondes, un jeton d'accès d'une heure, un jeton de renouvellement changé à
//! chaque usage. La base n'en garde que l'empreinte.
//!
//! Rien ici ne lit `access_tokens`, et `auth::tokens` ne lit rien d'ici : un
//! jeton d'app est refusé partout ailleurs que sous `/api/app/v1`.

use sqlx::{SqliteConnection, SqliteExecutor, SqlitePool};

use crate::AppState;
use crate::auth::session::{Compte, compte_permis};
use crate::auth::tokens::hash;
use crate::oauth::pkce_matches;
use crate::settings::appareils;
use crate::time;
use crate::web::{AppResult, csrf};

const PREFIXE: &str = "survolapp_";
const JOUR: i64 = 86_400;
const CODE_SECONDES: i64 = 60;
pub(crate) const ACCES_SECONDES: i64 = 3600;
/// Sans usage, le téléphone est à reconnecter.
pub(crate) const SANS_USAGE: i64 = 30 * JOUR;
/// Un compte d'école se reconnecte au plus tard au bout de 90 jours.
const ECOLE: i64 = 90 * JOUR;
/// Réponse de renouvellement perdue (tunnel, téléphone verrouillé) : l'ancien
/// jeton est repris une fois pendant ce délai, si rien de la suite n'a servi.
const REPRISE: i64 = JOUR;
/// Codes en attente par compte ; les plus anciens laissent la place.
const CODES: i64 = 5;

fn nouveau() -> String {
    format!("{PREFIXE}{}", csrf::random_token())
}

/// Un téléphone connecté, tel qu'il est en base.
#[derive(sqlx::FromRow)]
pub(crate) struct Autorisation {
    pub id: i64,
    pub user_id: i64,
    pub nom: String,
    cree_le: i64,
    vu_le: Option<i64>,
    /// Dernière vraie connexion au site, pas le dernier renouvellement.
    pub connecte_le: i64,
    session_epoch: i64,
    par_microsoft: bool,
}

/// Les règles du compte sont celles d'une session du site ([`compte_permis`]) ;
/// s'y ajoutent les durées et l'ouverture de l'app dans l'école, relues à chaque
/// requête.
async fn compte_de(state: &AppState, a: &Autorisation) -> AppResult<Option<Compte>> {
    let Some(compte) = compte_permis(state, a.user_id, a.session_epoch, a.par_microsoft)
        .await?
        .filter(|compte| !compte.a_lier)
    else {
        return Ok(None);
    };
    let now = time::now();
    if a.vu_le.is_some_and(|vu| now - vu >= SANS_USAGE) {
        return Ok(None);
    }
    if let Some(ecole) = compte.user.organisation_id
        && (now - a.cree_le >= ECOLE || !super::ouverte(&state.db, ecole).await?)
    {
        return Ok(None);
    }
    Ok(Some(compte))
}

/// Le compte d'un téléphone toujours connecté. Le numéro **et** le compte sont
/// vérifiés.
pub(crate) async fn valable(
    state: &AppState,
    autorisation: i64,
    compte: i64,
) -> AppResult<Option<(Compte, Autorisation)>> {
    let Some(a) = sqlx::query_as::<_, Autorisation>(
        "SELECT * FROM app_autorisations WHERE id = ? AND user_id = ? AND vu_le IS NOT NULL",
    )
    .bind(autorisation)
    .bind(compte)
    .fetch_optional(&state.db)
    .await?
    else {
        return Ok(None);
    };
    Ok(compte_de(state, &a).await?.map(|compte| (compte, a)))
}

#[derive(sqlx::FromRow)]
struct Jeton {
    autorisation_id: i64,
    user_id: i64,
    defi: Option<String>,
    expire_le: Option<i64>,
    utilise_le: Option<i64>,
}

async fn lire(db: &SqlitePool, empreinte: &str, sorte: &str) -> sqlx::Result<Option<Jeton>> {
    sqlx::query_as(
        "SELECT j.autorisation_id, a.user_id, j.defi, j.expire_le, j.utilise_le
           FROM app_jetons j JOIN app_autorisations a ON a.id = j.autorisation_id
          WHERE j.hash = ? AND j.sorte = ?",
    )
    .bind(empreinte)
    .bind(sorte)
    .fetch_optional(db)
    .await
}

/// Ce que vaut un jeton d'accès présenté.
pub(super) enum Acces {
    Valable(super::Identite),
    /// Il a existé : l'app renouvelle, rien d'anormal.
    Perime,
    Inconnu,
}

pub(super) async fn identifier(state: &AppState, presente: &str) -> AppResult<Acces> {
    if !presente.starts_with(PREFIXE) {
        return Ok(Acces::Inconnu);
    }
    let empreinte = hash(presente);
    let Some(jeton) = lire(&state.db, &empreinte, "acces").await? else {
        return Ok(Acces::Inconnu);
    };
    let now = time::now();
    if jeton.expire_le.is_none_or(|fin| fin <= now) {
        return Ok(Acces::Perime);
    }
    let Some((_, a)) = valable(state, jeton.autorisation_id, jeton.user_id).await? else {
        return Ok(Acces::Perime);
    };
    // Le premier usage prouve que la réponse est arrivée : l'ancien
    // renouvellement ne sera plus repris (`renouveler`). Le jeton a pu être
    // effacé entre-temps par une reprise : il ne vaut alors plus rien.
    if jeton.utilise_le.is_none()
        && sqlx::query("UPDATE app_jetons SET utilise_le = coalesce(utilise_le, ?) WHERE hash = ?")
            .bind(now)
            .bind(&empreinte)
            .execute(&state.db)
            .await?
            .rows_affected()
            == 0
    {
        return Ok(Acces::Perime);
    }
    Ok(Acces::Valable(super::Identite {
        autorisation: a.id,
        compte: a.user_id,
        nom: a.nom,
    }))
}

/// Ce que la session du site dit du compte qui touche « Continuer ».
pub(super) struct Accord<'a> {
    pub compte: i64,
    pub nom: &'a str,
    pub defi: &'a str,
    pub connecte_le: i64,
    pub session_epoch: i64,
    pub par_microsoft: bool,
}

/// Un code pour l'app, et l'autorisation qu'il ouvrira (invisible jusque-là).
pub(super) async fn donner_code(db: &SqlitePool, accord: &Accord<'_>) -> AppResult<String> {
    let now = time::now();
    let code = nouveau();
    let mut tx = db.begin().await?;
    let autorisation = sqlx::query(
        "INSERT INTO app_autorisations
             (user_id, nom, cree_le, connecte_le, session_epoch, par_microsoft)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(accord.compte)
    .bind(accord.nom)
    .bind(now)
    .bind(accord.connecte_le)
    .bind(accord.session_epoch)
    .bind(accord.par_microsoft)
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    sqlx::query(
        "INSERT INTO app_jetons (hash, autorisation_id, sorte, defi, expire_le)
         VALUES (?, ?, 'code', ?, ?)",
    )
    .bind(hash(&code))
    .bind(autorisation)
    .bind(accord.defi)
    .bind(now + CODE_SECONDES)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "DELETE FROM app_autorisations WHERE user_id = ?1 AND vu_le IS NULL AND id NOT IN (
             SELECT id FROM app_autorisations WHERE user_id = ?1 AND vu_le IS NULL
              ORDER BY id DESC LIMIT ?2)",
    )
    .bind(accord.compte)
    .bind(CODES)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(code)
}

/// Les deux jetons rendus à l'app, en clair une seule fois.
pub(super) struct Paire {
    pub acces: String,
    pub renouvellement: String,
}

async fn emettre(
    tx: &mut SqliteConnection,
    autorisation: i64,
    issu_de: Option<&str>,
    now: i64,
) -> sqlx::Result<Paire> {
    let paire = Paire {
        acces: nouveau(),
        renouvellement: nouveau(),
    };
    for (jeton, sorte, fin) in [
        (&paire.acces, "acces", Some(now + ACCES_SECONDES)),
        (&paire.renouvellement, "renouvellement", None),
    ] {
        sqlx::query(
            "INSERT INTO app_jetons (hash, autorisation_id, sorte, issu_de, expire_le)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(hash(jeton))
        .bind(autorisation)
        .bind(sorte)
        .bind(issu_de)
        .bind(fin)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE app_autorisations SET vu_le = ? WHERE id = ?")
        .bind(now)
        .bind(autorisation)
        .execute(&mut *tx)
        .await?;
    Ok(paire)
}

/// Mot de passe changé depuis ce téléphone : une autorisation neuve à la place
/// de l'ancienne, déjà retirée. Un nouveau numéro, pour que rien de ce qui
/// tenait à l'ancien (jetons, billets, éditeur ouvert) ne vaille encore. Les
/// durées ne repartent pas de zéro.
pub(super) async fn rouvrir(
    tx: &mut SqliteConnection,
    ancienne: &Autorisation,
    session_epoch: i64,
) -> sqlx::Result<Paire> {
    let autorisation = sqlx::query(
        "INSERT INTO app_autorisations
             (user_id, nom, cree_le, connecte_le, session_epoch, par_microsoft)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(ancienne.user_id)
    .bind(&ancienne.nom)
    .bind(ancienne.cree_le)
    .bind(ancienne.connecte_le)
    .bind(session_epoch)
    .bind(ancienne.par_microsoft)
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    emettre(tx, autorisation, None, time::now()).await
}

async fn couper(tx: &mut SqliteConnection, autorisation: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM app_autorisations WHERE id = ?")
        .bind(autorisation)
        .execute(tx)
        .await?;
    Ok(())
}

/// Le code contre les premiers jetons. `None` : refus (`invalid_grant`). Un
/// code présenté ne sert plus, même refusé, et un code rejoué retire
/// l'autorisation qu'il avait ouverte.
pub(super) async fn echanger_code(
    state: &AppState,
    code: &str,
    verificateur: &str,
) -> AppResult<Option<Paire>> {
    let empreinte = hash(code);
    let Some(jeton) = lire(&state.db, &empreinte, "code").await? else {
        return Ok(None);
    };
    let now = time::now();
    let a: Autorisation = sqlx::query_as("SELECT * FROM app_autorisations WHERE id = ?")
        .bind(jeton.autorisation_id)
        .fetch_one(&state.db)
        .await?;
    let permis = jeton.expire_le.is_some_and(|fin| fin > now)
        && jeton
            .defi
            .is_some_and(|defi| pkce_matches(verificateur, &defi))
        && compte_de(state, &a).await?.is_some();
    let mut tx = state.db.begin().await?;
    let pris =
        sqlx::query("UPDATE app_jetons SET utilise_le = ? WHERE hash = ? AND utilise_le IS NULL")
            .bind(now)
            .bind(&empreinte)
            .execute(&mut *tx)
            .await?
            .rows_affected()
            == 1;
    if !(pris && permis) {
        couper(&mut tx, a.id).await?;
        tx.commit().await?;
        tracing::warn!("app iPhone : code refusé");
        return Ok(None);
    }
    let paire = emettre(&mut tx, a.id, Some(&empreinte), now).await?;
    tx.commit().await?;
    appareils::noter_jour(state, a.user_id, now).await;
    tracing::info!("app iPhone : téléphone connecté");
    Ok(Some(paire))
}

/// Le jeton de renouvellement contre les suivants. `None` : refus.
///
/// Un jeton déjà utilisé qui revient a été copié : tout tombe. Une exception,
/// la réponse perdue en route : dans les 24 heures, une seule fois, et si ni le
/// renouvellement suivant ni son accès n'ont servi. La suite perdue est alors
/// marquée remplacée : si quelqu'un l'avait, son retour coupe tout aussi.
pub(super) async fn renouveler(state: &AppState, presente: &str) -> AppResult<Option<Paire>> {
    let empreinte = hash(presente);
    let Some(jeton) = lire(&state.db, &empreinte, "renouvellement").await? else {
        return Ok(None);
    };
    let Some((_, a)) = valable(state, jeton.autorisation_id, jeton.user_id).await? else {
        return Ok(None);
    };
    let now = time::now();
    // L'écriture d'abord : deux demandes simultanées passent l'une après l'autre.
    let mut tx = state.db.begin().await?;
    let premier = sqlx::query(
        "UPDATE app_jetons SET utilise_le = ?
          WHERE hash = ? AND utilise_le IS NULL AND remplace_le IS NULL",
    )
    .bind(now)
    .bind(&empreinte)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    if !premier {
        let repris = sqlx::query(
            "UPDATE app_jetons SET remplace_le = ?1
              WHERE issu_de = ?2 AND sorte = 'renouvellement'
                AND utilise_le IS NULL AND remplace_le IS NULL
                AND EXISTS (SELECT 1 FROM app_jetons WHERE hash = ?2 AND utilise_le > ?3)
                AND NOT EXISTS (SELECT 1 FROM app_jetons s WHERE s.issu_de = ?2
                                 AND (s.remplace_le IS NOT NULL OR s.utilise_le IS NOT NULL))",
        )
        .bind(now)
        .bind(&empreinte)
        .bind(now - REPRISE)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        if !repris {
            couper(&mut tx, a.id).await?;
            tx.commit().await?;
            tracing::warn!("app iPhone : jeton de renouvellement réutilisé, téléphone déconnecté");
            return Ok(None);
        }
        sqlx::query("DELETE FROM app_jetons WHERE issu_de = ? AND sorte = 'acces'")
            .bind(&empreinte)
            .execute(&mut *tx)
            .await?;
    }
    let paire = emettre(&mut tx, a.id, Some(&empreinte), now).await?;
    tx.commit().await?;
    appareils::noter_jour(state, a.user_id, now).await;
    Ok(Some(paire))
}

/// Déconnexion demandée par l'app : tout jeton de l'autorisation suffit, même
/// déjà utilisé ou remplacé (la réponse d'un renouvellement a pu se perdre).
pub(super) async fn revoquer(db: &SqlitePool, presente: &str) -> sqlx::Result<()> {
    // Lu d'abord : un jeton inconnu ne prend pas le verrou d'écriture.
    let connue: Option<i64> =
        sqlx::query_scalar("SELECT autorisation_id FROM app_jetons WHERE hash = ?")
            .bind(hash(presente))
            .fetch_optional(db)
            .await?;
    if let Some(autorisation) = connue {
        couper(&mut *db.acquire().await?, autorisation).await?;
    }
    Ok(())
}

/// Tous les téléphones du compte : mot de passe changé, « Déconnecter tous les
/// autres appareils ».
pub(crate) async fn retirer_tout(db: &mut SqliteConnection, compte: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM app_autorisations WHERE user_id = ?")
        .bind(compte)
        .execute(db)
        .await?;
    Ok(())
}

/// Un téléphone de ce compte. Faux s'il n'est pas à lui, ou n'existe pas.
pub(crate) async fn retirer(
    db: impl SqliteExecutor<'_>,
    id: i64,
    compte: i64,
) -> sqlx::Result<bool> {
    Ok(
        sqlx::query("DELETE FROM app_autorisations WHERE id = ? AND user_id = ?")
            .bind(id)
            .bind(compte)
            .execute(db)
            .await?
            .rows_affected()
            == 1,
    )
}

/// Les téléphones connectés du compte : numéro, nom, depuis quand, dernier usage.
pub(crate) async fn liste(
    db: &SqlitePool,
    compte: i64,
) -> sqlx::Result<Vec<(i64, String, i64, i64)>> {
    sqlx::query_as(
        "SELECT id, nom, cree_le, vu_le FROM app_autorisations
          WHERE user_id = ? AND vu_le > ? ORDER BY vu_le DESC",
    )
    .bind(compte)
    .bind(time::now() - SANS_USAGE)
    .fetch_all(db)
    .await
}

/// Ménage : codes jamais échangés, téléphones périmés, vieux jetons.
pub async fn purger(db: &SqlitePool, now: i64) -> sqlx::Result<()> {
    sqlx::query(
        "DELETE FROM app_autorisations
          WHERE vu_le <= ?1 OR (vu_le IS NULL AND cree_le <= ?2)
             OR (cree_le <= ?3
                 AND user_id IN (SELECT id FROM users WHERE organisation_id IS NOT NULL))",
    )
    .bind(now - SANS_USAGE)
    .bind(now - CODE_SECONDES)
    .bind(now - ECOLE)
    .execute(db)
    .await?;
    sqlx::query(
        "DELETE FROM app_jetons
          WHERE utilise_le <= ?1 OR remplace_le <= ?1 OR expire_le <= ?1",
    )
    .bind(now - SANS_USAGE)
    .execute(db)
    .await?;
    Ok(())
}
