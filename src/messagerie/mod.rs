//! Messagerie entre comptes d'une même école, ou entre comptes personnels qui
//! partagent un espace (SPEC, « Messagerie ») : conversations à deux et groupes. Le site et l'app passent par les mêmes
//! fonctions (`crate::api::messagerie`) ; ce fichier n'a que la page.
//!
//! Trois règles tiennent le module :
//!   * éteinte (`MESSAGERIE_ACTIVE`, ou l'école ne l'a pas ouverte) ou hors
//!     d'une conversation : 404, comme une adresse inconnue ;
//!   * l'école (ou son absence, `None`) vient du compte relu en base, jamais de
//!     la requête ; les déclencheurs de 0070 et 0073 refusent tout croisement,
//!     école avec école comme école avec personnel, et tout message en
//!     tête-à-tête entre deux comptes bloqués ;
//!   * un refus ne dit jamais « cette personne t'a bloqué », ni « elle n'a pas
//!     accepté Messages » ([`accord`]).

pub mod accord;
mod cartes;
pub(crate) use cartes::espace;
pub mod demandes;
pub mod live;
mod mentions;
pub(crate) mod partage;

use askama::Template;
use axum::Router;
use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{delete, get, patch, post, put};
use serde::Serialize;
use serde_json::json;
use sqlx::SqlitePool;

use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::commands::fold;
use crate::organisations::refus_de_la_base;
use crate::push::{self, Kind, Payload};
use crate::spaces::nom_vu_par_un_autre;
use crate::time;
use crate::web::{self, AppError, AppResult, see_other};
use accord::Ouverture;

pub const TEXTE_MAX: usize = 2_000;
const TITRE_MAX: usize = 60;
/// Membres et invités d'un groupe, soi compris.
const GROUPE_MAX: i64 = 30;
/// Jours de garde d'un message.
const GARDE_JOURS: i64 = 365;
/// Messages rendus à la fois.
const PAR_PAGE: i64 = 50;
/// raccourci : 200 conversations dans la liste, à paginer si quelqu'un les atteint.
const CONVERSATIONS_MAX: i64 = 200;
const PERSONNES_MAX: usize = 30;
/// Plafonds par compte : messages par minute et par jour, conversations et
/// invitations de groupe par jour.
const PAR_MINUTE: i64 = 30;
const PAR_JOUR: i64 = 600;
const CONVERSATIONS_JOUR: i64 = 10;
const INVITATIONS_JOUR: i64 = 60;
/// Une seule notification par conversation dans ce délai (secondes).
const NOTIF_PAUSE: i64 = 60;
/// Le temps qu'une page ouverte marque le message lu avant de notifier.
const NOTIF_ATTENTE: std::time::Duration = std::time::Duration::from_secs(3);
/// Les réactions proposées, les seules acceptées.
pub const REACTIONS: [&str; 6] = ["👍", "❤️", "😂", "😮", "😢", "🎉"];

const REFUS: &str = "Ce message n'a pas pu être envoyé.";
const REFUS_INVITER: &str = "Une des personnes choisies ne peut pas être invitée.";
const REFUS_GROUPE: &str =
    "Dans un groupe, chaque personne doit partager un espace avec toutes les autres.";
const TROP: &str = "Beaucoup de messages d'un coup : réessaie dans un moment.";
const TROP_JOUR: &str = "Tu as ouvert beaucoup de conversations aujourd'hui : réessaie demain.";

fn refus(message: &str) -> AppError {
    AppError::BadRequest(message.into())
}

/// Un refus des déclencheurs de 0070 devient `message` ; le reste, une panne.
fn refus_ou_panne(error: sqlx::Error, message: &str) -> AppError {
    if refus_de_la_base(&error) {
        refus(message)
    } else {
        error.into()
    }
}

/// Garde de toute la messagerie : l'école du compte (`None` : compte
/// personnel), sinon 404 ; sans son accord aussi.
pub async fn moi(state: &AppState, user: i64) -> AppResult<Option<i64>> {
    match accord::ouverture(state, user).await? {
        Ouverture::Ouverte(ecole) => Ok(ecole),
        _ => Err(AppError::NotFound),
    }
}

/// Ouvre ou ferme la messagerie d'une école (console). Fermée, ses
/// conversations restent en base et ne s'ouvrent plus.
pub async fn regler(db: &SqlitePool, organisation: i64, on: bool) -> anyhow::Result<()> {
    let fait = sqlx::query("UPDATE organisations SET messagerie_ouverte = ? WHERE id = ?")
        .bind(on)
        .bind(organisation)
        .execute(db)
        .await?
        .rows_affected();
    anyhow::ensure!(fait == 1, "aucune organisation n° {organisation}");
    Ok(())
}

// ---------------------------------------------------------------------
// Ce que lisent les pages et l'app
// ---------------------------------------------------------------------

#[derive(Serialize, Clone)]
pub struct Personne {
    pub id: i64,
    name: String,
    initials: String,
    color: String,
}

impl Personne {
    fn new(id: i64, first: &str, last: &str, username: Option<&str>, color: String) -> Self {
        let name = nom_vu_par_un_autre(first, last, username);
        let initials = name
            .split_whitespace()
            .filter_map(|mot| mot.trim_start_matches('@').chars().next())
            .take(2)
            .collect::<String>()
            .to_uppercase();
        Self {
            id,
            name,
            initials,
            color,
        }
    }
}

#[derive(Serialize, Clone)]
pub struct Citation {
    /// `None` : le message cité est d'avant l'arrivée de qui lit.
    id: Option<i64>,
    name: String,
    text: String,
}

#[derive(Serialize, Clone)]
struct Reaction {
    emoji: String,
    users: Vec<i64>,
}

#[derive(Serialize, Clone)]
pub struct Message {
    pub id: i64,
    conversation: i64,
    /// `None` : « Compte supprimé ».
    author: Option<Personne>,
    text: String,
    /// Événement du groupe (`cree`, `rejoint`, `parti`, `retire`, `renomme`).
    event: Option<String>,
    /// Clé tirée par l'appareil qui l'a envoyé : il y retrouve son envoi.
    key: Option<String>,
    reply_to: Option<Citation>,
    reactions: Vec<Reaction>,
    /// Secondes Unix.
    at: i64,
    edited: bool,
    deleted: bool,
}

impl Message {
    /// Tel que le voit quelqu'un arrivé après `depuis` : d'un message cité
    /// qu'il n'a pas le droit de lire, il ne reste rien.
    fn vu_depuis(mut self, depuis: i64) -> Self {
        if let Some(citation) = &mut self.reply_to
            && citation.id.is_some_and(|id| id <= depuis)
        {
            *citation = Citation {
                id: None,
                name: String::new(),
                text: "Message d'avant ton arrivée".into(),
            };
        }
        self
    }
}

#[derive(sqlx::FromRow)]
struct LigneMessage {
    id: i64,
    auteur_id: Option<i64>,
    corps: String,
    evenement: Option<String>,
    cle: Option<String>,
    created_at: i64,
    modifie: bool,
    supprime: bool,
    first_name: Option<String>,
    last_name: Option<String>,
    username: Option<String>,
    avatar_color: Option<String>,
    r_id: Option<i64>,
    r_corps: Option<String>,
    r_supprime: Option<bool>,
    r_auteur: Option<i64>,
    r_first: Option<String>,
    r_last: Option<String>,
    r_username: Option<String>,
}

