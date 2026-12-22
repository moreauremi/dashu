//! Demander à écrire à un compte personnel par son `@nom` exact (décision de
//! Rémi, 23 décembre 2026), quand on ne partage aucun espace avec lui.
//!
//! Une règle tient tout le fichier : **l'expéditeur n'apprend rien**. Nom
//! inconnu, compte d'école, bloqué, suspendu, sans accord, demandes éteintes,
//! trop de demandes reçues, ou demande refusée : la même ligne « Demande
//! envoyée », jusqu'à la même date. D'où une ligne en base même quand personne
//! ne la recevra (`pour_id` vide), les mêmes requêtes dans tous les cas, et des
//! plafonds qui comptent toutes les demandes. Seule une acceptation se voit.
//! (Qu'un `@nom` existe s'apprend déjà par l'invitation à un espace, si la
//! personne se laisse trouver ; ici, on cache le refus, le blocage et le
//! réglage.)
//!
//! Aucun texte libre ne part avec la demande, seulement le nom et le `@nom`.
//! Recevoir des demandes est éteint pour tous tant que la personne n'a pas dit
//! oui : l'accord à Messages portait sur les personnes de ses espaces.

use axum::extract::State;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::SqlitePool;

use super::accord::donne;
use super::{
    CONTACT, Personne, a_deux, ajouter, creer, diffuser_message, evenement, moi, pousser, refus,
    un_message,
};
use crate::AppState;
use crate::auth::session::Ctx;
use crate::push::{self, Kind, Payload};
use crate::time;
use crate::web::{AppError, AppResult, see_other};
use crate::{mots, noms, spaces};

/// Une demande sans réponse disparaît des deux côtés après ce délai.
const EXPIRE: i64 = 30 * 86_400;
/// Une seule demande au même nom dans ce délai, quelle qu'ait été la réponse :
/// un délai propre aux refus les dirait. La ligne s'efface ensuite.
const GARDE: i64 = 60 * 86_400;
const PAR_JOUR: i64 = 10;
const EN_ATTENTE: i64 = 20;
/// Au-delà, une demande n'arrive pas, sans le dire : plusieurs comptes ne
/// noient pas une personne.
const RECUES_MAX: i64 = 30;

/// La question posée une fois, sur la page d'accord et dans Messages ; les deux
/// réponses se valent. Aussi pour l'app.
#[derive(Serialize)]
pub struct Question {
    pub title: &'static str,
    pub help: &'static str,
    pub yes: &'static str,
    pub no: &'static str,
}

pub const QUESTION: Question = Question {
    title: "Recevoir des demandes par @nom ?",
    help: AIDE,
    yes: "Oui, par mon @nom",
    no: "Non, seulement mes espaces",
};

/// Sous le réglage et la question (Antoine).
pub const AIDE: &str = "Quelqu'un qui connaît ton @nom exact peut demander à t'écrire. Tu vois son nom, tu acceptes ou non ; Survol ne lui dit pas si tu refuses.";

/// Ce que l'expéditeur lit, toujours (Antoine).
pub const ENVOYEE: &str = "Si cette personne peut recevoir ta demande, elle la verra.";

/// Une demande `d` que `?1` peut encore voir et accepter ; `u` : son auteur.
fn recevable(state: &AppState) -> String {
    format!(
        "d.pour_id = ?1 AND d.reponse IS NULL AND d.created_at > {}
         AND u.organisation_id IS NULL AND u.suspended_at IS NULL AND {}
         AND NOT EXISTS (SELECT 1 FROM blocages_mutuels b
                          WHERE b.user_id = ?1 AND b.autre_id = u.id)",
        time::now() - EXPIRE,
        donne(state)
    )
}

