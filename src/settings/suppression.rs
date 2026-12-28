//! Suppression d'un compte (avis RGPD du 16 décembre 2026) : par le compte
//! lui-même (Réglages › Données, après l'export) ou par l'administrateur
//! (Réglages › Instance). Le compte administrateur ne se supprime pas.
//!
//! Sur le site (un formulaire, jeton CSRF) et dans l'app iPhone
//! (`appli::compte`, son propre compte seulement), jamais par l'API ni par MCP.
//! Toujours avec le mot de passe de celui qui agit, ou, pour un compte Google ou
//! Microsoft sans mot de passe, une connexion de moins de dix minutes.
//!
//! Ordre, pour ne rien perdre de ce qui appartient aux autres :
//! 0. son abonnement Stripe actif est arrêté (Stripe injoignable : on
//!    s'arrête, rien n'est supprimé) ;
//! 1. la mémoire du compte (service injoignable : on s'arrête, rien n'est
//!    supprimé) ;
//! 2. dans une seule transaction : ce qu'il a créé dans les espaces des
//!    autres passe à leur propriétaire (sinon `ON DELETE CASCADE` l'effacerait),
//!    ses propres espaces sont effacés (corbeille comprise), puis ses
//!    sessions, son adresse autorisée, son journal de quota et le compte ;
//! 3. après le commit : la permission Google Agenda retirée chez Google (au
//!    mieux ; le jeton est lu avant la transaction), puis les fichiers du
//!    disque, envois et conversions en cours compris.

use askama::Template;
use axum::extract::{Path, State};
use axum::response::Response;
use serde::Deserialize;

use crate::AppState;
use crate::auth::password;
use crate::auth::session::{Ctx, SIGNED_IN_AT, Shell};
use crate::memoire::locataire::supprimer_du_compte;
use crate::settings::instance::is_admin;
use crate::spaces::person_name;
use crate::time;
use crate::web::{self, AppError, AppResult, see_other};

/// Délai après la connexion pendant lequel un compte sans mot de passe peut
/// confirmer la suppression.
const RECENT_SIGN_IN: i64 = 600;
/// Page de suppression de son propre compte.
pub(crate) const OWN: &str = "/settings/donnees/supprimer";

/// Connexion assez récente pour confirmer sans mot de passe.
pub fn recently_signed_in(at: Option<i64>, now: i64) -> bool {
    at.is_some_and(|at| at <= now && now - at <= RECENT_SIGN_IN)
}

/// Le compte à supprimer, et ce que la page en dit.
pub(crate) struct Target {
    id: i64,
    email: String,
    name: String,
    admin: bool,
    /// Ses espaces partagés avec d'autres : ils disparaissent pour eux.
    shared: Vec<String>,
}

pub(crate) async fn target(state: &AppState, id: i64) -> AppResult<Target> {
    let row = sqlx::query!(
        r#"SELECT email, first_name, last_name, is_admin AS "admin!: bool"
           FROM users WHERE id = ?"#,
        id
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or(AppError::NotFound)?;
    let shared = sqlx::query_scalar!(
        "SELECT s.name FROM spaces s
         WHERE s.user_id = ? AND s.trash_of IS NULL AND s.deleted_at IS NULL
           AND EXISTS (SELECT 1 FROM space_members m WHERE m.space_id = s.id)
         ORDER BY s.position",
        id
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Target {
        id,
        name: person_name(&row.first_name, &row.last_name, &row.email),
        email: row.email,
        admin: row.admin,
        shared,
    })
}

/// Pourquoi ce compte ne se supprime pas, sinon `None`.
fn refusal(state: &AppState, target: &Target) -> Option<&'static str> {
    if target.admin {
        Some("Le compte administrateur ne se supprime pas.")
    } else if state
        .config
        .api
        .as_ref()
        .is_some_and(|api| api.user_email.eq_ignore_ascii_case(&target.email))
    {
        Some("C'est le compte de l'API (API_USER_EMAIL) : dashu ne démarrerait plus sans lui.")
    } else {
        None
    }
}

#[derive(Template)]
#[template(path = "settings/account_delete.html")]
struct DeletePage {
    shell: Shell,
    /// Son propre compte (sinon : l'administrateur supprime celui d'un autre).
    own: bool,
    /// Le sien, et suspendu : la page dit qu'une empreinte reste.
    suspendu: bool,
    /// Le sien, messagerie allumée : la page dit que ses messages restent.
    messagerie: bool,
    name: String,
    shared: Vec<String>,
    refusal: Option<&'static str>,
    action: String,
    back: &'static str,
    /// Celui qui agit confirme avec son mot de passe ; sinon, par une
    /// connexion récente (`recent`).
    with_password: bool,
    recent: bool,
}