/// Les `limite` derniers messages de la conversation, strictement entre deux
/// numéros, du plus ancien au plus récent.
async fn charger(
    db: &SqlitePool,
    conversation: i64,
    apres: i64,
    avant: i64,
    limite: i64,
) -> sqlx::Result<Vec<Message>> {
    let lignes: Vec<LigneMessage> = sqlx::query_as(
        "SELECT m.id, m.auteur_id, m.corps, m.evenement, m.cle, m.created_at,
                m.modifie_at IS NOT NULL AS modifie, m.supprime_at IS NOT NULL AS supprime,
                u.first_name, u.last_name, u.username, u.avatar_color,
                r.id AS r_id, substr(r.corps, 1, 140) AS r_corps,
                r.supprime_at IS NOT NULL AS r_supprime, r.auteur_id AS r_auteur,
                ru.first_name AS r_first, ru.last_name AS r_last, ru.username AS r_username
           FROM messages m
           LEFT JOIN users u ON u.id = m.auteur_id
           LEFT JOIN messages r ON r.id = m.reponse_a
           LEFT JOIN users ru ON ru.id = r.auteur_id
          WHERE m.conversation_id = ? AND m.id > ? AND m.id < ?
          ORDER BY m.id DESC LIMIT ?",
    )
    .bind(conversation)
    .bind(apres)
    .bind(avant)
    .bind(limite)
    .fetch_all(db)
    .await?;
    let (Some(haut), Some(bas)) = (lignes.first(), lignes.last()) else {
        return Ok(Vec::new());
    };
    let reactions: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT r.message_id, r.user_id, r.emoji FROM message_reactions r
           JOIN messages m ON m.id = r.message_id
          WHERE m.conversation_id = ? AND m.id BETWEEN ? AND ?",
    )
    .bind(conversation)
    .bind(bas.id)
    .bind(haut.id)
    .fetch_all(db)
    .await?;
    let texte = |t: Option<String>| t.unwrap_or_default();
    Ok(lignes
        .into_iter()
        .rev()
        .map(|l| Message {
            id: l.id,
            conversation,
            author: l.auteur_id.map(|id| {
                Personne::new(
                    id,
                    &texte(l.first_name),
                    &texte(l.last_name),
                    l.username.as_deref(),
                    texte(l.avatar_color),
                )
            }),
            text: l.corps,
            event: l.evenement,
            key: l.cle,
            reply_to: l.r_id.map(|id| Citation {
                id: Some(id),
                name: match l.r_auteur {
                    Some(_) => nom_vu_par_un_autre(
                        &texte(l.r_first),
                        &texte(l.r_last),
                        l.r_username.as_deref(),
                    ),
                    None => "Compte supprimé".into(),
                },
                text: if l.r_supprime == Some(true) {
                    "Message supprimé".into()
                } else {
                    texte(l.r_corps)
                },
            }),
            reactions: REACTIONS
                .iter()
                .filter_map(|emoji| {
                    let users: Vec<i64> = reactions
                        .iter()
                        .filter(|r| r.0 == l.id && r.2 == *emoji)
                        .map(|r| r.1)
                        .collect();
                    (!users.is_empty()).then(|| Reaction {
                        emoji: (*emoji).into(),
                        users,
                    })
                })
                .collect(),
            at: l.created_at,
            edited: l.modifie,
            deleted: l.supprime,
        })
        .collect())
}

async fn un_message(db: &SqlitePool, conversation: i64, id: i64) -> AppResult<Message> {
    charger(db, conversation, id - 1, id + 1, 1)
        .await?
        .pop()
        .ok_or(AppError::NotFound)
}

// ---------------------------------------------------------------------
// Droits
// ---------------------------------------------------------------------

/// Une conversation dont `moi` est membre actif, dans son école d'aujourd'hui.
#[derive(sqlx::FromRow)]
struct Acces {
    genre: String,
    titre: String,
    depuis_id: i64,
    silencieux: bool,
    /// Le plus ancien membre actif d'un groupe.
    responsable: bool,
}

impl Acces {
    fn groupe(&self) -> bool {
        self.genre == "groupe"
    }

    /// Réservé au responsable d'un groupe ; 404 pour les autres.
    fn responsable(&self) -> AppResult<()> {
        if self.groupe() && self.responsable {
            Ok(())
        } else {
            Err(AppError::NotFound)
        }
    }
}

async fn acces(state: &AppState, user: i64, conversation: i64) -> AppResult<Acces> {
    let ecole = moi(state, user).await?;
    sqlx::query_as(
        "SELECT c.genre, c.titre, m.depuis_id, m.silencieux,
                m.id = (SELECT min(a.id) FROM conversation_membres a
                         WHERE a.conversation_id = c.id AND a.etat = 'actif') AS responsable
           FROM conversations c
           JOIN conversation_membres m ON m.conversation_id = c.id AND m.user_id = ?
          WHERE c.id = ? AND c.organisation_id IS ? AND m.etat = 'actif'",
    )
    .bind(user)
    .bind(conversation)
    .bind(ecole)
    .fetch_optional(&state.db)
    .await?
    .ok_or(AppError::NotFound)
}

/// La personne est-elle encore dans cette conversation (membre actif) ? Pour un lien « Retour » : après avoir quitté
/// un groupe, la conversation ne s'ouvre plus.
pub async fn est_membre(state: &AppState, user: i64, conversation: i64) -> bool {
    acces(state, user, conversation).await.is_ok()
}

/// Peut-on écrire ici ? Toujours dans un groupe ; à deux, si l'autre est
/// encore là, pas suspendu, a toujours donné son accord ([`accord`]), et
/// qu'aucun des deux n'a bloqué l'autre. Vaut
/// pour un message, une modification, une réaction et « écrit… ».
async fn ecriture_ouverte(
    db: impl sqlx::SqliteExecutor<'_>,
    state: &AppState,
    user: i64,
    conversation: i64,
    acces: &Acces,
) -> sqlx::Result<bool> {
    if acces.groupe() {
        return Ok(true);
    }
    let accord = accord::donne(state);
    sqlx::query_scalar(&format!(
        "SELECT EXISTS (SELECT 1 FROM conversation_membres m JOIN users u ON u.id = m.user_id
                         WHERE m.conversation_id = ?1 AND m.user_id != ?2 AND u.suspended_at IS NULL
                           AND {accord}
                           AND NOT EXISTS (SELECT 1 FROM blocages_mutuels
                                            WHERE user_id = ?2 AND autre_id = m.user_id))"
    ))
    .bind(conversation)
    .bind(user)
    .fetch_one(db)
    .await
}

/// Condition d'un premier contact, `u` étant l'autre et `?1` soi : même école
/// ouverte ou aucune des deux côtés, ni bloqué ni suspendu, et dans un espace
/// commun ou, à l'école, dans l'annuaire.
const CONTACT: &str = "u.id != ?1 AND u.suspended_at IS NULL
    AND u.organisation_id IS (SELECT s.organisation_id FROM users s WHERE s.id = ?1)
    AND NOT EXISTS (SELECT 1 FROM organisations o
                     WHERE o.id = u.organisation_id AND o.closed_at IS NOT NULL)
    AND NOT EXISTS (SELECT 1 FROM blocages_mutuels b WHERE b.user_id = ?1 AND b.autre_id = u.id)
    AND ((u.trouvable = 1 AND u.username IS NOT NULL
          AND EXISTS (SELECT 1 FROM organisations o WHERE o.id = u.organisation_id AND o.annuaire_ecole = 1))
         OR EXISTS (SELECT 1 FROM space_access a JOIN space_access b ON b.space_id = a.space_id
                     WHERE a.user_id = ?1 AND b.user_id = u.id))";

async fn contact_permis(state: &AppState, moi: i64, autre: i64) -> sqlx::Result<bool> {
    let accord = accord::donne(state);
    sqlx::query_scalar(&format!(
        "SELECT EXISTS (SELECT 1 FROM users u WHERE u.id = ?2 AND {accord} AND {CONTACT})"
    ))
    .bind(moi)
    .bind(autre)
    .fetch_one(&state.db)
    .await
}

/// Les personnes à qui `user` peut écrire, dont un des noms commence par `q`.
pub async fn personnes(state: &AppState, user: i64, q: &str) -> AppResult<Vec<Personne>> {
    moi(state, user).await?;
    let q = fold(q.trim().trim_start_matches('@'));
    let accord = accord::donne(state);
    let lignes: Vec<(i64, String, String, Option<String>, String)> = sqlx::query_as(&format!(
        "SELECT u.id, u.first_name, u.last_name, u.username, u.avatar_color
           FROM users u WHERE {accord} AND {CONTACT}"
    ))
    .bind(user)
    .fetch_all(&state.db)
    .await?;
    let mut gens: Vec<(String, Personne)> = lignes
        .into_iter()
        .filter(|(_, first, last, username, _)| {
            [
                first.as_str(),
                last.as_str(),
                username.as_deref().unwrap_or(""),
            ]
            .iter()
            .any(|t| fold(t).starts_with(&q))
        })
        .map(|(id, first, last, username, color)| {
            let p = Personne::new(id, &first, &last, username.as_deref(), color);
            (fold(&p.name), p)
        })
        .collect();
    gens.sort_by(|a, b| (&a.0, a.1.id).cmp(&(&b.0, b.1.id)));
    gens.truncate(PERSONNES_MAX);
    Ok(gens.into_iter().map(|g| g.1).collect())
}

// ---------------------------------------------------------------------
// Lire
// ---------------------------------------------------------------------

#[derive(Serialize, sqlx::FromRow)]
pub struct Resume {
    pub id: i64,
    #[serde(rename = "kind")]
    genre: String,
    #[serde(rename = "title")]
    titre: String,
    /// `actif`, ou `invite` : rien n'est lisible avant d'accepter.
    #[serde(rename = "state")]
    etat: String,
    #[serde(rename = "muted")]
    silencieux: bool,
    #[serde(rename = "unread")]
    non_lus: i64,
    #[serde(rename = "at")]
    dernier_at: i64,
    /// Début du dernier message, vide pour une invitation.
    #[serde(rename = "preview")]
    apercu: String,
    /// Qui l'a écrit, ou qui invite.
    #[serde(skip)]
    qui_id: Option<i64>,
    #[serde(skip)]
    first_name: Option<String>,
    #[serde(skip)]
    last_name: Option<String>,
    #[serde(skip)]
    username: Option<String>,
    #[sqlx(skip)]
    #[serde(rename = "from")]
    qui: Option<String>,
    #[sqlx(skip)]
    #[serde(rename = "from_me")]
    par_moi: bool,
}

