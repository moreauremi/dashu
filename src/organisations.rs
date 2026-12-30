//! Organisations du pilote (spec du pilote v3, 19 décembre 2026) : une école
//! est une organisation sur l'installation commune (migration 0052).
//!
//! L'isolement entre organisations est tenu deux fois :
//! - par la base : les déclencheurs de 0052 refusent toute appartenance à un
//!   espace qui croise deux organisations, et [`CROISEMENTS`] est vérifiée à
//!   chaque démarrage (`db::connect`) ;
//! - par le code : les requêtes qui parlent de plusieurs comptes filtrent sur
//!   l'organisation. Leur liste est gardée par `tests/requetes_comptes.txt`.
//!
//! Un compte d'organisation n'a ni outil réservé (Mémoire, 1Life :
//! `registry::granted`), ni jeton d'API, ni connecteur, ni connexion Google.
//!
//! Console : `dashu organisation creer|lister|fermer` ([`cli`]).

use anyhow::{Context, bail};
use sqlx::{SqliteExecutor, SqlitePool};

use crate::AppState;
use crate::web::AppError;

/// Plafond de stockage d'un compte d'organisation, écrit à sa création (C8).
pub const QUOTA_OCTETS: i64 = 2 * 1024 * 1024 * 1024;
/// Invitations dans un espace qu'un compte d'organisation peut tenter par
/// 24 heures, réussies ou non (R4) : une classe entière en une fois.
pub const INVITATIONS_PAR_JOUR: i64 = 60;
/// Jours gardés dans `activite_jour` (purge horaire).
pub const ACTIVITE_JOURS: i64 = 90;

/// Réponse unique à l'invitation d'un compte d'organisation, que la personne
/// ait un compte dans l'école ou non : pas de moyen de sonder qui en a un.
pub const INVITATION_NEUTRE: &str =
    "Si cette personne a un compte dans ton école, elle recevra l'invitation.";
/// Refus au-delà de [`INVITATIONS_PAR_JOUR`].
pub const INVITATIONS_EPUISEES: &str =
    "Tu as déjà fait 60 invitations aujourd'hui : réessaie demain.";

/// Accès à un espace (propriétaire et membre) ou à une conversation (0070,
/// 0073) qui croise deux organisations, ou une organisation et un compte
/// personnel :
/// zéro ligne attendue, au démarrage et à la fin des tests d'organisation.
pub const CROISEMENTS: &str = "SELECT a.user_id, a.space_id FROM space_access a
  JOIN spaces s ON s.id = a.space_id
  JOIN users m ON m.id = a.user_id JOIN users o ON o.id = s.user_id
 WHERE m.organisation_id IS NOT o.organisation_id
UNION ALL
SELECT cm.user_id, cm.conversation_id FROM conversation_membres cm
  JOIN conversations c ON c.id = cm.conversation_id JOIN users u ON u.id = cm.user_id
 WHERE u.organisation_id IS NOT c.organisation_id";

/// Les accès qui croisent deux organisations (compte, espace).
pub async fn croisements(db: impl SqliteExecutor<'_>) -> sqlx::Result<Vec<(i64, i64)>> {
    sqlx::query_as(CROISEMENTS).fetch_all(db).await
}

/// L'erreur vient d'un déclencheur d'isolement de 0052, ou d'un blocage entre
/// deux comptes (0064) : à traiter comme un refus ordinaire, pas comme une panne.
pub fn refus_de_la_base(error: &sqlx::Error) -> bool {
    matches!(error, sqlx::Error::Database(e)
        if e.message().contains("organisation différente") || e.message().contains("comptes bloqués"))
}

/// L'organisation du compte, `None` s'il n'en a pas (ou n'existe pas).
pub async fn du_compte(db: impl SqliteExecutor<'_>, user_id: i64) -> sqlx::Result<Option<i64>> {
    Ok(
        sqlx::query_scalar!("SELECT organisation_id FROM users WHERE id = ?", user_id)
            .fetch_optional(db)
            .await?
            .flatten(),
    )
}