async fn page(ctx: Ctx, state: &AppState, target: Target, own: bool) -> AppResult<Response> {
    let at = ctx.session.get::<i64>(SIGNED_IN_AT).await?;
    let page = DeletePage {
        own,
        suspendu: own
            && ctx.signalement
            && crate::signalements::suspendu(&state.db, ctx.user.id).await?,
        messagerie: own && state.config.messagerie,
        refusal: refusal(state, &target),
        action: if own {
            OWN.to_string()
        } else {
            admin_url(target.id)
        },
        back: if own {
            "/settings/donnees"
        } else {
            "/settings/instance"
        },
        with_password: ctx.user.has_password,
        recent: recently_signed_in(at, time::now()),
        name: target.name,
        shared: target.shared,
        shell: ctx.shell("settings").await?,
    };
    Ok(web::html(page))
}

fn admin_url(id: i64) -> String {
    format!("/settings/instance/comptes/{id}/supprimer")
}

async fn require_admin(state: &AppState, ctx: &Ctx) -> AppResult<()> {
    if is_admin(&state.db, ctx.user.id).await? {
        Ok(())
    } else {
        Err(AppError::NotFound)
    }
}

/// `GET /settings/donnees/supprimer`
pub async fn own_page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    let target = target(&state, ctx.user.id).await?;
    page(ctx, &state, target, true).await
}

/// `GET /settings/instance/comptes/{id}/supprimer` (administrateur).
pub async fn admin_page(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    require_admin(&state, &ctx).await?;
    let target = target(&state, id).await?;
    page(ctx, &state, target, false).await
}

#[derive(Deserialize)]
pub struct ConfirmForm {
    #[serde(default)]
    password: String,
}

/// `POST /settings/donnees/supprimer`
pub async fn own_delete(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<ConfirmForm>,
) -> AppResult<Response> {
    let id = ctx.user.id;
    confirm(ctx, &state, id, true, form).await
}

/// `POST /settings/instance/comptes/{id}/supprimer` (administrateur).
pub async fn admin_delete(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<ConfirmForm>,
) -> AppResult<Response> {
    require_admin(&state, &ctx).await?;
    confirm(ctx, &state, id, false, form).await
}

/// Pourquoi rien n'a été supprimé.
pub(crate) enum Refus {
    /// Ce compte ne se supprime pas ([`refusal`]).
    Compte(&'static str),
    MotDePasse,
    /// Compte sans mot de passe, connecté depuis trop longtemps.
    Connexion,
}

impl Refus {
    pub(crate) fn message(&self) -> &'static str {
        match self {
            Self::Compte(why) => why,
            Self::MotDePasse => "Mot de passe incorrect : rien n'a été supprimé.",
            Self::Connexion => {
                "Reconnecte-toi pour confirmer, puis recommence dans les 10 minutes : rien n'a été supprimé."
            }
        }
    }
}

/// Celui qui agit, et de quoi prouver que c'est bien lui : son mot de passe, ou
/// une connexion récente s'il n'en a pas (compte Google ou Microsoft).
pub(crate) struct Acteur {
    pub id: i64,
    pub a_mot_de_passe: bool,
    pub saisie: String,
    pub connecte_le: Option<i64>,
}

/// Supprime le compte `target`, si rien ne s'y oppose et si [`Acteur`] prouve
/// que c'est lui. Rend vrai si l'adresse reste autorisée par `dashu.env` : une
/// connexion Google recréerait un compte vide.
pub(crate) async fn supprimer(
    state: &AppState,
    acteur: Acteur,
    target: &Target,
) -> AppResult<Result<bool, Refus>> {
    if let Some(why) = refusal(state, target) {
        return Ok(Err(Refus::Compte(why)));
    }
    if acteur.a_mot_de_passe {
        if !password::est_le_sien(&state.db, acteur.id, acteur.saisie).await? {
            return Ok(Err(Refus::MotDePasse));
        }
    } else if !recently_signed_in(acteur.connecte_le, time::now()) {
        return Ok(Err(Refus::Connexion));
    }
    delete_account(state, target.id).await?;
    tracing::info!("compte supprimé");
    let in_env = state.config.from_env.allowed_emails && state.config.is_allowed(&target.email);
    if in_env {
        tracing::warn!("compte supprimé, adresse encore autorisée dans dashu.env");
    }
    Ok(Ok(in_env))
}