/// Messages non lus d'un membre `m`.
const NON_LUS: &str = "(SELECT count(*) FROM messages x
    WHERE x.conversation_id = m.conversation_id AND x.id > max(m.lu_id, m.depuis_id)
      AND x.auteur_id IS NOT m.user_id AND x.evenement IS NULL AND x.supprime_at IS NULL)";

/// Une invitation d'une personne bloquée (par l'un ou l'autre) ne se montre plus.
const INVITATION_VISIBLE: &str = "(m.etat = 'actif' OR (m.etat = 'invite' AND NOT EXISTS
    (SELECT 1 FROM blocages_mutuels b WHERE b.user_id = m.user_id AND b.autre_id = m.invite_par)))";

/// Mes conversations et mes invitations, la plus récente d'abord. À deux, une
/// conversation n'apparaît qu'à partir du premier message, ou de la demande
/// acceptée.
pub async fn lister(state: &AppState, user: i64) -> AppResult<Vec<Resume>> {
    let ecole = moi(state, user).await?;
    let mut liste: Vec<Resume> = sqlx::query_as(&format!(
        "SELECT c.id, c.genre, m.etat, m.silencieux, c.dernier_at,
                CASE WHEN c.genre = 'groupe' THEN c.titre
                     ELSE coalesce((SELECT CASE WHEN trim(a.first_name || a.last_name) != ''
                                                THEN trim(a.first_name || ' ' || a.last_name)
                                                ELSE '@' || a.username END
                                      FROM conversation_membres am JOIN users a ON a.id = am.user_id
                                     WHERE am.conversation_id = c.id AND am.user_id != m.user_id),
                                   'Compte supprimé') END AS titre,
                CASE m.etat WHEN 'actif' THEN {NON_LUS} ELSE 0 END AS non_lus,
                CASE WHEN d.supprime_at IS NOT NULL THEN 'Message supprimé'
                     ELSE coalesce(substr(d.corps, 1, 140), '') END AS apercu,
                q.id AS qui_id, q.first_name, q.last_name, q.username
           FROM conversation_membres m
           JOIN conversations c ON c.id = m.conversation_id
           LEFT JOIN messages d ON m.etat = 'actif' AND d.id =
                (SELECT max(x.id) FROM messages x WHERE x.conversation_id = c.id
                    AND x.id > m.depuis_id AND x.evenement IS NULL)
           LEFT JOIN users q ON q.id = CASE m.etat WHEN 'actif' THEN d.auteur_id ELSE m.invite_par END
          WHERE m.user_id = ? AND c.organisation_id IS ? AND {INVITATION_VISIBLE}
            AND (c.genre = 'groupe'
                 OR EXISTS (SELECT 1 FROM messages x WHERE x.conversation_id = c.id))
          ORDER BY m.etat = 'invite' DESC, c.dernier_at DESC, c.id DESC LIMIT ?"
    ))
    .bind(user)
    .bind(ecole)
    .bind(CONVERSATIONS_MAX)
    .fetch_all(&state.db)
    .await?;
    for r in &mut liste {
        r.par_moi = r.qui_id == Some(user);
        r.qui = r.qui_id.map(|_| {
            nom_vu_par_un_autre(
                r.first_name.as_deref().unwrap_or(""),
                r.last_name.as_deref().unwrap_or(""),
                r.username.as_deref(),
            )
        });
    }
    Ok(liste)
}

/// La pastille : messages non lus hors conversations silencieuses, plus les
/// invitations de groupe et les demandes reçues.
pub async fn non_lus(state: &AppState, user: i64) -> sqlx::Result<i64> {
    let messages: i64 = sqlx::query_scalar(&format!(
        "SELECT coalesce(sum(CASE m.etat WHEN 'actif' THEN {NON_LUS} ELSE 1 END), 0)
           FROM conversation_membres m
          WHERE m.user_id = ? AND m.silencieux = 0 AND {INVITATION_VISIBLE}"
    ))
    .bind(user)
    .fetch_one(&state.db)
    .await?;
    Ok(messages + demandes::a_traiter(state, user).await?)
}

#[derive(Serialize)]
struct Membre {
    #[serde(flatten)]
    personne: Personne,
    /// Invité qui n'a pas encore répondu.
    pending: bool,
    /// Lu jusqu'à ce message. `None` : l'un des deux a coupé « Lu », ou bloqué
    /// l'autre dans une conversation à deux.
    read: Option<i64>,
    /// Responsable du groupe.
    owner: bool,
}

#[derive(Serialize)]
pub struct Conversation {
    pub id: i64,
    kind: String,
    title: String,
    muted: bool,
    /// Je suis responsable du groupe : inviter, retirer, renommer.
    owner: bool,
    /// `open` ; `blocked` : j'ai bloqué l'autre ; `gone` : son compte est
    /// supprimé. Être bloqué par l'autre ne se dit pas.
    state: &'static str,
    members: Vec<Membre>,
    messages: Vec<Message>,
    /// Il y a des messages plus anciens.
    more: bool,
}

/// Une conversation et ses messages, les derniers ou ceux d'avant `avant`.
pub async fn ouvrir(
    state: &AppState,
    user: i64,
    id: i64,
    avant: Option<i64>,
) -> AppResult<Conversation> {
    let a = acces(state, user, id).await?;
    let db = &state.db;
    type Ligne = (
        i64,
        String,
        String,
        Option<String>,
        String,
        bool,
        Option<i64>,
        bool,
    );
    let lignes: Vec<Ligne> = sqlx::query_as(
        "SELECT u.id, u.first_name, u.last_name, u.username, u.avatar_color,
                m.etat = 'invite',
                CASE WHEN u.id = ?2 OR (u.messages_lus = 1
                          AND (SELECT messages_lus FROM users WHERE id = ?2) = 1
                          AND NOT (?3 AND EXISTS (SELECT 1 FROM blocages_mutuels
                                                   WHERE user_id = ?2 AND autre_id = u.id)))
                     THEN m.lu_id END,
                EXISTS (SELECT 1 FROM blocages WHERE user_id = ?2 AND bloque_id = u.id)
           FROM conversation_membres m JOIN users u ON u.id = m.user_id
          WHERE m.conversation_id = ?1 AND m.etat IN ('actif', 'invite')
          ORDER BY m.etat = 'invite', m.id",
    )
    .bind(id)
    .bind(user)
    .bind(!a.groupe())
    .fetch_all(db)
    .await?;
    let bloque = lignes.iter().any(|l| l.7);
    let groupe = a.groupe();
    let members: Vec<Membre> = lignes
        .into_iter()
        .enumerate()
        .map(
            |(rang, (id, first, last, username, color, pending, read, _))| Membre {
                personne: Personne::new(id, &first, &last, username.as_deref(), color),
                pending,
                read,
                owner: groupe && rang == 0,
            },
        )
        .collect();
    let autre = members.iter().find(|m| m.personne.id != user);
    let mut messages =
        charger(db, id, a.depuis_id, avant.unwrap_or(i64::MAX), PAR_PAGE + 1).await?;
    let more = messages.len() as i64 > PAR_PAGE;
    if more {
        messages.remove(0);
    }
    Ok(Conversation {
        id,
        title: match (groupe, autre) {
            (true, _) => a.titre,
            (false, Some(m)) => m.personne.name.clone(),
            (false, None) => "Compte supprimé".into(),
        },
        kind: a.genre,
        muted: a.silencieux,
        owner: groupe && a.responsable,
        state: match (groupe, autre) {
            (false, None) => "gone",
            (false, Some(_)) if bloque => "blocked",
            _ => "open",
        },
        members,
        messages: messages
            .into_iter()
            .map(|m| m.vu_depuis(a.depuis_id))
            .collect(),
        more,
    })
}

/// Marque lu jusqu'à `jusqua` (jamais en arrière, jamais au-delà du dernier).
pub async fn lire(state: &AppState, user: i64, id: i64, jusqua: i64) -> AppResult<()> {
    let a = acces(state, user, id).await?;
    let lu: Option<i64> = sqlx::query_scalar(
        "UPDATE conversation_membres
            SET lu_id = min(?1, (SELECT coalesce(max(id), 0) FROM messages WHERE conversation_id = ?2))
          WHERE conversation_id = ?2 AND user_id = ?3
            AND lu_id < min(?1, (SELECT coalesce(max(id), 0) FROM messages WHERE conversation_id = ?2))
          RETURNING lu_id",
    )
    .bind(jusqua)
    .bind(id)
    .bind(user)
    .fetch_optional(&state.db)
    .await?;
    let Some(lu) = lu else { return Ok(()) };
    let evenement = json!({ "type": "read", "conversation": id, "user": user, "up_to": lu });
    // Mes autres pages, toujours.
    state.messages.envoyer(user, &evenement);
    // Une personne bloquée ne suit plus ce que l'autre lit.
    if ecriture_ouverte(&state.db, state, user, id, &a).await? {
        let montre: Vec<i64> = sqlx::query_scalar(
            "SELECT m.user_id FROM conversation_membres m JOIN users u ON u.id = m.user_id
              WHERE m.conversation_id = ?1 AND m.user_id != ?2 AND m.etat = 'actif'
                AND u.suspended_at IS NULL AND u.messages_lus = 1
                AND (SELECT messages_lus FROM users WHERE id = ?2) = 1",
        )
        .bind(id)
        .bind(user)
        .fetch_all(&state.db)
        .await?;
        for autre in montre {
            state.messages.envoyer(autre, &evenement);
        }
    }
    Ok(())
}