/// Note une invitation tentée par ce compte d'organisation. Faux s'il en a
/// déjà tenté [`INVITATIONS_PAR_JOUR`] en 24 heures : rien n'est noté alors.
pub async fn invitation_permise(db: &SqlitePool, user_id: i64) -> sqlx::Result<bool> {
    let now = crate::time::now();
    let depuis = now - 86_400;
    let mut tx = db.begin().await?;
    // Écriture d'abord : la transaction prend le verrou d'écriture tout de
    // suite, deux onglets ne comptent pas la même place.
    sqlx::query!(
        "DELETE FROM invitations_tentees WHERE user_id = ? AND at <= ?",
        user_id,
        depuis
    )
    .execute(&mut *tx)
    .await?;
    let faites = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!: i64" FROM invitations_tentees WHERE user_id = ?"#,
        user_id
    )
    .fetch_one(&mut *tx)
    .await?;
    if faites >= INVITATIONS_PAR_JOUR {
        tx.commit().await?;
        return Ok(false);
    }
    sqlx::query!(
        "INSERT INTO invitations_tentees (user_id, at) VALUES (?, ?)",
        user_id,
        now
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

// ---------------------------------------------------------------------
// Lien d'inscription d'une école (`/rejoindre/<jeton>`, spec v3 § 8).
// ---------------------------------------------------------------------

/// Durée d'un lien à sa création, en jours.
pub const LIEN_JOURS: i64 = 60;
/// Demandes de courriel qu'un lien accepte par 24 heures, à sa création.
pub const LIEN_PAR_JOUR: i64 = 150;
/// … et par heure.
pub const LIEN_PAR_HEURE: i64 = 120;

/// Un lien valable : ni inconnu, ni expiré, ni révoqué, d'une organisation
/// ouverte.
pub struct Lien {
    pub id: i64,
    pub organisation_id: i64,
    /// Nom de l'école, tel qu'écrit par l'administrateur d'installation.
    pub ecole: String,
    pub max_par_jour: i64,
}

/// L'adresse sans `+alias`, en minuscules : `Prenom+2@Ecole.test` et
/// `prenom@ecole.test` sont la même boîte. `None` si ce n'est pas une adresse.
pub fn adresse_canonique(email: &str) -> Option<String> {
    // ASCII d'abord : `to_lowercase` changerait « K » (Kelvin, U+212A) en `k`.
    let email = email.trim();
    if !email.is_ascii() {
        return None;
    }
    let email = email.to_ascii_lowercase();
    if !crate::instance::valid_email(&email) {
        return None;
    }
    let (local, domaine) = email.rsplit_once('@')?;
    let local = local.split('+').next().unwrap_or(local);
    (!local.is_empty()).then(|| format!("{local}@{domaine}"))
}

/// Les fins d'adresse acceptées, pour le dire avant : « @ecole.fr ou @eleves.ecole.fr ».
pub async fn domaines(db: &SqlitePool, organisation_id: i64) -> sqlx::Result<String> {
    // raccourci : requête sans macro, comme `groupe` plus bas.
    let domaines: Vec<String> = sqlx::query_scalar(
        "SELECT '@' || domaine FROM organisation_domaines WHERE organisation_id = ? ORDER BY domaine",
    )
    .bind(organisation_id)
    .fetch_all(db)
    .await?;
    Ok(domaines.join(" ou "))
}

/// Le domaine de l'adresse (après le dernier `@`) est l'un de ceux de
/// l'organisation : comparaison exacte, jamais `ends_with` ni `contains`
/// (`x@ecole.test.pirate.com` et `x@mon-ecole.test` sont refusées).
pub async fn domaine_accepte(
    db: impl SqliteExecutor<'_>,
    organisation_id: i64,
    email: &str,
) -> sqlx::Result<bool> {
    let Some((_, domaine)) = email.trim().rsplit_once('@') else {
        return Ok(false);
    };
    let domaine = domaine.to_lowercase();
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM organisation_domaines
                           WHERE organisation_id = ? AND domaine = ?) AS "ok!: bool""#,
        organisation_id,
        domaine
    )
    .fetch_one(db)
    .await
}

/// Le lien que porte ce jeton, s'il est valable. Le jeton n'est jamais gardé :
/// la base n'a que son empreinte.
pub async fn lien_trouver(
    db: impl SqliteExecutor<'_>,
    clair: &str,
    now: i64,
) -> sqlx::Result<Option<Lien>> {
    if !crate::courrier::jetons::forme_valable(clair) {
        return Ok(None);
    }
    let empreinte = crate::auth::tokens::hash(clair);
    sqlx::query_as!(
        Lien,
        r#"SELECT l.id AS "id!", l.organisation_id, o.nom AS ecole, l.max_par_jour
           FROM organisation_liens l JOIN organisations o ON o.id = l.organisation_id
           WHERE l.token_hash = ? AND l.revoked_at IS NULL AND l.expires_at > ?
             AND o.closed_at IS NULL"#,
        empreinte,
        now
    )
    .fetch_optional(db)
    .await
}

/// Demandes de courriel faites par ce lien depuis `depuis`.
pub async fn lien_demandes(
    db: impl SqliteExecutor<'_>,
    lien_id: i64,
    depuis: i64,
) -> sqlx::Result<i64> {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!: i64" FROM email_tokens WHERE lien_id = ? AND created_at > ?"#,
        lien_id,
        depuis
    )
    .fetch_one(db)
    .await
}

/// Comptes de l'organisation, et son plafond `max_comptes`. Les inscriptions
/// en attente ne comptent pas : une rafale d'adresses inventées bloquerait
/// l'école 24 heures. Le plafond tient dans la transaction qui crée le compte.
pub async fn places(db: impl SqliteExecutor<'_>, organisation_id: i64) -> sqlx::Result<(i64, i64)> {
    let row = sqlx::query!(
        r#"SELECT o.max_comptes AS "max!: i64",
                  (SELECT count(*) FROM users u WHERE u.organisation_id = o.id) AS "pris!: i64"
           FROM organisations o WHERE o.id = ?"#,
        organisation_id
    )
    .fetch_one(db)
    .await?;
    Ok((row.pris, row.max))
}