#[derive(Serialize)]
pub struct Recue {
    pub id: i64,
    /// Qui demande.
    from: Personne,
    username: String,
    /// Secondes Unix.
    at: i64,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct Envoyee {
    /// Le `@nom` tel qu'il a été tapé, sans l'arobase.
    username: String,
    at: i64,
}

/// Ce que la liste des conversations montre des demandes.
#[derive(Serialize)]
pub struct Demandes {
    /// Recevoir des demandes.
    enabled: bool,
    /// La question attend encore sa réponse, et c'est non.
    question: Option<Question>,
    /// À montrer après un envoi.
    note: &'static str,
    received: Vec<Recue>,
    sent: Vec<Envoyee>,
}

/// Les demandes reçues à traiter, et celles que j'ai envoyées, refusées
/// comprises : rien ne les distingue. `None` pour un compte d'école.
pub async fn lister(state: &AppState, user: i64) -> AppResult<Option<Demandes>> {
    if moi(state, user).await?.is_some() {
        return Ok(None);
    }
    type Ligne = (i64, i64, i64, String, String, Option<String>, String);
    let recues: Vec<Ligne> = sqlx::query_as(&format!(
        "SELECT d.id, d.created_at, u.id, u.first_name, u.last_name, u.username, u.avatar_color
           FROM message_demandes d JOIN users u ON u.id = d.de_id
          WHERE {} ORDER BY d.id DESC",
        recevable(state)
    ))
    .bind(user)
    .fetch_all(&state.db)
    .await?;
    let sent = sqlx::query_as(
        "SELECT nom AS username, created_at AS at FROM message_demandes
          WHERE de_id = ? AND reponse IS NOT 'acceptee' AND created_at > ? ORDER BY id DESC",
    )
    .bind(user)
    .bind(time::now() - EXPIRE)
    .fetch_all(&state.db)
    .await?;
    let recevoir = recevoir(&state.db, user).await?;
    Ok(Some(Demandes {
        enabled: recevoir == Some(true),
        question: recevoir.is_none().then_some(QUESTION),
        note: ENVOYEE,
        received: recues
            .into_iter()
            .map(|(id, at, qui, first, last, username, color)| Recue {
                id,
                from: Personne::new(qui, &first, &last, username.as_deref(), color),
                username: username.unwrap_or_default(),
                at,
            })
            .collect(),
        sent,
    }))
}

/// Demandes reçues à traiter : elles comptent dans la pastille.
pub(super) async fn a_traiter(state: &AppState, user: i64) -> sqlx::Result<i64> {
    sqlx::query_scalar(&format!(
        "SELECT count(*) FROM message_demandes d JOIN users u ON u.id = d.de_id WHERE {}",
        recevable(state)
    ))
    .bind(user)
    .fetch_one(&state.db)
    .await
}

/// Demande à écrire à `@nom`. `Some` : on pouvait déjà lui écrire (elle est
/// dans la liste des personnes, ou la conversation existe), la voici. `None` :
/// demande envoyée, ou tout ce qui doit y ressembler.
pub async fn demander(state: &AppState, user: i64, saisie: &str) -> AppResult<Option<i64>> {
    if moi(state, user).await?.is_some() {
        return Err(AppError::NotFound);
    }
    let nom = noms::normaliser(saisie)
        .ok_or_else(|| refus("Tape le @nom de la personne en entier, comme @camille.dupont."))?;
    let (first, last, mien): (String, String, Option<String>) =
        sqlx::query_as("SELECT first_name, last_name, username FROM users WHERE id = ?")
            .bind(user)
            .fetch_one(&state.db)
            .await?;
    let Some(mien) = mien else {
        return Err(refus(
            "Choisis d'abord ton nom d'utilisateur, dans Réglages › Compte : la personne le verra.",
        ));
    };
    if mien == nom {
        return Err(refus("C'est ton propre @nom."));
    }
    // Le nom est tout ce que la personne lira : pas d'insulte par là. Un nom
    // d'avant le filtre passe encore ailleurs.
    if mots::interdit(&format!("{first} {last} {mien}")) {
        return Err(refus(mots::REFUS));
    }
    let accord = donne(state);
    let connue: Option<i64> = sqlx::query_scalar(&format!(
        "SELECT u.id FROM users u
          WHERE u.username = ?2
            AND (({accord} AND {CONTACT})
                 OR EXISTS (SELECT 1 FROM conversations c
                              JOIN conversation_membres m ON m.conversation_id = c.id
                             WHERE c.paire = min(?1, u.id) || ':' || max(?1, u.id)
                               AND m.user_id = ?1
                               AND EXISTS (SELECT 1 FROM messages x WHERE x.conversation_id = c.id)))"
    ))
    .bind(user)
    .bind(&nom)
    .fetch_optional(&state.db)
    .await?;
    if let Some(autre) = connue {
        return a_deux(state, user, autre).await.map(Some);
    }

    let now = time::now();
    let mut tx = state.db.begin().await?;
    // Une seule instruction pour tous les cas. La sous-requête est vide si la
    // personne ne peut pas recevoir la demande, ou l'a déjà reçue sous un autre
    // nom : c'est le seul endroit où cette différence existe. La seule unicité
    // qui se voie porte sur (expéditeur, nom tapé).
    let demande: Option<i64> = sqlx::query_scalar(&format!(
        "INSERT INTO message_demandes (de_id, nom, pour_id, created_at)
         VALUES (?1, ?2,
                 (SELECT u.id FROM users u
                   WHERE u.username = ?2 AND u.organisation_id IS NULL AND u.suspended_at IS NULL
                     AND u.trouvable = 1 AND u.messages_demandes = 1 AND {accord}
                     AND NOT EXISTS (SELECT 1 FROM blocages_mutuels b
                                      WHERE b.user_id = ?1 AND b.autre_id = u.id)
                     AND NOT EXISTS (SELECT 1 FROM message_demandes d
                                      WHERE d.de_id = ?1 AND d.pour_id = u.id)
                     AND (SELECT count(*) FROM message_demandes d
                           WHERE d.pour_id = u.id AND d.reponse IS NULL
                             AND d.created_at > ?4) < {RECUES_MAX}),
                 ?3)
         ON CONFLICT (de_id, nom) DO NOTHING RETURNING id"
    ))
    .bind(user)
    .bind(&nom)
    .bind(now)
    .bind(now - EXPIRE)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(demande) = demande else {
        let faite: i64 = sqlx::query_scalar(
            "SELECT created_at FROM message_demandes WHERE de_id = ? AND nom = ?",
        )
        .bind(user)
        .bind(&nom)
        .fetch_one(&mut *tx)
        .await?;
        return Err(refus(&format!(
            "Tu as déjà envoyé une demande à @{nom}. Tu pourras en envoyer une autre à partir du {}.",
            time::date_long(time::paris_date(faite + GARDE + 86_400))
        )));
    };
    let (jour, attente): (i64, i64) = sqlx::query_as(
        "SELECT coalesce(sum(created_at > ?2 - 86400), 0),
                coalesce(sum(reponse IS NOT 'acceptee' AND created_at > ?3), 0)
           FROM message_demandes WHERE de_id = ?1",
    )
    .bind(user)
    .bind(now)
    .bind(now - EXPIRE)
    .fetch_one(&mut *tx)
    .await?;
    if jour > PAR_JOUR {
        return Err(refus(
            "Tu as envoyé 10 demandes aujourd'hui : réessaie demain.",
        ));
    }
    if attente > EN_ATTENTE {
        return Err(refus(
            "Tu as déjà 20 demandes en attente : elles expirent 30 jours après leur envoi.",
        ));
    }
    tx.commit().await?;
    // Toujours lancée, même sans destinataire : la réponse ne l'attend pas.
    let fond = state.clone();
    tokio::spawn(async move {
        if let Err(error) = prevenir(&fond, demande).await {
            tracing::warn!("messagerie : demande sans notification ({error})");
        }
    });
    Ok(None)
}

/// Prévient la personne qui reçoit la demande, s'il y en a une. Sans nom : il
/// s'afficherait sur un écran verrouillé avant tout choix.
async fn prevenir(state: &AppState, demande: i64) -> sqlx::Result<()> {
    let pour: Option<i64> = sqlx::query_scalar(
        "SELECT pour_id FROM message_demandes WHERE id = ? AND pour_id IS NOT NULL",
    )
    .bind(demande)
    .fetch_optional(&state.db)
    .await?;
    if let Some(pour) = pour {
        state.messages.envoyer(pour, &json!({ "type": "request" }));
        push::send_later(
            state,
            pour,
            Kind::Messages,
            Payload {
                title: "Nouvelle demande de message".into(),
                body: "Ouvre Survol pour répondre.".into(),
                url: "/messages".into(),
                tag: format!("demande-{demande}"),
            },
        );
    }
    Ok(())
}

/// Accepte (la conversation, `Some`) ou refuse (`None`) une demande reçue. Un
/// refus ne prévient personne. Accepter ouvre la conversation à deux, rien
/// d'autre : un groupe demande toujours un espace commun.
pub async fn repondre(
    state: &AppState,
    user: i64,
    id: i64,
    accepte: bool,
) -> AppResult<Option<i64>> {
    if moi(state, user).await?.is_some() {
        return Err(AppError::NotFound);
    }
    let mut tx = state.db.begin().await?;
    // Écriture d'abord, et tout est revérifié dedans : blocage, suspension,
    // accord et école de l'autre. Deux réponses à la fois n'en font qu'une.
    let de: Option<i64> = sqlx::query_scalar(&format!(
        "UPDATE message_demandes SET reponse = ?3, repondu_le = ?4
          WHERE id = (SELECT d.id FROM message_demandes d JOIN users u ON u.id = d.de_id
                       WHERE d.id = ?2 AND {})
          RETURNING de_id",
        recevable(state)
    ))
    .bind(user)
    .bind(id)
    .bind(if accepte { "acceptee" } else { "refusee" })
    .bind(time::now())
    .fetch_optional(&mut *tx)
    .await?;
    let de = de.ok_or(AppError::NotFound)?;
    if !accepte {
        tx.commit().await?;
        return Ok(None);
    }
    // La mienne vers la même personne, si nos demandes se sont croisées, est
    // satisfaite aussi. D'après le nom tapé seul : regarder `pour_id` ou
    // `reponse` laisserait affichée celle qui a été refusée ou jamais reçue.
    sqlx::query(
        "UPDATE message_demandes SET reponse = 'acceptee', repondu_le = ?
          WHERE de_id = ? AND nom = (SELECT username FROM users WHERE id = ?)",
    )
    .bind(time::now())
    .bind(user)
    .bind(de)
    .execute(&mut *tx)
    .await?;
    let paire = format!("{}:{}", user.min(de), user.max(de));
    let conversation = match creer(&mut tx, user, None, None, Some(&paire)).await? {
        Some(neuve) => {
            ajouter(&mut tx, neuve, de, "actif", Some(user)).await?;
            neuve
        }
        None => {
            sqlx::query_scalar("SELECT id FROM conversations WHERE paire = ?")
                .bind(&paire)
                .fetch_one(&mut *tx)
                .await?
        }
    };
    // « … a accepté la demande » : la conversation se voit des deux côtés avant
    // le premier message.
    let arrivee = evenement(&mut tx, conversation, user, "rejoint").await?;
    tx.commit().await?;
    diffuser_message(state, &un_message(&state.db, conversation, arrivee).await?).await?;
    let (first, last, username): (String, String, Option<String>) =
        sqlx::query_as("SELECT first_name, last_name, username FROM users WHERE id = ?")
            .bind(user)
            .fetch_one(&state.db)
            .await?;
    let nom = spaces::nom_vu_par_un_autre(&first, &last, username.as_deref());
    pousser(
        state,
        de,
        "Demande acceptée",
        format!("Tu peux écrire à {nom}."),
        conversation,
    );
    Ok(Some(conversation))
}

/// Le réglage « Recevoir des demandes » ; `None` : pas encore répondu, donc non.
pub async fn recevoir(db: &SqlitePool, user: i64) -> sqlx::Result<Option<bool>> {
    sqlx::query_scalar("SELECT messages_demandes FROM users WHERE id = ?")
        .bind(user)
        .fetch_one(db)
        .await
}

/// Allume ou éteint, et garde la date de cette réponse.
pub async fn regler(state: &AppState, user: i64, oui: bool) -> AppResult<()> {
    if moi(state, user).await?.is_some() {
        return Err(AppError::NotFound);
    }
    sqlx::query(
        "UPDATE users SET messages_demandes = ?1, messages_demandes_le = ?2
          WHERE id = ?3 AND messages_demandes IS NOT ?1",
    )
    .bind(oui)
    .bind(time::now())
    .bind(user)
    .execute(&state.db)
    .await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct DemandesForm {
    /// Case cochée : présente ; décochée : absente.
    demandes: Option<String>,
}

/// `POST /settings/profil/messages-demandes` (Réglages › Compte)
pub async fn enregistrer(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<DemandesForm>,
) -> AppResult<Response> {
    let oui = form.demandes.is_some();
    regler(&state, ctx.user.id, oui).await?;
    ctx.flash_ok(if oui {
        "Tu reçois les demandes par @nom"
    } else {
        "Tu ne reçois pas de demande par @nom"
    })
    .await?;
    Ok(see_other("/settings/compte"))
}

/// Une ligne de l'export.
#[derive(sqlx::FromRow)]
pub struct Trace {
    pub sens: String,
    pub nom: String,
    pub le: i64,
    pub reponse: String,
}

/// Pour l'export. Une demande envoyée n'y est qu'« acceptée » ou « sans
/// réponse » : le fichier ne dit pas plus que la page. Une demande reçue porte
/// la réponse donnée. Le réglage et sa date y sont aussi.
pub async fn traces(db: &SqlitePool, user: i64) -> sqlx::Result<Vec<Trace>> {
    sqlx::query_as(
        "SELECT 'envoyée' AS sens, '@' || nom AS nom, created_at AS le,
                iif(reponse IS 'acceptee', 'acceptée', 'sans réponse') AS reponse
           FROM message_demandes WHERE de_id = ?1
         UNION ALL
         SELECT 'reçue', '@' || coalesce(u.username, ''), d.created_at,
                CASE d.reponse WHEN 'acceptee' THEN 'acceptée' WHEN 'refusee' THEN 'refusée'
                               ELSE 'sans réponse' END
           FROM message_demandes d JOIN users u ON u.id = d.de_id WHERE d.pour_id = ?1
         UNION ALL
         SELECT 'réglage', 'recevoir des demandes', messages_demandes_le,
                iif(messages_demandes = 1, 'oui', 'non')
           FROM users WHERE id = ?1 AND messages_demandes_le IS NOT NULL
         ORDER BY le",
    )
    .bind(user)
    .fetch_all(db)
    .await
}

/// Ménage : tout s'efface 60 jours après l'envoi, quelle que soit la réponse.
pub(super) async fn purger(db: &SqlitePool, now: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM message_demandes WHERE created_at <= ?")
        .bind(now - GARDE)
        .execute(db)
        .await?;
    Ok(())
}