/// « Lu » est-il montré ? Coupé, il l'est dans les deux sens : le compte ne
/// montre plus ce qu'il lit et ne voit plus ce que les autres lisent.
pub async fn lus_montres(db: &SqlitePool, user: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT messages_lus FROM users WHERE id = ?")
        .bind(user)
        .fetch_one(db)
        .await
}

pub async fn regler_lus(state: &AppState, user: i64, montrer: bool) -> AppResult<()> {
    moi(state, user).await?;
    sqlx::query("UPDATE users SET messages_lus = ? WHERE id = ?")
        .bind(montrer)
        .bind(user)
        .execute(&state.db)
        .await?;
    Ok(())
}

#[derive(serde::Deserialize)]
pub struct LusForm {
    /// Case cochée : présente ; décochée : absente.
    lus: Option<String>,
}

/// `POST /settings/profil/messages-lus` (Réglages › Compte)
pub async fn enregistrer_lus(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<LusForm>,
) -> AppResult<Response> {
    let montrer = form.lus.is_some();
    regler_lus(&state, ctx.user.id, montrer).await?;
    ctx.flash_ok(if montrer {
        "« Lu » est montré, dans les deux sens"
    } else {
        "« Lu » est coupé, dans les deux sens"
    })
    .await?;
    Ok(see_other("/settings/compte"))
}

// ---------------------------------------------------------------------
// Prévenir
// ---------------------------------------------------------------------

/// Membres actifs d'une conversation et début de ce qu'ils peuvent lire.
async fn destinataires(state: &AppState, conversation: i64) -> sqlx::Result<Vec<(i64, i64)>> {
    let accord = accord::donne(state);
    sqlx::query_as(&format!(
        "SELECT m.user_id, m.depuis_id FROM conversation_membres m JOIN users u ON u.id = m.user_id
          WHERE m.conversation_id = ? AND m.etat = 'actif' AND u.suspended_at IS NULL AND {accord}"
    ))
    .bind(conversation)
    .fetch_all(&state.db)
    .await
}

async fn diffuser(
    state: &AppState,
    conversation: i64,
    evenement: &serde_json::Value,
) -> sqlx::Result<()> {
    for (user, _) in destinataires(state, conversation).await? {
        state.messages.envoyer(user, evenement);
    }
    Ok(())
}

/// Un message nouveau ou changé, à chaque membre tel qu'il a le droit de le voir.
async fn diffuser_message(state: &AppState, message: &Message) -> sqlx::Result<()> {
    for (user, depuis) in destinataires(state, message.conversation).await? {
        if message.id > depuis {
            let vu = message.clone().vu_depuis(depuis);
            state
                .messages
                .envoyer(user, &json!({ "type": "message", "message": vu }));
        }
    }
    Ok(())
}

/// La liste ou les membres ont changé : la page relit.
async fn diffuser_changement(state: &AppState, conversation: i64) -> sqlx::Result<()> {
    let evenement = json!({ "type": "conversation", "conversation": conversation });
    diffuser(state, conversation, &evenement).await
}

/// « écrit… », relayé aux autres membres.
async fn ecrit(state: &AppState, user: i64, id: i64) -> AppResult<()> {
    let a = acces(state, user, id).await?;
    if !ecriture_ouverte(&state.db, state, user, id, &a).await? {
        return Ok(());
    }
    let nom: (String, String, Option<String>) =
        sqlx::query_as("SELECT first_name, last_name, username FROM users WHERE id = ?")
            .bind(user)
            .fetch_one(&state.db)
            .await?;
    let evenement = json!({
        "type": "typing",
        "conversation": id,
        "user": user,
        "name": nom_vu_par_un_autre(&nom.0, &nom.1, nom.2.as_deref()),
    });
    for (autre, _) in destinataires(state, id).await? {
        if autre != user {
            state.messages.envoyer(autre, &evenement);
        }
    }
    Ok(())
}

/// Notifie, après un court délai, ceux qui n'ont pas lu le message : une par
/// conversation et par minute, sans le texte (écran verrouillé), jamais d'une
/// personne bloquée. Une conversation silencieuse ne prévient personne, sauf
/// une personne nommée (`@Nom`) dans un groupe (`@tous` ne passe pas outre, décision de Rémi du 28 décembre 2026) : sans la pause d'une minute,
/// mais au plus 3 d'un coup puis une par 10 minutes de la même personne.
fn notifier(state: &AppState, message: &Message, groupe: bool) {
    let Some(auteur) = message.author.clone() else {
        return;
    };
    let (state, id, conversation, texte) = (
        state.clone(),
        message.id,
        message.conversation,
        message.text.clone(),
    );
    tokio::spawn(async move {
        tokio::time::sleep(NOTIF_ATTENTE).await;
        let accord = accord::donne(&state);
        // Qui peut être prévenu, avec « silencieux » et « déjà prévenu dans la minute » : Rust décide.
        let candidats: sqlx::Result<Vec<(i64, bool, bool)>> = sqlx::query_as(&format!(
            "SELECT m.user_id, m.silencieux,
                    EXISTS (SELECT 1 FROM messages p
                             WHERE p.conversation_id = x.conversation_id AND p.id < x.id
                               AND p.id > max(m.lu_id, m.depuis_id)
                               AND p.auteur_id IS NOT m.user_id AND p.evenement IS NULL
                               AND p.supprime_at IS NULL AND p.created_at > x.created_at - ?3)
               FROM messages x
               JOIN conversation_membres m ON m.conversation_id = x.conversation_id
               JOIN users u ON u.id = m.user_id AND u.suspended_at IS NULL AND {accord}
              WHERE x.id = ?1 AND x.supprime_at IS NULL
                AND m.etat = 'actif' AND m.user_id != ?2 AND m.lu_id < x.id
                AND NOT EXISTS (SELECT 1 FROM blocages_mutuels
                                 WHERE user_id = m.user_id AND autre_id = ?2)"
        ))
        .bind(id)
        .bind(auteur.id)
        .bind(NOTIF_PAUSE)
        .fetch_all(&state.db)
        .await;
        let candidats = match candidats {
            Ok(candidats) => candidats,
            Err(error) => return tracing::warn!("messagerie : notification impossible ({error})"),
        };
        // Les noms de tous les membres actifs : « @Ana Diaz » ne nomme pas Ana, même si Ana Diaz n'est pas prévenue.
        let (ids, noms) = if groupe && texte.contains('@') {
            match noms_des_membres(&state, conversation).await {
                Ok(membres) => membres,
                Err(error) => {
                    return tracing::warn!("messagerie : notification impossible ({error})");
                }
            }
        } else {
            (Vec::new(), Vec::new())
        };
        let cites = mentions::reconnaitre(&texte, &noms, groupe);
        for (user, silencieux, deja) in candidats {
            let nomme = ids
                .iter()
                .position(|&i| i == user)
                .is_some_and(|rang| cites.membres.contains(&rang));
            if silencieux {
                let permis = nomme
                    && crate::auth::ratelimit::passer(&state.messages.mentions, &(auteur.id, user))
                        .is_ok();
                if permis {
                    pousser(
                        &state,
                        user,
                        "Nouvelle mention",
                        format!("{} a cité ton nom dans un groupe", auteur.name),
                        conversation,
                    );
                }
                continue;
            }
            if deja {
                continue;
            }
            let corps = if nomme {
                format!("{} a cité ton nom dans un groupe", auteur.name)
            } else if cites.tous {
                format!("{} s'adresse à tout un groupe", auteur.name)
            } else if groupe {
                format!("{} a écrit dans un groupe", auteur.name)
            } else {
                format!("{} t'a écrit", auteur.name)
            };
            pousser(&state, user, "Nouveau message", corps, conversation);
        }
    });
}

/// Les membres actifs d'une conversation et leur nom affiché, sans « @ » de tête (celui d'une mention).
async fn noms_des_membres(
    state: &AppState,
    conversation: i64,
) -> sqlx::Result<(Vec<i64>, Vec<String>)> {
    let lignes: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
        "SELECT m.user_id, u.first_name, u.last_name, u.username
           FROM conversation_membres m JOIN users u ON u.id = m.user_id
          WHERE m.conversation_id = ? AND m.etat = 'actif' ORDER BY m.id",
    )
    .bind(conversation)
    .fetch_all(&state.db)
    .await?;
    Ok(lignes
        .into_iter()
        .map(|(id, prenom, nom, username)| {
            let affiche = nom_vu_par_un_autre(&prenom, &nom, username.as_deref());
            (id, affiche.trim_start_matches('@').to_string())
        })
        .unzip())
}