async fn confirm(
    ctx: Ctx,
    state: &AppState,
    id: i64,
    own: bool,
    form: ConfirmForm,
) -> AppResult<Response> {
    let back = if own { OWN.to_string() } else { admin_url(id) };
    let target = target(state, id).await?;
    let acteur = Acteur {
        id: ctx.user.id,
        a_mot_de_passe: ctx.user.has_password,
        saisie: form.password,
        connecte_le: ctx.session.get::<i64>(SIGNED_IN_AT).await?,
    };
    let in_env = match supprimer(state, acteur, &target).await {
        Ok(Ok(in_env)) => in_env,
        Ok(Err(refus)) => {
            ctx.flash_error(refus.message()).await?;
            return Ok(see_other(&back));
        }
        Err(AppError::Unavailable(message)) => {
            ctx.flash_error(message).await?;
            return Ok(see_other(&back));
        }
        Err(error) => return Err(error),
    };
    if own {
        let _ = ctx.session.flush().await;
        return Ok(see_other("/login?compte=supprime"));
    }
    let mut message = format!("Compte de {} supprimé.", target.email);
    if in_env {
        message.push_str(" Son adresse reste autorisée dans dashu.env : retire-la sur le serveur (dashu-compte), sinon une connexion recrée un compte vide.");
    }
    ctx.flash_ok(message).await?;
    Ok(see_other("/settings/instance"))
}

/// Supprime un compte qui n'est pas l'administrateur (voir l'en-tête du
/// module pour l'ordre). Rend vrai si son adresse était dans la liste des
/// adresses autorisées en base. `AppError::Unavailable` porte le message à
/// montrer : mémoire non supprimée (rien d'autre n'est touché), ou base en
/// échec après la mémoire (le reste est intact, un nouvel essai le finit).
pub(crate) async fn delete_account(state: &AppState, user: i64) -> AppResult<()> {
    // 0. L'abonnement Stripe, sinon il serait encore prélevé (refus si
    // Stripe ne répond pas : rien n'est touché). Aucune page de paiement ne
    // s'ouvre tant que le verrou rendu est tenu : jusqu'à la fin.
    let _paiement = crate::abonnement::arreter_avant_suppression(state, user).await?;
    // 1. La mémoire d'abord : sans elle, son dossier resterait orphelin.
    forget_memory(state, user).await.map_err(|error| match error {
        AppError::Unavailable(why) => AppError::Unavailable(format!(
            "La mémoire du compte n'a pas pu être supprimée ({why}) : rien n'a été supprimé. Réessaie plus tard."
        )),
        error => error,
    })?;
    // 2. La base, en une transaction.
    let (keys, google_token, en_cours) = match erase_in_db(state, user).await {
        Ok(done) => done,
        Err(error) => {
            tracing::error!(
                ?error,
                "suppression de compte : la base a échoué après la mémoire"
            );
            return Err(AppError::Unavailable(
                "La mémoire du compte est déjà supprimée, mais pas le reste (erreur de la base) : réessaie.".into(),
            ));
        }
    };
    // Ses pages ouvertes, et celles des membres de ses espaces, sortent des notes.
    state.live.acces_revus(&state.db).await;
    // 3. Après le commit seulement : la permission Google (au mieux, un échec
    // est journalisé), le disque, le ménage des tags.
    if let Some(token) = google_token {
        crate::calendar::google::revoke(state, &token).await;
    }
    crate::trash::remove_from_disk(state, keys).await;
    en_cours.effacer(state).await;
    if let Err(error) = crate::notes::prune_orphan_tags(&state.db, 0).await {
        tracing::warn!(?error, "ménage des tags après une suppression de compte");
    }
    Ok(())
}

async fn forget_memory(state: &AppState, user: i64) -> AppResult<()> {
    // Sans jeton `service` (mémoire non ouverte), le client de base ne sait pas
    // supprimer un locataire : même sort que sans service du tout.
    match state.memoire.as_ref().filter(|m| m.ouverte()) {
        Some(memoire) => supprimer_du_compte(state, memoire, user).await,
        None => {
            let tenant = sqlx::query_scalar!(
                "SELECT locataire FROM memoire_locataires WHERE user_id = ?",
                user
            )
            .fetch_optional(&state.db)
            .await?;
            if tenant.is_some() {
                return Err(AppError::Unavailable(
                    "service de mémoire non configuré".into(),
                ));
            }
            Ok(())
        }
    }
}

/// Ce qui est sur le disque sans être encore un fichier rangé : les envois
/// commencés et les dossiers des conversions.
struct EnCours {
    envois: Vec<String>,
    taches: Vec<i64>,
}