/// Crée le lien d'une organisation et rend son jeton en clair, à montrer une
/// seule fois. Rotation : l'ancien lien est révoqué dans la même transaction.
pub async fn lien_creer(
    db: &SqlitePool,
    organisation_id: i64,
    jours: i64,
    par_jour: i64,
) -> anyhow::Result<String> {
    if !(1..=365).contains(&jours) || par_jour < 1 {
        bail!("durée de 1 à 365 jours et plafond par jour d'au moins 1 attendus");
    }
    let clair = crate::web::csrf::random_token();
    let empreinte = crate::auth::tokens::hash(&clair);
    let now = crate::time::now();
    let fin = now + jours * 86_400;
    let mut tx = db.begin().await?;
    let ouverte = sqlx::query_scalar!(
        r#"SELECT closed_at IS NULL AS "ouverte!: bool" FROM organisations WHERE id = ?"#,
        organisation_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    match ouverte {
        None => bail!("aucune organisation n° {organisation_id}"),
        Some(false) => bail!("l'organisation n° {organisation_id} est fermée"),
        Some(true) => {}
    }
    sqlx::query!(
        "UPDATE organisation_liens SET revoked_at = ? WHERE organisation_id = ? AND revoked_at IS NULL",
        now,
        organisation_id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO organisation_liens (organisation_id, token_hash, created_at, expires_at, max_par_jour)
         VALUES (?, ?, ?, ?, ?)",
        organisation_id,
        empreinte,
        now,
        fin,
        par_jour
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(clair)
}

/// Révoque le lien actif de l'organisation. Rend le nombre de liens révoqués.
pub async fn lien_revoquer(db: &SqlitePool, organisation_id: i64) -> anyhow::Result<u64> {
    let now = crate::time::now();
    let fait = sqlx::query!(
        "UPDATE organisation_liens SET revoked_at = ? WHERE organisation_id = ? AND revoked_at IS NULL",
        now,
        organisation_id
    )
    .execute(db)
    .await?
    .rows_affected();
    Ok(fait)
}

/// Une ligne par lien : organisation, état, inscriptions faites.
pub async fn lien_lister(db: &SqlitePool) -> anyhow::Result<String> {
    let now = crate::time::now();
    let rows = sqlx::query!(
        r#"SELECT l.organisation_id, o.nom, l.created_at, l.expires_at, l.revoked_at, l.max_par_jour,
                  (SELECT count(*) FROM email_tokens t WHERE t.lien_id = l.id AND t.used_at IS NOT NULL)
                      AS "inscrits!: i64",
                  (SELECT count(*) FROM users u WHERE u.organisation_id = o.id) AS "comptes!: i64",
                  o.max_comptes
           FROM organisation_liens l JOIN organisations o ON o.id = l.organisation_id
           ORDER BY l.organisation_id, l.id"#
    )
    .fetch_all(db)
    .await?;
    if rows.is_empty() {
        return Ok("Aucun lien d'inscription.\n".into());
    }
    let date = |ts: i64| crate::time::date_long(crate::time::paris_date(ts));
    Ok(rows
        .into_iter()
        .map(|r| {
            let etat = if let Some(ts) = r.revoked_at {
                format!("révoqué le {}", date(ts))
            } else if r.expires_at <= now {
                format!("expiré le {}", date(r.expires_at))
            } else {
                format!("actif jusqu'au {}", date(r.expires_at))
            };
            format!(
                "école n° {} · {} · lien créé le {}, {etat} · {} inscription(s) par ce lien, {}/{} comptes, {} demandes par jour au plus\n",
                r.organisation_id,
                r.nom,
                date(r.created_at),
                r.inscrits,
                r.comptes,
                r.max_comptes,
                r.max_par_jour
            )
        })
        .collect())
}

/// Change le plafond de comptes d'une organisation (par paliers, selon le
/// disque : spec v3 § 8.6).
pub async fn plafond(db: &SqlitePool, organisation_id: i64, max: i64) -> anyhow::Result<()> {
    if max < 1 {
        bail!("plafond d'au moins 1 compte attendu");
    }
    let fait = sqlx::query!(
        "UPDATE organisations SET max_comptes = ? WHERE id = ?",
        max,
        organisation_id
    )
    .execute(db)
    .await?
    .rows_affected();
    if fait == 0 {
        bail!("aucune organisation n° {organisation_id}");
    }
    Ok(())
}

/// Choisit le groupe où entre tout nouveau compte de l'école (`None` : aucun).
/// Son propriétaire est un élève ou un enseignant : l'administrateur d'école
/// verrait les noms de tous les inscrits, et sa page ne montre que des nombres.
pub async fn groupe_regler(
    db: &SqlitePool,
    organisation_id: i64,
    espace: Option<i64>,
) -> anyhow::Result<()> {
    if let Some(espace) = espace {
        let ligne: Option<(bool, bool, bool)> = sqlx::query_as(
            "SELECT u.organisation_id IS ?, u.org_admin,
                    s.archived_at IS NULL AND s.deleted_at IS NULL AND s.trash_of IS NULL
                    AND s.slug != 'perso'
               FROM spaces s JOIN users u ON u.id = s.user_id WHERE s.id = ?",
        )
        .bind(organisation_id)
        .bind(espace)
        .fetch_optional(db)
        .await?;
        match ligne {
            None | Some((false, ..)) => bail!("aucun espace n° {espace} dans cette école"),
            Some((_, true, _)) => bail!(
                "cet espace est à l'administrateur d'école, qui verrait le nom des inscrits : il faut celui d'un élève ou d'un enseignant"
            ),
            Some((.., false)) => bail!("cet espace ne peut pas recevoir la classe"),
            Some(_) => {}
        }
    }
    let fait = sqlx::query("UPDATE organisations SET groupe_id = ? WHERE id = ?")
        .bind(espace)
        .bind(organisation_id)
        .execute(db)
        .await?
        .rows_affected();
    if fait == 0 {
        bail!("aucune organisation n° {organisation_id}");
    }
    Ok(())
}

/// Le groupe où entre un nouveau compte de l'école : son numéro, son nom et son
/// propriétaire. `None` s'il n'y en a pas, ou s'il n'est plus en service.
async fn groupe(db: &SqlitePool, organisation_id: i64) -> sqlx::Result<Option<(i64, String, i64)>> {
    sqlx::query_as(
        "SELECT s.id, s.name, s.user_id
           FROM organisations o JOIN spaces s ON s.id = o.groupe_id JOIN users u ON u.id = s.user_id
          WHERE o.id = ? AND u.organisation_id = o.id AND u.org_admin = 0
            AND u.suspended_at IS NULL AND s.archived_at IS NULL AND s.deleted_at IS NULL",
    )
    .bind(organisation_id)
    .fetch_optional(db)
    .await
}

/// Le nom du groupe, dit avant de créer le compte.
pub async fn groupe_nom(db: &SqlitePool, organisation_id: i64) -> sqlx::Result<Option<String>> {
    Ok(groupe(db, organisation_id).await?.map(|(_, nom, _)| nom))
}

/// Le compte vient de naître : il entre dans le groupe annoncé, sans invitation
/// à accepter. Un échec ne lui retire pas son compte.
pub async fn entrer_dans_le_groupe(db: &SqlitePool, organisation_id: i64, user: i64) {
    let entree = async {
        let Some((espace, _, proprietaire)) = groupe(db, organisation_id).await? else {
            return Ok(());
        };
        // D'abord Perso : sinon le groupe prend la première place, et l'élève y arrive.
        crate::spaces::ensure_defaults(db, user).await?;
        let invitation: i64 = sqlx::query_scalar(
            "INSERT INTO space_invitations (space_id, user_id, invited_by, created_at)
             VALUES (?, ?, ?, ?) RETURNING id",
        )
        .bind(espace)
        .bind(user)
        .bind(proprietaire)
        .bind(crate::time::now())
        .fetch_one(db)
        .await?;
        crate::spaces::accept_for(db, user, &[], invitation)
            .await?
            .map(|_| ())
            .map_err(crate::web::AppError::BadRequest)
    };
    let fait: crate::web::AppResult<()> = entree.await;
    if let Err(error) = fait {
        tracing::warn!(?error, "nouveau compte : groupe de la classe non rejoint");
    }
}

// ---------------------------------------------------------------------
// Connexion Microsoft Entra ID (migration 0056).
// ---------------------------------------------------------------------

/// Le locataire des comptes Microsoft personnels (MSA) : jamais une école.
pub const TID_COMPTES_PERSONNELS: &str = "9188040d-6c67-4c5b-b112-36a304b66dad";

/// Un identifiant de locataire Entra : un GUID `8-4-4-4-12` en minuscules.
pub fn tid_valable(tid: &str) -> bool {
    let groupes: Vec<&str> = tid.split('-').collect();
    groupes.iter().map(|g| g.len()).eq([8, 4, 4, 4, 12])
        && tid
            .chars()
            .all(|c| c == '-' || c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// Pose le locataire Entra d'une école (`dashu organisation microsoft`). Le
/// changer est refusé par la base dès qu'un compte y est lié (0056).
pub async fn microsoft(db: &SqlitePool, organisation_id: i64, tid: &str) -> anyhow::Result<()> {
    let tid = tid.trim().to_lowercase();
    if !tid_valable(&tid) {
        bail!(
            "identifiant de locataire invalide : {tid} (un GUID, le champ issuer de la découverte de l'école)"
        );
    }
    if tid == TID_COMPTES_PERSONNELS {
        bail!("{tid} est le locataire des comptes Microsoft personnels, pas celui d'une école");
    }
    let fait = sqlx::query("UPDATE organisations SET entra_tid = ? WHERE id = ?")
        .bind(&tid)
        .bind(organisation_id)
        .execute(db)
        .await
        .map_err(|e| match &e {
            sqlx::Error::Database(d) if d.message().contains("comptes Microsoft liés") => {
                anyhow::anyhow!("des comptes de l'organisation n° {organisation_id} sont déjà liés à son locataire : il ne change plus")
            }
            _ => e.into(),
        })?
        .rows_affected();
    if fait == 0 {
        bail!("aucune organisation n° {organisation_id}");
    }
    Ok(())
}

/// Options Premium de l'école (`dashu organisation premium`, `abonnement`).
pub async fn options_premium(
    db: &SqlitePool,
    organisation_id: i64,
    on: bool,
) -> anyhow::Result<()> {
    let fait = sqlx::query("UPDATE organisations SET options_premium = ? WHERE id = ?")
        .bind(on)
        .bind(organisation_id)
        .execute(db)
        .await?
        .rows_affected();
    if fait == 0 {
        bail!("aucune organisation n° {organisation_id}");
    }
    Ok(())
}

/// « Microsoft seul » (`dashu organisation microsoft-seul`) : refusé tant que
/// l'école n'a pas de locataire.
pub async fn microsoft_seul(db: &SqlitePool, organisation_id: i64, on: bool) -> anyhow::Result<()> {
    let mut tx = db.begin().await?;
    let fait = sqlx::query(
        "UPDATE organisations SET microsoft_seul = ? WHERE id = ? AND (? = 0 OR entra_tid IS NOT NULL)",
    )
    .bind(on)
    .bind(organisation_id)
    .bind(on)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if fait == 0 {
        bail!(
            "aucune organisation n° {organisation_id} avec un locataire Microsoft (dashu organisation microsoft d'abord)"
        );
    }
    if on {
        // Les iPhone connectés par mot de passe : revenir en arrière n'en
        // ranime aucun.
        sqlx::query(
            "DELETE FROM app_autorisations WHERE par_microsoft = 0
                AND user_id IN (SELECT id FROM users WHERE organisation_id = ?)",
        )
        .bind(organisation_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// L'adresse que l'administrateur Entra de l'école ouvre une fois pour
/// autoriser Survol chez elle (`adminconsent`). Le retour n'est qu'une page
/// fixe : `/auth/microsoft/consentement` ne lit aucun paramètre.
pub async fn consentement(
    db: &SqlitePool,
    organisation_id: i64,
    client_id: &str,
    base_url: &str,
) -> anyhow::Result<String> {
    let tid: Option<String> =
        sqlx::query_scalar("SELECT entra_tid FROM organisations WHERE id = ?")
            .bind(organisation_id)
            .fetch_optional(db)
            .await?
            .with_context(|| format!("aucune organisation n° {organisation_id}"))?;
    let tid = tid.with_context(|| {
        format!("l'organisation n° {organisation_id} n'a pas de locataire (dashu organisation microsoft d'abord)")
    })?;
    let mut url = url::Url::parse(&format!(
        "{}/{tid}/v2.0/adminconsent",
        crate::config::MICROSOFT_AUTORITE
    ))?;
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair(
            "scope",
            &format!(
                "openid profile email {}/User.Read",
                crate::config::MICROSOFT_GRAPH
            ),
        )
        .append_pair(
            "redirect_uri",
            &format!("{base_url}/auth/microsoft/consentement"),
        )
        .append_pair("state", &crate::web::csrf::random_token());
    Ok(url.into())
}

// ---------------------------------------------------------------------
// Console : `dashu organisation …`, lancée par Rémi sur le serveur.
// ---------------------------------------------------------------------

const USAGE: &str = "usage :
  dashu organisation creer <nom> <domaine> <adresse de l'administrateur d'école>
  dashu organisation lister
  dashu organisation totaux
  dashu organisation fermer <numéro> [--confirmer]
  dashu organisation plafond <numéro> <nombre de comptes>
  dashu organisation lien creer <numéro> [--jours N] [--par-jour N]
  dashu organisation lien revoquer <numéro>
  dashu organisation lien lister
  dashu organisation microsoft <numéro> <tid>
  dashu organisation microsoft-seul <numéro> on|off
  dashu organisation annuaire <numéro> on|off
  dashu organisation messagerie <numéro> on|off
  dashu organisation groupe <numéro> <numéro de l'espace>|off
  dashu organisation compte-admin <adresse> on|off
  dashu organisation lever-suspension <adresse>
  dashu organisation app <numéro> on|off
  dashu organisation consentement <numéro>
  dashu organisation premium <numéro> on|off";

/// `dashu organisation …`.
pub async fn cli(args: &[&str]) -> anyhow::Result<()> {
    let env = crate::config::Env::load();
    let url = env
        .get("DATABASE_URL")
        .unwrap_or_else(|| "sqlite://dashu.db".into());
    let text = match args {
        ["creer", nom, domaine, email] => {
            let db = crate::db::connect(&url)
                .await
                .context("ouverture de la base")?;
            let refusees = Refusees {
                api_user_email: env.get("API_USER_EMAIL"),
                allowed_emails_dans_env: env.get("ALLOWED_EMAILS").is_some(),
            };
            let result = creer(&db, nom, domaine, email, &refusees).await;
            db.close().await;
            let id = result?;
            format!(
                "Organisation n° {id} créée : {nom} ({domaine}).\n\
                 Administrateur d'école : {email}, sans mot de passe, plafond de 2 Go.\n\
                 Donne-lui un mot de passe :\n  \
                 dashu set-password {email}\n"
            )
        }
        ["lister"] => {
            let db = crate::db::connect(&url)
                .await
                .context("ouverture de la base")?;
            let result = lister(&db).await;
            db.close().await;
            result?
        }
        ["totaux"] => {
            let db = crate::db::connect(&url)
                .await
                .context("ouverture de la base")?;
            let result = totaux(&db).await;
            db.close().await;
            result?
        }
        ["plafond", id, max] => {
            let (id, max): (i64, i64) = (
                id.parse().context("numéro d'organisation attendu")?,
                max.parse().context("nombre de comptes attendu")?,
            );
            let db = crate::db::connect(&url)
                .await
                .context("ouverture de la base")?;
            let result = plafond(&db, id, max).await;
            db.close().await;
            result?;
            format!("Plafond de l'organisation n° {id} : {max} compte(s).\n")
        }
        ["groupe", id, espace] => {
            let id: i64 = id.parse().context("numéro d'organisation attendu")?;
            let espace = match *espace {
                "off" => None,
                n => Some(n.parse().context("numéro d'espace attendu, ou off")?),
            };
            let db = crate::db::connect(&url)
                .await
                .context("ouverture de la base")?;
            let result = groupe_regler(&db, id, espace).await;
            db.close().await;
            result?;
            match espace {
                Some(n) => format!(
                    "Organisation n° {id} : tout nouveau compte entre dans l'espace n° {n}.\n"
                ),
                None => {
                    format!("Organisation n° {id} : plus de groupe pour les nouveaux comptes.\n")
                }
            }
        }
        ["lien", "lister"] => {
            let db = crate::db::connect(&url)
                .await
                .context("ouverture de la base")?;
            let result = lien_lister(&db).await;
            db.close().await;
            result?
        }
        ["lien", "revoquer", id] => {
            let id: i64 = id.parse().context("numéro d'organisation attendu")?;
            let db = crate::db::connect(&url)
                .await
                .context("ouverture de la base")?;
            let result = lien_revoquer(&db, id).await;
            db.close().await;
            match result? {
                0 => format!("L'organisation n° {id} n'a aucun lien actif.\n"),
                _ => format!("Lien de l'organisation n° {id} révoqué.\n"),
            }
        }
        ["lien", "creer", id, options @ ..] => {
            let id: i64 = id.parse().context("numéro d'organisation attendu")?;
            let (jours, par_jour) = options_du_lien(options)?;
            // Sans liste d'adresses en base, un compte créé par le lien ne
            // pourrait pas se connecter (comme pour `creer`).
            if env.get("ALLOWED_EMAILS").is_some() {
                bail!(
                    "ALLOWED_EMAILS est posée dans l'environnement : un compte créé par le lien ne pourrait pas se connecter (dashu allowed-emails from-env d'abord)"
                );
            }
            let (config, db) = crate::config::Config::load(&env).await?;
            let result = lien_creer(&db, id, jours, par_jour).await;
            db.close().await;
            let clair = result?;
            format!(
                "Lien d'inscription de l'organisation n° {id} (valable {jours} jours, {par_jour} demandes par jour au plus) :\n  {}/rejoindre/{clair}\n\
                 Il n'est montré qu'une fois ; l'ancien lien, s'il y en avait un, ne marche plus.\n\
                 Il est public dès qu'il est diffusé : la défense, c'est le domaine de l'école et la boîte mail.\n",
                config.base_url
            )
        }
        ["microsoft", id, tid] => {
            let id: i64 = id.parse().context("numéro d'organisation attendu")?;
            let db = crate::db::connect(&url)
                .await
                .context("ouverture de la base")?;
            let result = microsoft(&db, id, tid).await;
            db.close().await;
            result?;
            format!(
                "Locataire Microsoft de l'organisation n° {id} : {}.\n\
                 Ensuite : dashu organisation consentement {id}, pour l'administrateur de l'école.\n",
                tid.trim().to_lowercase()
            )
        }
        ["premium", id, etat @ ("on" | "off")] => {
            let id: i64 = id.parse().context("numéro d'organisation attendu")?;
            let on = *etat == "on";
            let db = crate::db::connect(&url)
                .await
                .context("ouverture de la base")?;
            let result = options_premium(&db, id, on).await;
            db.close().await;
            result?;
            if on {
                format!(
                    "Organisation n° {id} : options Premium ouvertes (modules réservés grisés, « Passer à Premium », abonnement au mois). Avenant signé d'abord.\n"
                )
            } else {
                format!("Organisation n° {id} : options Premium fermées.\n")
            }
        }
        ["microsoft-seul", id, etat @ ("on" | "off")] => {
            let id: i64 = id.parse().context("numéro d'organisation attendu")?;
            let on = *etat == "on";
            let db = if on {
                // Sans l'application Microsoft, plus personne de l'école ne
                // pourrait se connecter. `off` reste toujours possible (secours).
                let (config, db) = crate::config::Config::load(&env).await?;
                if config.microsoft.is_none() {
                    db.close().await;
                    bail!(
                        "MICROSOFT_CLIENT_ID et MICROSOFT_CLIENT_SECRET ne sont pas posées : avec « Microsoft seul », plus personne de l'école ne pourrait se connecter"
                    );
                }
                db
            } else {
                crate::db::connect(&url)
                    .await
                    .context("ouverture de la base")?
            };
            let result = microsoft_seul(&db, id, on).await;
            db.close().await;
            result?;
            if on {
                format!(
                    "Organisation n° {id} : Microsoft seul (ni inscription par e-mail, ni mot de passe).\n\
                     Le secret client expire : le renouveler à temps, sinon `microsoft-seul {id} off` en secours.\n"
                )
            } else {
                format!("Organisation n° {id} : e-mail et mot de passe de nouveau acceptés.\n")
            }
        }
        ["messagerie", id, etat @ ("on" | "off")] => {
            let id: i64 = id.parse().context("numéro d'organisation attendu")?;
            let on = *etat == "on";
            let db = crate::db::connect(&url)
                .await
                .context("ouverture de la base")?;
            let result = crate::messagerie::regler(&db, id, on).await;
            db.close().await;
            result?;
            if on {
                format!(
                    "Organisation n° {id} : la messagerie est ouverte, si MESSAGERIE_ACTIVE=1. Avenant signé et préavis d'abord.\n"
                )
            } else {
                format!("Organisation n° {id} : la messagerie est fermée.\n")
            }
        }
        ["annuaire", id, etat @ ("on" | "off")] => {
            let id: i64 = id.parse().context("numéro d'organisation attendu")?;
            let on = *etat == "on";
            let db = crate::db::connect(&url)
                .await
                .context("ouverture de la base")?;
            let result = crate::annuaire::regler(&db, id, on).await;
            db.close().await;
            result?;
            if on {
                format!(
                    "Organisation n° {id} : l'annuaire « Mon école » est ouvert. Avenant signé et préavis de 15 jours aux comptes existants d'abord.\n"
                )
            } else {
                format!("Organisation n° {id} : l'annuaire « Mon école » est fermé.\n")
            }
        }
        ["compte-admin", email, etat @ ("on" | "off")] => {
            let db = crate::db::connect(&url)
                .await
                .context("ouverture de la base")?;
            let result = crate::signalements::regler_compte_admin(&db, email, *etat == "on").await;
            db.close().await;
            result?;
            if *etat == "on" {
                "Compte marqué : un signalement qui le vise va au référent de l'école de son auteur, jamais à l'administrateur de Survol.\n".into()
            } else {
                "Marque retirée : les prochains signalements qui le visent vont à l'administrateur de Survol.\n".into()
            }
        }
        ["lever-suspension", email] => {
            // La clé des notes vient avec la configuration.
            let (_, db) = crate::config::Config::load(&env).await?;
            let result = crate::empreintes::lever(&db, email).await;
            db.close().await;
            anyhow::ensure!(
                result?,
                "aucune suspension gardée pour cette adresse. Si le compte existe encore : Réglages › Instance › Signalements, « Réactiver »"
            );
            "Suspension levée : cette adresse peut de nouveau ouvrir un compte.\n".into()
        }
        ["app", id, etat @ ("on" | "off")] => {
            let id: i64 = id.parse().context("numéro d'organisation attendu")?;
            let on = *etat == "on";
            let db = crate::db::connect(&url)
                .await
                .context("ouverture de la base")?;
            let result = crate::appli::regler(&db, id, on).await;
            db.close().await;
            result?;
            if on {
                format!("Organisation n° {id} : l'app iPhone est ouverte à ses comptes.\n")
            } else {
                format!(
                    "Organisation n° {id} : l'app iPhone est fermée, tous ses téléphones sont déconnectés.\n"
                )
            }
        }
        ["consentement", id] => {
            let id: i64 = id.parse().context("numéro d'organisation attendu")?;
            let (config, db) = crate::config::Config::load(&env).await?;
            let Some(ms) = &config.microsoft else {
                db.close().await;
                bail!("MICROSOFT_CLIENT_ID et MICROSOFT_CLIENT_SECRET ne sont pas posées");
            };
            let result = consentement(&db, id, &ms.client_id, &config.base_url).await;
            db.close().await;
            format!(
                "À ouvrir une fois par un administrateur Entra de l'école (Cloud Application Administrator ou plus) :\n  {}\n",
                result?
            )
        }
        ["fermer", id, rest @ ..] if matches!(rest, [] | ["--confirmer"]) => {
            let id: i64 = id.parse().context("numéro d'organisation attendu")?;
            let (config, db) = crate::config::Config::load(&env).await?;
            let state = AppState::new(config, db.clone())?;
            let result = fermer(&state, id, !rest.is_empty()).await;
            db.close().await;
            result?
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    print!("{text}");
    Ok(())
}

/// `--jours N` et `--par-jour N` de `lien creer`, dans n'importe quel ordre.
fn options_du_lien(options: &[&str]) -> anyhow::Result<(i64, i64)> {
    let (mut jours, mut par_jour) = (LIEN_JOURS, LIEN_PAR_JOUR);
    let mut rest = options.iter();
    while let Some(option) = rest.next() {
        let cible = match *option {
            "--jours" => &mut jours,
            "--par-jour" => &mut par_jour,
            autre => bail!("option inconnue : {autre}"),
        };
        *cible = rest
            .next()
            .and_then(|valeur| valeur.parse().ok())
            .with_context(|| format!("un nombre est attendu après {option}"))?;
    }
    Ok((jours, par_jour))
}

/// Adresses que `organisation creer` refuse, lues dans l'environnement.
#[derive(Default)]
pub struct Refusees {
    /// Le compte du jeton d'environnement de l'API (`API_USER_EMAIL`) : il
    /// contournerait le refus des jetons pour les comptes d'organisation.
    pub api_user_email: Option<String>,
    /// `ALLOWED_EMAILS` posée : la liste vient du fichier, la base n'y peut rien.
    pub allowed_emails_dans_env: bool,
}

/// Crée une organisation, son domaine et le compte de son administrateur
/// d'école (sans mot de passe, plafond de 2 Go), en une transaction. Refuse
/// s'il n'y a pas encore d'administrateur d'installation (sinon
/// `ensure_admin` aurait pu en faire un de l'école), et refuse toute adresse
/// qui a déjà un compte : un compte existant n'est jamais rattaché.
pub async fn creer(
    db: &SqlitePool,
    nom: &str,
    domaine: &str,
    email: &str,
    refusees: &Refusees,
) -> anyhow::Result<i64> {
    let nom = nom.trim();
    let domaine = domaine.trim().trim_start_matches('@').to_lowercase();
    let email = email.trim().to_lowercase();
    if nom.is_empty() {
        bail!("nom d'organisation vide");
    }
    if !crate::instance::valid_email(&format!("x@{domaine}")) {
        bail!("domaine invalide : {domaine} (exemple : my-digital-school.org)");
    }
    if !crate::instance::valid_email(&email) {
        bail!("adresse invalide : {email}");
    }
    if refusees.allowed_emails_dans_env {
        bail!(
            "ALLOWED_EMAILS est posée dans l'environnement : la liste des adresses ne se change pas depuis la base (dashu allowed-emails from-env d'abord)"
        );
    }
    if refusees
        .api_user_email
        .as_deref()
        .is_some_and(|api| api.trim().eq_ignore_ascii_case(&email))
    {
        bail!(
            "{email} est le compte de l'API (API_USER_EMAIL) : il ne peut pas être dans une organisation"
        );
    }

    let mut tx = db.begin().await?;
    let admin = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM users WHERE is_admin = 1) AS "admin!: bool""#
    )
    .fetch_one(&mut *tx)
    .await?;
    if !admin {
        bail!(
            "aucun administrateur d'installation : termine d'abord l'installation (/setup ou dashu set-password)"
        );
    }
    let pris = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM users WHERE email = ?) AS "pris!: bool""#,
        email
    )
    .fetch_one(&mut *tx)
    .await?;
    if pris {
        bail!(
            "{email} a déjà un compte : un compte existant n'est jamais rattaché à une organisation"
        );
    }
    let now = crate::time::now();
    let id = sqlx::query!(
        "INSERT INTO organisations (nom, created_at) VALUES (?, ?)",
        nom,
        now
    )
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    sqlx::query!(
        "INSERT INTO organisation_domaines (organisation_id, domaine) VALUES (?, ?)",
        id,
        domaine
    )
    .execute(&mut *tx)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => {
            anyhow::anyhow!("le domaine {domaine} est déjà celui d'une autre organisation")
        }
        _ => e.into(),
    })?;
    let user = sqlx::query!(
        // `session_epoch` au hasard : voir `auth::set_password`.
        "INSERT INTO users (email, created_at, session_epoch, organisation_id, org_admin)
         VALUES (?, ?, 1 + abs(random() % 1000000000000), ?, 1)",
        email,
        now,
        id
    )
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    crate::files::quota::write_cap(&mut tx, user, &email, None, Some(QUOTA_OCTETS)).await?;
    crate::instance::allow(&mut *tx, &email, None).await?;
    tx.commit().await?;
    Ok(id)
}

/// Une ligne par organisation : numéro, nom, domaines, comptes, état.
pub async fn lister(db: &SqlitePool) -> anyhow::Result<String> {
    let rows = sqlx::query!(
        r#"SELECT o.id AS "id!", o.nom, o.closed_at,
                  (SELECT group_concat(domaine, ', ') FROM organisation_domaines d
                    WHERE d.organisation_id = o.id) AS "domaines?: String",
                  (SELECT count(*) FROM users u WHERE u.organisation_id = o.id) AS "comptes!: i64"
           FROM organisations o ORDER BY o.id"#
    )
    .fetch_all(db)
    .await?;
    if rows.is_empty() {
        return Ok("Aucune organisation.\n".into());
    }
    Ok(rows
        .into_iter()
        .map(|r| {
            let etat = if r.closed_at.is_some() {
                " (fermée)"
            } else {
                ""
            };
            format!(
                "{} · {} · {} · {} compte(s){etat}\n",
                r.id,
                r.nom,
                r.domaines.unwrap_or_default(),
                r.comptes
            )
        })
        .collect())
}

/// Les élèves actifs par semaine de chaque organisation ouverte, comme sur
/// « Gérer l'école » : masqués sous 5 personnes, arrondis à 5. Toutes les
/// semaines gardées, pour les bilans.
pub async fn totaux(db: &SqlitePool) -> anyhow::Result<String> {
    let ecoles: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, nom FROM organisations WHERE closed_at IS NULL ORDER BY id")
            .fetch_all(db)
            .await?;
    if ecoles.is_empty() {
        return Ok("Aucune organisation.\n".into());
    }
    let mut texte = String::new();
    for (id, nom) in ecoles {
        texte += &format!("{id} · {nom} · élèves actifs par semaine\n");
        for s in crate::ecole::actifs_par_semaine(db, id).await? {
            let nombres = match (s.actifs, s.reguliers) {
                (Some(n), Some(r)) => format!("au moins un jour, {n} ; au moins trois jours, {r}"),
                (Some(n), None) => format!("au moins un jour, {n} ; au moins trois jours, masqué"),
                (None, _) => "masqué (moins de 5 personnes)".into(),
            };
            texte += &format!("  {} : {nombres}\n", s.dates);
        }
    }
    Ok(texte)
}

/// Clôture : l'organisation est marquée fermée (ses comptes ne se connectent
/// plus), puis chaque compte est supprimé définitivement (`delete_account` :
/// ses espaces sont effacés, pas mis à la corbeille), l'administrateur
/// d'école en dernier. Sans `confirmer`, ne fait que dire ce qui partirait.
/// Une panne au milieu laisse les comptes restants : relancer finit le travail.
pub async fn fermer(state: &AppState, id: i64, confirmer: bool) -> anyhow::Result<String> {
    let nom = sqlx::query_scalar!("SELECT nom FROM organisations WHERE id = ?", id)
        .fetch_optional(&state.db)
        .await?
        .with_context(|| format!("aucune organisation n° {id}"))?;
    if confirmer {
        // Fermée d'abord, comptes listés ensuite : une inscription qui se
        // confirme pendant ce temps ne crée plus de compte (la confirmation
        // refuse une organisation fermée), donc aucun compte n'échappe à la
        // liste. Les jetons de vérification en attente partent avec.
        let now = crate::time::now();
        let mut tx = state.db.begin().await?;
        sqlx::query!(
            "UPDATE organisations SET closed_at = coalesce(closed_at, ?) WHERE id = ?",
            now,
            id
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!("DELETE FROM email_tokens WHERE organisation_id = ?", id)
            .execute(&mut *tx)
            .await?;
        // Les signalements aussi, traités ou non, avec leur journal : ils
        // survivent aux comptes, pas à l'école. Celui qui les fait et celui
        // qu'ils visent sont de la même école (0052).
        sqlx::query("DELETE FROM signalements WHERE organisation_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        // La ligne de l'école fermée reste : la cascade ne suffit pas.
        sqlx::query("DELETE FROM semaines_ecole WHERE organisation_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        crate::empreintes::oublier_ecole(&mut tx, id).await?;
        tx.commit().await?;
    }
    let comptes = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM users WHERE organisation_id = ? ORDER BY org_admin, id"#,
        id
    )
    .fetch_all(&state.db)
    .await?;
    if !confirmer {
        return Ok(format!(
            "{nom} : {} compte(s) et tout leur contenu seront supprimés définitivement, sans corbeille.\n\
             Relance avec --confirmer pour fermer l'organisation.\n",
            comptes.len()
        ));
    }
    for (fait, user) in comptes.iter().enumerate() {
        crate::settings::suppression::delete_account(state, *user)
            .await
            .map_err(|error| match error {
                AppError::Internal(error) => error,
                AppError::Unavailable(why) | AppError::BadRequest(why) => anyhow::anyhow!(why),
                _ => anyhow::anyhow!("suppression refusée"),
            })
            .with_context(|| {
                format!(
                    "compte n° {user} : {fait} compte(s) supprimé(s) sur {} ; relance la commande pour finir",
                    comptes.len()
                )
            })?;
    }
    Ok(format!(
        "{nom} fermée : {} compte(s) supprimé(s) définitivement.\n",
        comptes.len()
    ))
}