fn pousser(state: &AppState, user: i64, titre: &str, corps: String, conversation: i64) {
    push::send_later(
        state,
        user,
        Kind::Messages,
        Payload {
            title: titre.into(),
            body: corps,
            url: format!("/messages/{conversation}"),
            tag: format!("messages-{conversation}"),
        },
    );
}

// ---------------------------------------------------------------------
// Écrire
// ---------------------------------------------------------------------

/// Texte brut prêt à ranger : fins de ligne normales, sans caractère de
/// contrôle ni marque qui retourne ou cache du texte. Le liant des émojis
/// composés (U+200D) reste.
fn nettoyer(texte: &str) -> String {
    texte
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| {
            (!c.is_control() || matches!(c, '\n' | '\t'))
                && !matches!(c, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
                    | '\u{2066}'..='\u{2069}' | '\u{feff}')
        })
        .collect::<String>()
        .trim()
        .to_string()
}

fn texte_valide(texte: &str) -> AppResult<String> {
    let texte = nettoyer(texte);
    if texte.is_empty() {
        return Err(refus("Écris un message."));
    }
    if texte.chars().count() > TEXTE_MAX {
        return Err(refus("2 000 caractères au plus par message."));
    }
    Ok(texte)
}

fn titre_valide(titre: &str) -> AppResult<String> {
    let titre = nettoyer(titre).replace(['\n', '\t'], " ");
    if titre.is_empty() || titre.chars().count() > TITRE_MAX {
        return Err(refus("Donne un nom au groupe (60 caractères au plus)."));
    }
    // Le nom d'un groupe s'affiche chez les invités ; les messages, eux, ne
    // sont jamais filtrés.
    if crate::mots::interdit(&titre) {
        return Err(refus(crate::mots::REFUS));
    }
    Ok(titre)
}

/// Une clé d'envoi : 8 à 64 lettres, chiffres ou tirets. Aussi pour les tâches.
pub(crate) fn cle_valide(cle: &str) -> bool {
    (8..=64).contains(&cle.len()) && cle.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
}

/// Envoie un message. `cle` : tirée au hasard par l'appareil ; le même envoi
/// rejoué après une coupure rend le message déjà enregistré.
pub async fn envoyer(
    state: &AppState,
    user: i64,
    id: i64,
    texte: &str,
    cle: &str,
    reponse_a: Option<i64>,
) -> AppResult<Message> {
    let a = acces(state, user, id).await?;
    let texte = texte_valide(texte)?;
    if !cle_valide(cle) {
        return Err(refus("Clé d'envoi invalide."));
    }
    let now = time::now();
    let mut tx = state.db.begin().await?;
    // Écriture d'abord : la transaction tient le verrou, deux envois
    // simultanés ne passent pas ensemble sous le plafond.
    let cree: Option<i64> = sqlx::query_scalar(
        "INSERT INTO messages (conversation_id, auteur_id, corps, cle, reponse_a, created_at)
         VALUES (?1, ?2, ?3, ?4,
                 (SELECT id FROM messages WHERE id = ?5 AND conversation_id = ?1 AND id > ?6
                     AND evenement IS NULL AND supprime_at IS NULL), ?7)
         ON CONFLICT (auteur_id, cle) DO NOTHING RETURNING id",
    )
    .bind(id)
    .bind(user)
    .bind(&texte)
    .bind(cle)
    .bind(reponse_a)
    .bind(a.depuis_id)
    .bind(now)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| refus_ou_panne(e, REFUS))?;
    let Some(numero) = cree else {
        drop(tx);
        let deja: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM messages WHERE auteur_id = ? AND cle = ? AND conversation_id = ?",
        )
        .bind(user)
        .bind(cle)
        .bind(id)
        .fetch_optional(&state.db)
        .await?;
        let deja = deja.ok_or_else(|| refus("Clé d'envoi déjà utilisée."))?;
        return Ok(un_message(&state.db, id, deja)
            .await?
            .vu_depuis(a.depuis_id));
    };
    let (minute, jour): (i64, i64) = sqlx::query_as(
        "SELECT coalesce(sum(created_at > ?2 - 60), 0), count(*) FROM messages
          WHERE auteur_id = ?1 AND evenement IS NULL AND created_at > ?2 - 86400",
    )
    .bind(user)
    .bind(now)
    .fetch_one(&mut *tx)
    .await?;
    if minute > PAR_MINUTE || jour > PAR_JOUR {
        return Err(refus(TROP));
    }
    sqlx::query("UPDATE conversations SET dernier_at = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    // Répondre, c'est avoir lu.
    sqlx::query(
        "UPDATE conversation_membres SET lu_id = ? WHERE conversation_id = ? AND user_id = ?",
    )
    .bind(numero)
    .bind(id)
    .bind(user)
    .execute(&mut *tx)
    .await?;
    // Le tête-à-tête d'un compte supprimé, suspendu ou sans accord : même refus.
    if !ecriture_ouverte(&mut *tx, state, user, id, &a).await? {
        return Err(refus(REFUS));
    }
    tx.commit().await?;
    let message = un_message(&state.db, id, numero).await?;
    diffuser_message(state, &message).await?;
    notifier(state, &message, a.groupe());
    Ok(message.vu_depuis(a.depuis_id))
}

/// Le message `id`, s'il est lisible par `user` : sa conversation et l'accès.
async fn message_lisible(state: &AppState, user: i64, id: i64) -> AppResult<(i64, Acces)> {
    let conversation: i64 = sqlx::query_scalar(
        "SELECT conversation_id FROM messages
          WHERE id = ? AND evenement IS NULL AND supprime_at IS NULL",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or(AppError::NotFound)?;
    let a = acces(state, user, conversation).await?;
    if id <= a.depuis_id {
        return Err(AppError::NotFound);
    }
    Ok((conversation, a))
}

/// Modifier, réagir, renommer : chaque appel part à tout le groupe.
fn freiner(state: &AppState, user: i64) -> AppResult<()> {
    crate::auth::ratelimit::passer(&state.messages.debit, &user).map_err(|_| refus(TROP))
}

/// Relit un message changé, le diffuse et le rend.
async fn change(state: &AppState, conversation: i64, id: i64, depuis: i64) -> AppResult<Message> {
    let message = un_message(&state.db, conversation, id).await?;
    diffuser_message(state, &message).await?;
    Ok(message.vu_depuis(depuis))
}

/// Modifie son message. Dire autre chose à quelqu'un qui a bloqué est un
/// envoi : même refus.
pub async fn modifier(state: &AppState, user: i64, id: i64, texte: &str) -> AppResult<Message> {
    let (conversation, a) = message_lisible(state, user, id).await?;
    freiner(state, user)?;
    let texte = texte_valide(texte)?;
    if !ecriture_ouverte(&state.db, state, user, conversation, &a).await? {
        return Err(refus(REFUS));
    }
    let mut tx = state.db.begin().await?;
    let fait = sqlx::query(
        "UPDATE messages SET corps = ?, modifie_at = ?
          WHERE id = ? AND auteur_id = ? AND supprime_at IS NULL",
    )
    .bind(&texte)
    .bind(time::now())
    .bind(id)
    .bind(user)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if fait == 0 {
        return Err(AppError::NotFound);
    }
    partage::garder_les_liens(&mut tx, id, &texte, &state.config.base_url).await?;
    tx.commit().await?;
    change(state, conversation, id, a.depuis_id).await
}

/// Le texte quitte la base ; la ligne « Message supprimé » reste.
async fn effacer(db: &SqlitePool, id: i64) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let fait = sqlx::query(
        "UPDATE messages SET corps = '', supprime_at = ? WHERE id = ? AND supprime_at IS NULL",
    )
    .bind(time::now())
    .bind(id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    sqlx::query("DELETE FROM message_reactions WHERE message_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    partage::effacer(&mut tx, id).await?;
    tx.commit().await?;
    Ok(fait == 1)
}

/// Supprime son message, même dans un tête-à-tête bloqué.
pub async fn supprimer(state: &AppState, user: i64, id: i64) -> AppResult<Message> {
    let (conversation, a) = message_lisible(state, user, id).await?;
    let mien: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM messages WHERE id = ? AND auteur_id = ?)")
            .bind(id)
            .bind(user)
            .fetch_one(&state.db)
            .await?;
    if !mien || !effacer(&state.db, id).await? {
        return Err(AppError::NotFound);
    }
    change(state, conversation, id, a.depuis_id).await
}

/// Retire un message signalé (décision de l'administrateur de Survol).
pub async fn retirer_signale(state: &AppState, id: i64) -> AppResult<bool> {
    let conversation: Option<i64> =
        sqlx::query_scalar("SELECT conversation_id FROM messages WHERE id = ?")
            .bind(id)
            .fetch_optional(&state.db)
            .await?;
    let Some(conversation) = conversation else {
        return Ok(false);
    };
    if !effacer(&state.db, id).await? {
        return Ok(false);
    }
    change(state, conversation, id, 0).await?;
    Ok(true)
}

/// Pose, change ou retire (`None`) sa réaction.
pub async fn reagir(
    state: &AppState,
    user: i64,
    id: i64,
    emoji: Option<&str>,
) -> AppResult<Message> {
    let (conversation, a) = message_lisible(state, user, id).await?;
    freiner(state, user)?;
    if !ecriture_ouverte(&state.db, state, user, conversation, &a).await? {
        return Err(refus(REFUS));
    }
    match emoji {
        Some(emoji) if REACTIONS.contains(&emoji) => {
            sqlx::query(
                "INSERT INTO message_reactions (message_id, user_id, emoji) VALUES (?, ?, ?)
                 ON CONFLICT (message_id, user_id) DO UPDATE SET emoji = excluded.emoji",
            )
            .bind(id)
            .bind(user)
            .bind(emoji)
            .execute(&state.db)
            .await?;
        }
        Some(_) => return Err(refus("Réaction inconnue.")),
        None => {
            sqlx::query("DELETE FROM message_reactions WHERE message_id = ? AND user_id = ?")
                .bind(id)
                .bind(user)
                .execute(&state.db)
                .await?;
        }
    }
    change(state, conversation, id, a.depuis_id).await
}

// ---------------------------------------------------------------------
// Conversations et groupes
// ---------------------------------------------------------------------

type Tx<'a> = sqlx::Transaction<'a, sqlx::Sqlite>;

/// Crée une conversation et son premier membre ; `None` si la paire existe déjà.
async fn creer(
    tx: &mut Tx<'_>,
    user: i64,
    ecole: Option<i64>,
    titre: Option<&str>,
    paire: Option<&str>,
) -> AppResult<Option<i64>> {
    let now = time::now();
    let id: Option<i64> = sqlx::query_scalar(
        "INSERT INTO conversations (organisation_id, genre, titre, paire, cree_par, created_at, dernier_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6) ON CONFLICT (paire) DO NOTHING RETURNING id",
    )
    .bind(ecole)
    .bind(if titre.is_some() { "groupe" } else { "directe" })
    .bind(titre.unwrap_or(""))
    .bind(paire)
    .bind(user)
    .bind(now)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(id) = id else { return Ok(None) };
    let faites: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM conversations WHERE cree_par = ? AND created_at > ?",
    )
    .bind(user)
    .bind(now - 86_400)
    .fetch_one(&mut **tx)
    .await?;
    if faites > CONVERSATIONS_JOUR {
        return Err(refus(TROP_JOUR));
    }
    ajouter(tx, id, user, "actif", None).await?;
    Ok(Some(id))
}