impl EnCours {
    /// Au mieux : le ménage de chaque heure repasse sur ce qui resterait.
    async fn effacer(self, state: &AppState) {
        use crate::tools::{job_dir, telechargeur};
        if let Some(files) = &state.config.files {
            for id in self.envois {
                let _ = tokio::fs::remove_file(crate::files::part_path(&files.dir, &id)).await;
            }
        }
        if let Some(travail) = &state.config.work_dir {
            for id in self.taches {
                let _ = tokio::fs::remove_dir_all(job_dir(travail, id)).await;
                let _ = tokio::fs::remove_dir_all(telechargeur::job_dir(travail, id)).await;
            }
        }
    }
}

/// Tout ce qui est en base, en une transaction. Rend les clés des fichiers à
/// effacer du disque, le jeton Google (lu avant, révoqué par l'appelant
/// après le commit) et ce qui était en cours. L'adresse autorisée est relue en
/// base à chaque connexion : aucune relance de dashu n'est utile.
async fn erase_in_db(
    state: &AppState,
    user: i64,
) -> AppResult<(Vec<String>, Option<String>, EnCours)> {
    let google_token = crate::calendar::google::refresh_token(state, user).await?;
    let email = sqlx::query_scalar!("SELECT email FROM users WHERE id = ?", user)
        .fetch_one(&state.db)
        .await?
        .to_lowercase();
    let mut tx = state.db.begin().await?;

    // 3. Ce qu'il a créé dans les espaces des autres (corbeilles comprises)
    // passe au propriétaire de l'espace, comme quand on quitte un espace.
    // Ses tags sur ces notes et fichiers deviennent ceux du propriétaire.
    sqlx::query!(
        "INSERT OR IGNORE INTO tags (user_id, name)
         SELECT DISTINCT s.user_id, t.name FROM note_tags nt
         JOIN tags t ON t.id = nt.tag_id JOIN notes n ON n.id = nt.note_id
         JOIN spaces s ON s.id = n.space_id
         WHERE t.user_id = ?1 AND s.user_id <> ?1
         UNION
         SELECT DISTINCT s.user_id, t.name FROM file_tags ft
         JOIN tags t ON t.id = ft.tag_id JOIN files f ON f.id = ft.file_id
         JOIN spaces s ON s.id = f.space_id
         WHERE t.user_id = ?1 AND s.user_id <> ?1",
        user
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT OR IGNORE INTO note_tags (note_id, tag_id)
         SELECT nt.note_id, o.id FROM note_tags nt
         JOIN tags t ON t.id = nt.tag_id JOIN notes n ON n.id = nt.note_id
         JOIN spaces s ON s.id = n.space_id
         JOIN tags o ON o.user_id = s.user_id AND o.name = t.name
         WHERE t.user_id = ?1 AND s.user_id <> ?1",
        user
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT OR IGNORE INTO file_tags (file_id, tag_id)
         SELECT ft.file_id, o.id FROM file_tags ft
         JOIN tags t ON t.id = ft.tag_id JOIN files f ON f.id = ft.file_id
         JOIN spaces s ON s.id = f.space_id
         JOIN tags o ON o.user_id = s.user_id AND o.name = t.name
         WHERE t.user_id = ?1 AND s.user_id <> ?1",
        user
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE notes SET user_id = (SELECT s.user_id FROM spaces s WHERE s.id = notes.space_id)
         WHERE user_id = ?1 AND space_id IN (SELECT id FROM spaces WHERE user_id <> ?1)",
        user
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE folders SET user_id = (SELECT s.user_id FROM spaces s WHERE s.id = folders.space_id)
         WHERE user_id = ?1 AND space_id IN (SELECT id FROM spaces WHERE user_id <> ?1)",
        user
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE tasks SET user_id = (SELECT s.user_id FROM spaces s WHERE s.id = tasks.space_id)
         WHERE user_id = ?1 AND space_id IN (SELECT id FROM spaces WHERE user_id <> ?1)",
        user
    )
    .execute(&mut *tx)
    .await?;
    // Les agendas partagés avec un groupe lui restent aussi (dit avant de partager).
    crate::calendar::groupe::confier(&mut tx, user, None).await?;
    // Temporaire (onglet Outils) reste à son auteur : effacé plus bas.
    sqlx::query!(
        "UPDATE files SET user_id = (SELECT s.user_id FROM spaces s WHERE s.id = files.space_id)
         WHERE user_id = ?1 AND expires_at IS NULL
           AND space_id IN (SELECT id FROM spaces WHERE user_id <> ?1)",
        user
    )
    .execute(&mut *tx)
    .await?;

    // Envois et conversions en cours : les siens, et ceux des membres de ses
    // espaces, qui disparaissent aussi.
    let en_cours = EnCours {
        envois: sqlx::query_scalar(
            "SELECT id FROM uploads
              WHERE user_id = ?1 OR space_id IN (SELECT id FROM spaces WHERE user_id = ?1)",
        )
        .bind(user)
        .fetch_all(&mut *tx)
        .await?,
        taches: sqlx::query_scalar(
            "SELECT id FROM jobs
              WHERE user_id = ?1 OR space_id IN (SELECT id FROM spaces WHERE user_id = ?1)",
        )
        .bind(user)
        .fetch_all(&mut *tx)
        .await?,
    };

    // 4. Ses propres espaces, corbeilles comprises, et ce qui reste de ses
    // fichiers ailleurs (Temporaire) : les clés pour le disque.
    let own = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM spaces WHERE user_id = ? AND trash_of IS NULL"#,
        user
    )
    .fetch_all(&mut *tx)
    .await?;
    let mut keys = Vec::new();
    for space in own {
        keys.extend(crate::trash::erase_space_in(&mut tx, space).await?);
    }
    keys.extend(
        sqlx::query_scalar!(
            r#"DELETE FROM files WHERE user_id = ? RETURNING storage_key AS "key!""#,
            user
        )
        .fetch_all(&mut *tx)
        .await?,
    );

    // 5. Ses sessions (celles que la table des appareils connaît ; les
    // autres tombent sur `session_epoch`, voir `auth::session`).
    sqlx::query!(
        "DELETE FROM sessions WHERE id IN (SELECT session_id FROM user_sessions WHERE user_id = ?)",
        user
    )
    .execute(&mut *tx)
    .await?;
    // 6. Son adresse autorisée et son journal de quota (qui gardent l'e-mail).
    sqlx::query!("DELETE FROM allowed_emails WHERE email = ?", email)
        .execute(&mut *tx)
        .await?;
    sqlx::query!("DELETE FROM quota_changes WHERE lower(email) = ?", email)
        .execute(&mut *tx)
        .await?;
    // Le lien de vérification d'une école ne connaît que l'adresse. Ouvert, il
    // part ; utilisé, il compte encore dans le plafond du lien, sans l'adresse.
    sqlx::query("DELETE FROM email_tokens WHERE email = ? AND used_at IS NULL")
        .bind(&email)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE email_tokens SET email = '' WHERE email = ?")
        .bind(&email)
        .execute(&mut *tx)
        .await?;
    // Son numéro peut resservir : il part aussi de là où la cascade ne va pas.
    for sql in [
        "UPDATE notes SET deleted_by = NULL WHERE deleted_by = ?",
        "UPDATE files SET deleted_by = NULL WHERE deleted_by = ?",
        "UPDATE folders SET deleted_by = NULL WHERE deleted_by = ?",
        // Le nom de son jeton aussi ; la version reste avec la note de l'autre.
        "UPDATE note_versions SET user_id = NULL, via = NULL WHERE user_id = ?",
        "UPDATE signalements SET cible_id = -id WHERE cible_type = 'profil' AND cible_id = ?",
    ] {
        sqlx::query(sql).bind(user).execute(&mut *tx).await?;
    }
    // Suspendu : l'empreinte de son adresse reste (`empreintes`), rien d'autre.
    // Éteint (`SIGNALEMENT_ACTIF`), rien : la Confidentialité ne l'annonce pas.
    if state.config.signalement {
        crate::empreintes::garder(&mut tx, user, &email, time::now()).await?;
    }
    // 7. Le compte ; la cascade emporte le reste (jetons, OAuth, Google,
    // notifications, agendas, invitations, réglages). Jamais l'administrateur.
    let gone = sqlx::query!("DELETE FROM users WHERE id = ? AND is_admin = 0", user)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if gone != 1 {
        return Err(AppError::Forbidden);
    }
    // Les mots de ses notes quittent aussi l'index de recherche.
    crate::notes::cle::compacter_index(&mut tx).await?;
    tx.commit().await?;
    Ok((keys, google_token, en_cours))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connexion_recente() {
        let now = 1_000_000;
        assert!(recently_signed_in(Some(now), now));
        assert!(recently_signed_in(Some(now - RECENT_SIGN_IN), now));
        assert!(!recently_signed_in(Some(now - RECENT_SIGN_IN - 1), now));
        // Pas d'heure (session d'avant), ou une heure dans le futur.
        assert!(!recently_signed_in(None, now));
        assert!(!recently_signed_in(Some(now + 5), now));
    }
}
