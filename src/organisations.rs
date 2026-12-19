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
/// 24 heures, réussies ou non (R4).
pub const INVITATIONS_PAR_JOUR: i64 = 10;
/// Jours gardés dans `activite_jour` (purge horaire).
pub const ACTIVITE_JOURS: i64 = 90;

/// Réponse unique à l'invitation d'un compte d'organisation, que la personne
/// ait un compte dans l'école ou non : pas de moyen de sonder qui en a un.
pub const INVITATION_NEUTRE: &str =
    "Si cette personne a un compte dans ton école, elle recevra l'invitation.";
/// Refus au-delà de [`INVITATIONS_PAR_JOUR`].
pub const INVITATIONS_EPUISEES: &str =
    "Tu as déjà fait 10 invitations aujourd'hui : réessaie demain.";

/// Accès à un espace qui croise deux organisations (propriétaire et membre) :
/// zéro ligne attendue, au démarrage et à la fin des tests d'organisation.
pub const CROISEMENTS: &str = "SELECT a.user_id, a.space_id FROM space_access a
  JOIN spaces s ON s.id = a.space_id
  JOIN users m ON m.id = a.user_id JOIN users o ON o.id = s.user_id
 WHERE m.organisation_id IS NOT o.organisation_id";

/// Les accès qui croisent deux organisations (compte, espace).
pub async fn croisements(db: impl SqliteExecutor<'_>) -> sqlx::Result<Vec<(i64, i64)>> {
    sqlx::query_as(CROISEMENTS).fetch_all(db).await
}

/// L'erreur vient d'un déclencheur d'isolement de 0052 : à traiter comme un
/// refus ordinaire, pas comme une panne.
pub fn refus_de_la_base(error: &sqlx::Error) -> bool {
    matches!(error, sqlx::Error::Database(e) if e.message().contains("organisation différente"))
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
// Console : `dashu organisation …`, lancée par Rémi sur le serveur.
// ---------------------------------------------------------------------

const USAGE: &str = "usage :
  dashu organisation creer <nom> <domaine> <adresse de l'administrateur d'école>
  dashu organisation lister
  dashu organisation fermer <numéro> [--confirmer]";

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
                 Relance dashu pour que son adresse puisse se connecter, puis donne-lui un mot de passe :\n  \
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
    .await?;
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
    let now = crate::time::now();
    sqlx::query!(
        "UPDATE organisations SET closed_at = coalesce(closed_at, ?) WHERE id = ?",
        now,
        id
    )
    .execute(&state.db)
    .await?;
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