/// Ajoute un membre ; faux s'il y est déjà ou a décliné.
async fn ajouter(
    tx: &mut Tx<'_>,
    conversation: i64,
    user: i64,
    etat: &str,
    par: Option<i64>,
) -> AppResult<bool> {
    Ok(sqlx::query(
        "INSERT INTO conversation_membres (conversation_id, user_id, etat, invite_par, created_at)
         VALUES (?, ?, ?, ?, ?) ON CONFLICT (conversation_id, user_id) DO NOTHING",
    )
    .bind(conversation)
    .bind(user)
    .bind(etat)
    .bind(par)
    .bind(time::now())
    .execute(&mut **tx)
    .await
    .map_err(|e| refus_ou_panne(e, REFUS_INVITER))?
    .rows_affected()
        == 1)
}

async fn evenement(tx: &mut Tx<'_>, conversation: i64, user: i64, quoi: &str) -> AppResult<i64> {
    let now = time::now();
    sqlx::query("UPDATE conversations SET dernier_at = ? WHERE id = ?")
        .bind(now)
        .bind(conversation)
        .execute(&mut **tx)
        .await?;
    Ok(sqlx::query_scalar(
        "INSERT INTO messages (conversation_id, auteur_id, corps, evenement, created_at)
         VALUES (?, ?, '', ?, ?) RETURNING id",
    )
    .bind(conversation)
    .bind(user)
    .bind(quoi)
    .bind(now)
    .fetch_one(&mut **tx)
    .await?)
}

/// La conversation avec `autre`, retrouvée ou créée.
pub async fn a_deux(state: &AppState, user: i64, autre: i64) -> AppResult<i64> {
    let ecole = moi(state, user).await?;
    let paire = format!("{}:{}", user.min(autre), user.max(autre));
    let retrouver = || {
        sqlx::query_scalar::<_, i64>("SELECT id FROM conversations WHERE paire = ?")
            .bind(paire.clone())
            .fetch_optional(&state.db)
    };
    if let Some(id) = retrouver().await? {
        return Ok(id);
    }
    if !contact_permis(state, user, autre).await? {
        return Err(AppError::NotFound);
    }
    let mut tx = state.db.begin().await?;
    if let Some(id) = creer(&mut tx, user, ecole, None, Some(&paire)).await? {
        ajouter(&mut tx, id, autre, "actif", Some(user)).await?;
        tx.commit().await?;
        return Ok(id);
    }
    drop(tx);
    // Créée au même instant par l'autre.
    retrouver().await?.ok_or(AppError::NotFound)
}

/// Invite des personnes dans un groupe : toutes, ou aucune.
async fn inviter(
    state: &AppState,
    tx: &mut Tx<'_>,
    user: i64,
    conversation: i64,
    personnes: &[i64],
) -> AppResult<()> {
    if personnes.is_empty() || personnes.len() as i64 >= GROUPE_MAX {
        return Err(refus("Choisis entre 1 et 29 personnes."));
    }
    for autre in personnes {
        if !contact_permis(state, user, *autre).await?
            || !ajouter(tx, conversation, *autre, "invite", Some(user)).await?
        {
            return Err(refus(REFUS_INVITER));
        }
        // Sans école, un groupe ne met en relation que des personnes qui le
        // sont déjà : chacune partage un espace avec chacune des autres.
        let inconnu: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM conversations c
                              JOIN conversation_membres m ON m.conversation_id = c.id
                             WHERE c.id = ?1 AND c.organisation_id IS NULL
                               AND m.etat IN ('actif', 'invite') AND m.user_id != ?2
                               AND NOT EXISTS (SELECT 1 FROM space_access a
                                                 JOIN space_access b ON b.space_id = a.space_id
                                                WHERE a.user_id = m.user_id AND b.user_id = ?2))",
        )
        .bind(conversation)
        .bind(autre)
        .fetch_one(&mut **tx)
        .await?;
        if inconnu {
            return Err(refus(REFUS_GROUPE));
        }
    }
    let (membres, invitations): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM conversation_membres
                  WHERE conversation_id = ?1 AND etat IN ('actif', 'invite')),
                (SELECT count(*) FROM conversation_membres WHERE invite_par = ?2 AND created_at > ?3)",
    )
    .bind(conversation)
    .bind(user)
    .bind(time::now() - 86_400)
    .fetch_one(&mut **tx)
    .await?;
    if membres > GROUPE_MAX {
        return Err(refus("Un groupe a 30 personnes au plus."));
    }
    if invitations > INVITATIONS_JOUR {
        return Err(refus(
            "Beaucoup d'invitations aujourd'hui : réessaie demain.",
        ));
    }
    Ok(())
}

/// Prévient les personnes invitées : leur liste, puis leur téléphone.
fn prevenir_invites(state: &AppState, conversation: i64, personnes: &[i64]) {
    for user in personnes {
        let evenement = json!({ "type": "conversation", "conversation": conversation });
        state.messages.envoyer(*user, &evenement);
        pousser(
            state,
            *user,
            "Invitation à un groupe",
            "Ouvre Survol pour répondre.".into(),
            conversation,
        );
    }
}

pub async fn creer_groupe(
    state: &AppState,
    user: i64,
    titre: &str,
    personnes: &[i64],
) -> AppResult<i64> {
    let ecole = moi(state, user).await?;
    let titre = titre_valide(titre)?;
    let mut tx = state.db.begin().await?;
    let id = creer(&mut tx, user, ecole, Some(&titre), None)
        .await?
        .ok_or(AppError::NotFound)?;
    evenement(&mut tx, id, user, "cree").await?;
    inviter(state, &mut tx, user, id, personnes).await?;
    tx.commit().await?;
    prevenir_invites(state, id, personnes);
    Ok(id)
}

pub async fn inviter_au_groupe(
    state: &AppState,
    user: i64,
    id: i64,
    personnes: &[i64],
) -> AppResult<()> {
    acces(state, user, id).await?.responsable()?;
    let mut tx = state.db.begin().await?;
    inviter(state, &mut tx, user, id, personnes).await?;
    tx.commit().await?;
    prevenir_invites(state, id, personnes);
    diffuser_changement(state, id).await?;
    Ok(())
}

/// Accepte ou décline une invitation. Rien de ce qui précède n'est lisible.
pub async fn repondre(state: &AppState, user: i64, id: i64, accepte: bool) -> AppResult<()> {
    let ecole = moi(state, user).await?;
    let mut tx = state.db.begin().await?;
    let change = sqlx::query(&format!(
        "UPDATE conversation_membres AS m
            SET etat = ?1,
                depuis_id = (SELECT coalesce(max(id), 0) FROM messages WHERE conversation_id = ?2),
                lu_id = (SELECT coalesce(max(id), 0) FROM messages WHERE conversation_id = ?2)
          WHERE m.conversation_id = ?2 AND m.user_id = ?3 AND m.etat = 'invite' AND {INVITATION_VISIBLE}
            AND EXISTS (SELECT 1 FROM conversations WHERE id = ?2 AND organisation_id IS ?4)"
    ))
    .bind(if accepte { "actif" } else { "refus" })
    .bind(id)
    .bind(user)
    .bind(ecole)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if change == 0 {
        return Err(AppError::NotFound);
    }
    let arrivee = if accepte {
        Some(evenement(&mut tx, id, user, "rejoint").await?)
    } else {
        None
    };
    tx.commit().await?;
    if let Some(arrivee) = arrivee {
        diffuser_message(state, &un_message(&state.db, id, arrivee).await?).await?;
    }
    diffuser_changement(state, id).await?;
    Ok(())
}

/// Sort quelqu'un d'un groupe, de lui-même (`parti`) ou par le responsable.
async fn sortir(state: &AppState, id: i64, user: i64, quoi: &str) -> AppResult<()> {
    let mut tx = state.db.begin().await?;
    let depart = evenement(&mut tx, id, user, quoi).await?;
    let sorti = sqlx::query(
        "DELETE FROM conversation_membres WHERE conversation_id = ? AND user_id = ? AND etat = 'actif'",
    )
    .bind(id)
    .bind(user)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if sorti == 0 {
        return Err(AppError::NotFound);
    }
    tx.commit().await?;
    state
        .messages
        .envoyer(user, &json!({ "type": "conversation", "conversation": id }));
    // Dernière personne partie : le groupe n'existe plus (0070).
    if let Ok(message) = un_message(&state.db, id, depart).await {
        diffuser_message(state, &message).await?;
        diffuser_changement(state, id).await?;
    }
    Ok(())
}

pub async fn quitter(state: &AppState, user: i64, id: i64) -> AppResult<()> {
    if !acces(state, user, id).await?.groupe() {
        return Err(refus(
            "On ne quitte pas une conversation à deux : tu peux bloquer la personne.",
        ));
    }
    sortir(state, id, user, "parti").await
}

/// Le responsable retire un membre, ou annule une invitation (la personne ne
/// pourra plus être invitée dans ce groupe : pas d'invitations en boucle).
pub async fn retirer(state: &AppState, user: i64, id: i64, autre: i64) -> AppResult<()> {
    acces(state, user, id).await?.responsable()?;
    if autre == user {
        return Err(refus("Pour partir, quitte le groupe."));
    }
    let annulee = sqlx::query(
        "UPDATE conversation_membres SET etat = 'refus'
          WHERE conversation_id = ? AND user_id = ? AND etat = 'invite'",
    )
    .bind(id)
    .bind(autre)
    .execute(&state.db)
    .await?
    .rows_affected();
    if annulee == 0 {
        return sortir(state, id, autre, "retire").await;
    }
    state.messages.envoyer(
        autre,
        &json!({ "type": "conversation", "conversation": id }),
    );
    diffuser_changement(state, id).await?;
    Ok(())
}

pub async fn renommer(state: &AppState, user: i64, id: i64, titre: &str) -> AppResult<()> {
    acces(state, user, id).await?.responsable()?;
    let titre = titre_valide(titre)?;
    freiner(state, user)?;
    let mut tx = state.db.begin().await?;
    sqlx::query("UPDATE conversations SET titre = ? WHERE id = ?")
        .bind(titre)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let numero = evenement(&mut tx, id, user, "renomme").await?;
    tx.commit().await?;
    diffuser_message(state, &un_message(&state.db, id, numero).await?).await?;
    diffuser_changement(state, id).await?;
    Ok(())
}

pub async fn taire(state: &AppState, user: i64, id: i64, silencieux: bool) -> AppResult<()> {
    acces(state, user, id).await?;
    sqlx::query(
        "UPDATE conversation_membres SET silencieux = ? WHERE conversation_id = ? AND user_id = ?",
    )
    .bind(silencieux)
    .bind(id)
    .bind(user)
    .execute(&state.db)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------
// Signaler, exporter, ménage
// ---------------------------------------------------------------------

/// Ce qu'un signalement emporte.
pub struct Signale {
    pub vise: Option<i64>,
    pub libelle: String,
    /// Copie en clair (scellée par `signalements`) : le message et ceux qui
    /// l'entourent, ou les derniers de la conversation, jamais d'avant
    /// l'arrivée de qui signale.
    pub extrait: String,
    /// Dans un groupe : ses autres membres, invités compris, et les auteurs
    /// de l'extrait. Vide à deux.
    pub groupe: Vec<i64>,
    /// Un message : sa première ligne (140 signes au plus), pour la page du signalement.
    pub citation: Option<String>,
}

const EXTRAIT_AVANT: i64 = 3;
const EXTRAIT_APRES: i64 = 2;
const EXTRAIT_CONVERSATION: i64 = 10;

/// Les autres membres d'un groupe et les auteurs de ce qui part avec le
/// signalement ; rien pour une conversation à deux (`vise` suffit).
async fn concernes(
    db: &SqlitePool,
    user: i64,
    conversation: i64,
    acces: &Acces,
    extrait: &[Message],
) -> sqlx::Result<Vec<i64>> {
    if !acces.groupe() {
        return Ok(Vec::new());
    }
    let mut ids: Vec<i64> = sqlx::query_scalar(
        "SELECT user_id FROM conversation_membres
          WHERE conversation_id = ? AND etat IN ('actif', 'invite')",
    )
    .bind(conversation)
    .fetch_all(db)
    .await?;
    ids.extend(
        extrait
            .iter()
            .filter_map(|m| m.author.as_ref())
            .map(|p| p.id),
    );
    ids.retain(|id| *id != user);
    Ok(ids)
}

fn transcrire(messages: &[Message], signale: Option<i64>) -> String {
    messages
        .iter()
        .filter(|m| m.event.is_none() && !m.deleted)
        .map(|m| {
            format!(
                "{}{} ({}) : {}",
                if signale == Some(m.id) { "→ " } else { "" },
                m.author.as_ref().map_or("Compte supprimé", |a| &a.name),
                time::paris(m.at).format("%d/%m/%Y %H:%M"),
                m.text
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Un message d'un autre, dans une conversation dont on est membre ; sinon 404.
pub async fn message_signale(state: &AppState, user: i64, id: i64) -> AppResult<Signale> {
    let (conversation, a) = message_lisible(state, user, id).await?;
    let mut messages = charger(
        &state.db,
        conversation,
        a.depuis_id,
        id + 1,
        EXTRAIT_AVANT + 1,
    )
    .await?;
    let auteur = messages.last().and_then(|m| m.author.clone());
    if auteur.as_ref().is_some_and(|p| p.id == user) {
        return Err(AppError::NotFound);
    }
    let citation = messages
        .last()
        .map(|m| {
            m.text
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(140)
                .collect::<String>()
        })
        .filter(|c| !c.is_empty());
    let suivants: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM messages WHERE conversation_id = ? AND id > ? ORDER BY id LIMIT ?",
    )
    .bind(conversation)
    .bind(id)
    .bind(EXTRAIT_APRES)
    .fetch_all(&state.db)
    .await?;
    for suivant in suivants {
        messages.push(un_message(&state.db, conversation, suivant).await?);
    }
    Ok(Signale {
        vise: auteur.as_ref().map(|p| p.id),
        libelle: format!(
            "Message de {}",
            auteur.map_or_else(|| "Compte supprimé".into(), |p| p.name)
        ),
        extrait: transcrire(&messages, Some(id)),
        groupe: concernes(&state.db, user, conversation, &a, &messages).await?,
        citation,
    })
}

/// Une conversation dont on est membre ; à deux, elle vise l'autre personne.
pub async fn conversation_signalee(state: &AppState, user: i64, id: i64) -> AppResult<Signale> {
    let a = acces(state, user, id).await?;
    let c = ouvrir(state, user, id, None).await?;
    let messages = &c.messages;
    let debut = messages.len().saturating_sub(EXTRAIT_CONVERSATION as usize);
    Ok(Signale {
        vise: c
            .members
            .iter()
            .find(|m| !a.groupe() && m.personne.id != user)
            .map(|m| m.personne.id),
        libelle: if a.groupe() {
            format!("Groupe « {} »", c.title)
        } else {
            format!("Conversation avec {}", c.title)
        },
        extrait: transcrire(&messages[debut..], None),
        groupe: concernes(&state.db, user, id, &a, &messages[debut..]).await?,
        citation: None,
    })
}

/// Les messages écrits par le compte, pour son export : conversation, date,
/// texte, accès donnés (`/notes/12 /files/3`). Ceux des autres n'y sont pas.
pub async fn ecrits(
    db: &SqlitePool,
    user: i64,
) -> sqlx::Result<Vec<(String, i64, String, Option<String>)>> {
    sqlx::query_as(&format!(
        "SELECT {NOM_EXPORTE}, m.created_at, m.corps, {donnes}
           FROM messages m JOIN conversations c ON c.id = m.conversation_id
          WHERE m.auteur_id = ?1 AND m.evenement IS NULL AND m.supprime_at IS NULL ORDER BY m.id",
        donnes = partage::DONNES,
    ))
    .bind(user)
    .fetch_all(db)
    .await
}

/// Le nom d'une conversation `c` dans l'export du compte `?1`.
const NOM_EXPORTE: &str = "CASE WHEN c.genre = 'groupe' THEN 'Groupe ' || c.titre
     ELSE coalesce((SELECT trim(a.first_name || ' ' || a.last_name || ' @' || coalesce(a.username, ''))
                      FROM conversation_membres am JOIN users a ON a.id = am.user_id
                     WHERE am.conversation_id = c.id AND am.user_id != ?1),
                   'Compte supprimé') END";

/// Les réactions du compte, pour son export : conversation, emoji. Ni le
/// message ni son auteur ; la base ne garde pas la date d'une réaction.
pub async fn reactions_du_compte(
    db: &SqlitePool,
    user: i64,
) -> sqlx::Result<Vec<(String, String)>> {
    sqlx::query_as(&format!(
        "SELECT {NOM_EXPORTE}, r.emoji
           FROM message_reactions r JOIN messages m ON m.id = r.message_id
           JOIN conversations c ON c.id = m.conversation_id
          WHERE r.user_id = ?1 ORDER BY r.message_id",
    ))
    .bind(user)
    .fetch_all(db)
    .await
}

/// Ménage : les messages de plus de 12 mois, puis les conversations sans
/// message et sans activité depuis autant. Même messagerie éteinte.
pub async fn purger(db: &SqlitePool, now: i64) -> sqlx::Result<u64> {
    let limite = now - GARDE_JOURS * 86_400;
    let messages = sqlx::query("DELETE FROM messages WHERE created_at <= ?")
        .bind(limite)
        .execute(db)
        .await?
        .rows_affected();
    sqlx::query(
        "DELETE FROM conversations WHERE dernier_at <= ?
            AND NOT EXISTS (SELECT 1 FROM messages WHERE conversation_id = conversations.id)",
    )
    .bind(limite)
    .execute(db)
    .await?;
    demandes::purger(db, now).await?;
    Ok(messages)
}

// ---------------------------------------------------------------------
// La page
// ---------------------------------------------------------------------

/// Les routes du site. Celles de l'app s'écrivent une à une dans
/// `appli::router` : son garde et son inventaire l'exigent. Ici et non dans
/// `src/api`, dont chaque route est servie sous `/api/v1`.
pub fn routes() -> Router<AppState> {
    use crate::api::messagerie::{
        agree, answer, answer_request, create_group, edit, erase, invite, leave, list, mark_read,
        mute, open, people, react, read, remove, rename, request, send, set_settings, settings,
        socket, withdraw,
    };
    Router::new()
        .route("/conversations", get(list::<Ctx>).post(open::<Ctx>))
        .route("/groups", post(create_group::<Ctx>))
        .route("/conversations/{id}", get(read::<Ctx>).patch(rename::<Ctx>))
        .route("/conversations/{id}/messages", post(send::<Ctx>))
        .route("/conversations/{id}/read", post(mark_read::<Ctx>))
        .route("/conversations/{id}/mute", post(mute::<Ctx>))
        .route("/conversations/{id}/answer", post(answer::<Ctx>))
        .route("/conversations/{id}/leave", post(leave::<Ctx>))
        .route("/conversations/{id}/members", post(invite::<Ctx>))
        .route("/conversations/{id}/members/{user}", delete(remove::<Ctx>))
        .route("/messages/{id}", patch(edit::<Ctx>).delete(erase::<Ctx>))
        .route("/messages/{id}/reaction", put(react::<Ctx>))
        .route("/messages/{id}/access", post(partage::donner))
        .route("/messages/{id}/access/remove", post(partage::retirer))
        .route("/conversations/{id}/access", get(partage::donnes))
        .route("/cards", get(cartes::lire))
        .route("/conversations/{id}/cards", get(cartes::avant_envoi))
        .route("/people", get(people::<Ctx>))
        .route("/requests", post(request::<Ctx>))
        .route("/requests/{id}/answer", post(answer_request::<Ctx>))
        .route("/settings", get(settings::<Ctx>).put(set_settings::<Ctx>))
        .route("/agreement", put(agree::<Ctx>).delete(withdraw::<Ctx>))
        .route("/live", get(socket::<Ctx>))
}

#[derive(Template)]
#[template(path = "messages/page.html")]
struct Page {
    shell: Shell,
    moi: i64,
    /// Compte d'école : la page vide parle de l'école, sinon des espaces.
    ecole: bool,
    /// Liste et conversation ouverte en JSON : la page s'affiche sans
    /// attendre une seconde requête (`frontend/js/messages.js`).
    liste: String,
    /// Demandes par `@nom` (`demandes::Demandes`), `null` pour une école.
    demandes: String,
    ouverte: String,
    conversation: i64,
    reactions: String,
    max: usize,
}

async fn afficher(ctx: Ctx, state: AppState, id: Option<i64>) -> AppResult<Response> {
    let user = ctx.user.id;
    let ouverture = accord::ouverture(&state, user).await?;
    if matches!(ouverture, Ouverture::AAccepter(_)) || ouverture.refusee() {
        return accord::page(ctx, &state, ouverture).await;
    }
    let liste = lister(&state, user).await?;
    let ouverte = match id {
        // Une invitation s'ouvre depuis une notification : la page la montre
        // dans la liste, sans rien de la conversation.
        Some(id) if !liste.iter().any(|c| c.id == id && c.etat == "invite") => {
            serde_json::to_string(&ouvrir(&state, user, id, None).await?)?
        }
        _ => String::new(),
    };
    Ok(web::html(Page {
        moi: user,
        ecole: ctx.user.organisation_id.is_some(),
        liste: serde_json::to_string(&liste)?,
        demandes: serde_json::to_string(&demandes::lister(&state, user).await?)?,
        conversation: if ouverte.is_empty() {
            0
        } else {
            id.unwrap_or(0)
        },
        ouverte,
        reactions: REACTIONS.join(" "),
        max: TEXTE_MAX,
        shell: ctx.shell("messages").await?,
    }))
}

/// `GET /messages`
pub async fn page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    afficher(ctx, state, None).await
}

/// `GET /messages/{id}`
pub async fn page_ouverte(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    afficher(ctx, state, Some(id)).await
}

/// `POST /messages/ecrire/{user}` : « Écrire », depuis l'annuaire.
pub async fn ecrire_a(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(autre): Path<i64>,
) -> AppResult<Response> {
    let ouverture = accord::ouverture(&state, ctx.user.id).await?;
    if matches!(ouverture, Ouverture::AAccepter(_) | Ouverture::Retiree(_)) {
        return Ok(see_other("/messages"));
    }
    match a_deux(&state, ctx.user.id, autre).await {
        Ok(id) => Ok(see_other(&format!("/messages/{id}"))),
        Err(AppError::BadRequest(message)) => {
            ctx.flash_error(message).await?;
            Ok(see_other("/mon-ecole"))
        }
        // Dans l'annuaire mais pas joignable : on ne dit pas pourquoi.
        Err(AppError::NotFound) if ouverture.ouverte() => {
            ctx.flash_error("Cette personne n'est pas joignable dans Messages.")
                .await?;
            Ok(see_other("/mon-ecole"))
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_texte_perd_ce_qui_trompe_et_garde_ses_emojis() {
        assert_eq!(nettoyer("  a\r\nb\rc\u{0}\u{202e}d\u{200b} \n"), "a\nb\ncd");
        assert_eq!(nettoyer("👩\u{200d}💻"), "👩\u{200d}💻");
        assert!(texte_valide(" \u{200b}\n ").is_err());
        assert!(texte_valide(&"é".repeat(TEXTE_MAX)).is_ok());
        assert!(texte_valide(&"é".repeat(TEXTE_MAX + 1)).is_err());
        assert_eq!(titre_valide("a\nb").unwrap(), "a b");
    }
}
