//! Signaler un contenu ou une personne, bloquer quelqu'un, décider (SPEC,
//! « Signaler et bloquer »).
//!
//! Trois règles tiennent tout le module :
//!   * on ne signale et on ne bloque que ce qu'on voit déjà ; le reste est
//!     404, comme une adresse inconnue ;
//!   * l'auteur d'un signalement n'est montré qu'à l'administrateur de Survol,
//!     et jamais quand c'est lui qui est visé : le référent de l'école de
//!     l'auteur le reçoit alors à sa place (vue `signalements_admin`) ;
//!   * d'une note, seuls sortent son titre et le passage collé par l'auteur ;
//!     d'une conversation, le message signalé et ceux qui l'entourent.
//!
//! Le blocage est tenu par la base (déclencheurs de 0064) et par la vue
//! `blocages_mutuels` ; la suspension par `AppState::is_allowed`.

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::calendar::groupe;
use crate::messagerie;
use crate::notes::cle::cle;
use crate::push::{self, Kind, Payload};
use crate::settings::instance::require_admin;
use crate::spaces::{nom_vu_par_un_autre, remove_member, vider};
use crate::time;
use crate::web::{self, AppError, AppResult, see_other};

/// Les pages du module. Éteint (`SIGNALEMENT_ACTIF`), leurs adresses n'existent
/// pas ; `/suspendu` reste, pour un compte suspendu avant l'extinction.
pub fn routes(actif: bool) -> axum::Router<AppState> {
    let routes = axum::Router::new().route(SUSPENDU, get(suspendu_page));
    if !actif {
        return routes;
    }
    routes
        .route(
            "/signaler/{genre}/{id}",
            get(signaler_page).post(signaler_envoi),
        )
        .route("/bloquer/{id}", get(bloquer_page).post(bloquer_envoi))
        .route("/debloquer/{id}", post(debloquer_envoi))
        .route("/settings/signalements", get(suivi_page))
        .route("/settings/instance/signalements", get(admin_page))
        .route("/settings/instance/signalements/{id}", post(decider))
        .route("/settings/instance/comptes/{id}/reactiver", post(reactiver))
}

const TEXTE_MAX: usize = 1_000;
/// Signalements par compte et par 24 heures glissantes.
const PAR_JOUR: i64 = 10;
/// Jours de garde après la dernière décision.
const GARDE_JOURS: i64 = 365;
/// Signalements traités montrés à l'administrateur.
const TRAITES_MONTRES: i64 = 50;
const LIMITE: &str =
    "Tu as déjà envoyé 10 signalements en 24 heures. Si c'est urgent, écris à support@survol.dev.";
/// Signalement contre un administrateur de Survol, sans référent pour le lire.
/// Les contacts officiels, sans autre adresse (Rémi, 22 décembre 2026).
const RECOURS: &str = "Ce signalement ne serait pas montré à l'administrateur de Survol, et personne d'autre ne peut le recevoir ici. Rien n'a été enregistré ni envoyé. Contenu illégal : internet-signalement.gouv.fr (la plateforme de la police). Harcèlement : le 3018. Danger : le 17 ou le 112.";
/// Survol ne sait pas qui a modifié une note : la signaler enverrait le nom de
/// son auteur à l'administrateur, même si c'est lui qui l'a modifiée.
const SA_NOTE: &str = "C'est ta note : la signaler ne dit pas qui l'a modifiée. Signale plutôt la personne, depuis la page Membres de l'espace, et écris ce qu'elle a changé.";
const ACCORD: &str = "Ce signalement ne sera pas montré à l'administrateur de Survol : c'est le référent de ton école qui le lira, avec ton texte. Confirme que tu es d'accord, ou n'envoie rien.";
/// La case à cocher (site) ou le bouton (app) qui donne cet accord.
const ACCORD_CASE: &str = "D'accord : le référent de mon école lira mon texte";

/// À lire avant de donner son accord. Le site et l'app montrent ces mots, et
/// eux seuls : du texte à nous, sans rien de saisi.
#[derive(Debug, Clone, Copy, Serialize)]
pub(crate) struct Avertissement {
    #[serde(rename = "title")]
    titre: &'static str,
    #[serde(rename = "paragraphs")]
    textes: [&'static str; 2],
    #[serde(rename = "agree")]
    case: &'static str,
}

const AVERTISSEMENT: Avertissement = Avertissement {
    titre: "Ton école lira ce signalement.",
    textes: [
        "L'administrateur de Survol ne le verra pas dans Survol. Le référent de ton école recevra la date, le motif et le texte que tu écris ici. Rien du contenu signalé n'est joint : décris ce qui s'est passé. Ton nom n'est pas transmis : écris-le dans le texte si tu veux être recontacté.",
        "Ce que tu racontes peut suffire à te reconnaître. Ce signalement est gardé 12 mois, ou jusqu'à la fin de l'essai de ton école si elle vient avant. Rémi héberge Survol : il s'est engagé à ne pas lire ces lignes, mais il garde un accès technique au serveur. Si cela te gêne, parle directement à ton école.",
    ],
    case: ACCORD_CASE,
};

/// Pourquoi un signalement n'est pas parti.
pub(crate) struct Refus {
    pub(crate) message: String,
    /// Il manque l'accord : ce qu'il faut lire avant de le donner.
    pub(crate) accord: Option<Avertissement>,
}

impl From<String> for Refus {
    fn from(message: String) -> Self {
        Self {
            message,
            accord: None,
        }
    }
}

impl From<&str> for Refus {
    fn from(message: &str) -> Self {
        message.to_string().into()
    }
}

const SUIVI: &str = "/settings/signalements";
const ADMIN: &str = "/settings/instance/signalements";

/// Motifs proposés : identifiant rangé, libellé.
pub const MOTIFS: &[(&str, &str)] = &[
    ("danger", "Quelqu'un est en danger"),
    ("harcelement", "Harcèlement ou menaces"),
    ("haine", "Propos haineux ou discriminatoires"),
    ("sexuel", "Contenu sexuel"),
    ("vie_privee", "Vie privée ou photo publiée sans accord"),
    ("usurpation", "Usurpation d'identité"),
    ("illegal", "Autre contenu illégal"),
    ("indesirable", "Contenu indésirable ou autre"),
];

fn motif_label(id: &str) -> &'static str {
    MOTIFS.iter().find(|m| m.0 == id).map_or("Autre", |m| m.1)
}

fn date(ts: i64) -> String {
    time::date_long(time::paris_date(ts))
}

// ---------------------------------------------------------------------
// Suspension
// ---------------------------------------------------------------------

/// Le compte est-il suspendu ?
pub async fn suspendu(db: &SqlitePool, user: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users WHERE id = ? AND suspended_at IS NOT NULL)",
    )
    .bind(user)
    .fetch_one(db)
    .await
}

/// Un compte suspendu porte-t-il cette adresse ? (`AppState::is_allowed`)
pub async fn adresse_suspendue(db: &SqlitePool, email: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users WHERE email = ? AND suspended_at IS NOT NULL)",
    )
    .bind(email.trim().to_lowercase())
    .fetch_one(db)
    .await
}

pub const SUSPENDU: &str = "/suspendu";
/// Tout ce qu'ouvre un compte suspendu, une fois connecté : `Ctx` renvoie le
/// reste vers [`SUSPENDU`]. Ses données restent à lui (RGPD, art. 17 et 20).
pub const PERMIS_SUSPENDU: [&str; 5] = [
    SUSPENDU,
    "/settings/donnees/export.zip",
    "/settings/donnees/supprimer",
    "/settings/reconnexion",
    crate::annonces::PAGE,
];

#[derive(Template)]
#[template(path = "signalements/suspendu.html")]
struct SuspenduPage {
    motif: String,
    /// Supprimer le compte laisse une empreinte (`empreintes`).
    empreinte: bool,
    annonces: Vec<crate::annonces::Annonce>,
    csrf: String,
}

/// `GET /suspendu` : la raison, l'export et la suppression du compte.
pub async fn suspendu_page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    let motif: Option<Option<String>> = sqlx::query_scalar(
        "SELECT suspension_motif FROM users WHERE id = ? AND suspended_at IS NOT NULL",
    )
    .bind(ctx.user.id)
    .fetch_optional(&state.db)
    .await?;
    Ok(match motif {
        Some(motif) => web::html(SuspenduPage {
            motif: motif.unwrap_or_default(),
            empreinte: state.config.signalement,
            annonces: crate::annonces::bandeau(&state.db, ctx.user.id).await?,
            csrf: ctx.csrf,
        }),
        None if state.config.signalement => see_other("/"),
        None => return Err(AppError::NotFound),
    })
}

/// Marque (ou non) un compte comme tenu par un administrateur de Survol
/// (console).
///
/// Marquer cache aussi, pour toujours, les signalements qui le visent déjà
/// (`referent = 2`) : retirer la marque ne les rend pas. Ils ne passent pas au
/// référent, car leur auteur n'a pas donné son accord ; un signalement ouvert
/// est clos, et son auteur peut le refaire.
pub async fn regler_compte_admin(db: &SqlitePool, email: &str, on: bool) -> anyhow::Result<()> {
    let mut tx = db.begin().await?;
    let user: Option<i64> =
        sqlx::query_scalar("UPDATE users SET compte_admin = ? WHERE email = ? RETURNING id")
            .bind(on)
            .bind(email.trim().to_lowercase())
            .fetch_optional(&mut *tx)
            .await?;
    let user = user.ok_or_else(|| anyhow::anyhow!("aucun compte à cette adresse"))?;
    if on {
        sqlx::query(
            "UPDATE signalements SET referent = 2, traite_at = coalesce(traite_at, ?1)
              WHERE referent = 0
                AND (vise_id = ?2
                     OR id IN (SELECT signalement_id FROM signalement_concernes WHERE user_id = ?2))",
        )
        .bind(time::now())
        .bind(user)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

// ---------------------------------------------------------------------
// Ce qu'on voit
// ---------------------------------------------------------------------

/// `moi` voit-il déjà ce compte ? Un espace en commun, une invitation ou une
/// demande de message reçue de lui, une conversation, l'annuaire ouvert de son école, ou quelqu'un
/// qu'il a bloqué.
async fn visible(db: &SqlitePool, moi: i64, autre: i64) -> sqlx::Result<bool> {
    if moi == autre {
        return Ok(false);
    }
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM space_access a JOIN space_access b ON b.space_id = a.space_id
                         WHERE a.user_id = ?1 AND b.user_id = ?2)
             OR EXISTS (SELECT 1 FROM space_invitations WHERE user_id = ?1 AND invited_by = ?2)
             OR EXISTS (SELECT 1 FROM blocages WHERE user_id = ?1 AND bloque_id = ?2)
             OR EXISTS (SELECT 1 FROM message_demandes WHERE pour_id = ?1 AND de_id = ?2)
             OR EXISTS (SELECT 1 FROM conversation_membres a
                          JOIN conversation_membres b ON b.conversation_id = a.conversation_id
                         WHERE a.user_id = ?1 AND b.user_id = ?2
                           AND b.etat = 'actif'
                           -- Un invité ne connaît que la personne qui l'invite.
                           AND (a.etat = 'actif'
                                OR (a.etat = 'invite' AND a.invite_par = b.user_id)))
             OR EXISTS (SELECT 1 FROM users u
                          JOIN users m ON m.id = ?1 AND m.organisation_id = u.organisation_id
                          JOIN organisations o ON o.id = u.organisation_id
                         WHERE u.id = ?2 AND u.trouvable = 1 AND u.username IS NOT NULL
                           AND u.suspended_at IS NULL
                           AND o.annuaire_ecole = 1 AND o.closed_at IS NULL
                           AND NOT EXISTS (SELECT 1 FROM blocages_mutuels
                                            WHERE user_id = ?1 AND autre_id = ?2))",
    )
    .bind(moi)
    .bind(autre)
    .fetch_one(db)
    .await
}

/// Nom d'un compte vu par un autre (jamais son adresse).
async fn nom(db: &SqlitePool, id: i64) -> AppResult<String> {
    let (first, last, username): (String, String, Option<String>) =
        sqlx::query_as("SELECT first_name, last_name, username FROM users WHERE id = ?")
            .bind(id)
            .fetch_optional(db)
            .await?
            .ok_or(AppError::NotFound)?;
    Ok(nom_vu_par_un_autre(&first, &last, username.as_deref()))
}

/// Ce qui est signalé, tel que son auteur le voit.
struct Cible {
    space: Option<i64>,
    /// La personne en cause ; `None` pour sa propre note, qui ne se signale
    /// pas ([`SA_NOTE`]), pour un groupe entier ou un compte supprimé.
    vise: Option<i64>,
    libelle: String,
    /// Texte de la note, pour y chercher le passage. Ne sort pas d'ici.
    corps: String,
    /// Messagerie : la copie que le signalement emporte.
    extrait: Option<String>,
    /// Dans un groupe : tous ses autres membres et les auteurs de l'extrait.
    /// Vide ailleurs : c'est `vise`.
    groupe: Vec<i64>,
    /// Messagerie, un message : sa première ligne, que la personne qui signale a le droit de lire.
    citation: Option<String>,
}

impl Cible {
    /// Ceux qui ne doivent pas lire ce signalement.
    fn concernes(&self) -> Vec<i64> {
        self.groupe.iter().copied().chain(self.vise).collect()
    }
}

/// La cible, si `moi` la voit et qu'elle est partagée ; sinon 404.
async fn cible(state: &AppState, moi: i64, genre: &str, id: i64) -> AppResult<Cible> {
    let db = &state.db;
    match genre {
        "note" => {
            let (space, auteur, titre, corps): (i64, i64, String, String) = sqlx::query_as(
                "SELECT n.space_id, n.user_id, n.title, n.body_md FROM notes n
                  WHERE n.id = ?1
                    AND n.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?2)
                    AND EXISTS (SELECT 1 FROM space_members m WHERE m.space_id = n.space_id)",
            )
            .bind(id)
            .bind(moi)
            .fetch_optional(db)
            .await?
            .ok_or(AppError::NotFound)?;
            let titre = cle().titre(id, &titre)?;
            let libelle = crate::notes::nom_de(db, id, titre).await?;
            Ok(Cible {
                space: Some(space),
                vise: (auteur != moi).then_some(auteur),
                libelle,
                corps: cle().texte(id, &corps)?,
                extrait: None,
                groupe: Vec::new(),
                citation: None,
            })
        }
        // Un membre signale l'espace ; son propriétaire, lui, en retire les
        // membres ou signale une personne.
        "espace" => {
            let (proprietaire, libelle): (i64, String) = sqlx::query_as(
                "SELECT s.user_id, s.name FROM spaces s JOIN space_members m ON m.space_id = s.id
                  WHERE s.id = ? AND m.user_id = ? AND s.deleted_at IS NULL",
            )
            .bind(id)
            .bind(moi)
            .fetch_optional(db)
            .await?
            .ok_or(AppError::NotFound)?;
            Ok(Cible {
                space: Some(id),
                vise: Some(proprietaire),
                libelle,
                corps: String::new(),
                extrait: None,
                groupe: Vec::new(),
                citation: None,
            })
        }
        // L'agenda partagé d'un groupe, géré par un autre. Son lien est un secret :
        // un nom qui en reprend le site ou une adresse n'est ni montré, ni gardé ;
        // un lien illisible non plus, faute de pouvoir comparer.
        "agenda" => {
            let (space, gere, nom, lien): (i64, i64, String, String) = sqlx::query_as(
                "SELECT c.space_id, c.user_id, c.name, c.ical_url FROM calendar_sources c
                   JOIN spaces s ON s.id = c.space_id AND s.deleted_at IS NULL
                   JOIN space_access a ON a.space_id = c.space_id AND a.user_id = ?2
                  WHERE c.id = ?1 AND c.partagee = 1 AND c.user_id != ?2",
            )
            .bind(id)
            .bind(moi)
            .fetch_optional(db)
            .await?
            .ok_or(AppError::NotFound)?;
            let site = cle()
                .lien_d_agenda(id, &lien)
                .ok()
                .and_then(|lien| url::Url::parse(&lien).ok())
                .and_then(|url| url.host_str().map(str::to_string));
            let adresse =
                nom.contains("://") || site.is_none_or(|site| nom.to_lowercase().contains(&site));
            Ok(Cible {
                space: Some(space),
                vise: Some(gere),
                libelle: if adresse {
                    "Agenda partagé".into()
                } else {
                    nom
                },
                corps: String::new(),
                extrait: None,
                groupe: Vec::new(),
                citation: None,
            })
        }
        // L'événement qu'un autre montre au groupe ; le sien ou un privé : 404.
        "evenement" => {
            let (space, auteur, libelle): (i64, i64, String) = sqlx::query_as(
                "SELECT e.space_id, e.user_id, e.title FROM evenements_vus v JOIN events e ON e.id = v.id
                  WHERE v.id = ?1 AND v.user_id = ?2 AND v.auteur IS NOT NULL",
            )
            .bind(id)
            .bind(moi)
            .fetch_optional(db)
            .await?
            .ok_or(AppError::NotFound)?;
            Ok(Cible {
                space: Some(space),
                vise: Some(auteur),
                libelle,
                corps: String::new(),
                extrait: None,
                groupe: Vec::new(),
                citation: None,
            })
        }
        "profil" if visible(db, moi, id).await? => Ok(Cible {
            space: None,
            vise: Some(id),
            libelle: nom(db, id).await?,
            corps: String::new(),
            extrait: None,
            groupe: Vec::new(),
            citation: None,
        }),
        "message" | "conversation" => {
            let signale = if genre == "message" {
                messagerie::message_signale(state, moi, id).await?
            } else {
                messagerie::conversation_signalee(state, moi, id).await?
            };
            Ok(Cible {
                space: None,
                vise: signale.vise,
                libelle: signale.libelle,
                corps: String::new(),
                extrait: Some(signale.extrait),
                groupe: signale.groupe,
                citation: signale.citation,
            })
        }
        _ => Err(AppError::NotFound),
    }
}

/// Le passage est-il dans le texte ? Comparé sur les lettres et les chiffres
/// seuls : la personne copie du texte affiché, la note est en Markdown.
fn contient(corps: &str, passage: &str) -> bool {
    let nu = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let passage = nu(passage);
    !passage.is_empty() && nu(corps).contains(&passage)
}

// ---------------------------------------------------------------------
// Signaler
// ---------------------------------------------------------------------

#[derive(Deserialize)]
pub struct Signalement {
    #[serde(default)]
    pub(crate) motif: String,
    #[serde(default)]
    pub(crate) passage: String,
    #[serde(default)]
    pub(crate) texte: String,
    /// Case « prévenir mon école » : présente si cochée.
    #[serde(default)]
    pub(crate) ecole: Option<String>,
    /// Case « le référent de mon école lira mon texte » : exigée quand la
    /// cible est un administrateur de Survol.
    #[serde(default)]
    pub(crate) accord: Option<String>,
}

/// Qui lit un signalement.
#[derive(PartialEq)]
enum Destinataire {
    /// L'administrateur de Survol, le cas ordinaire.
    Admin,
    /// Il est visé : les référents de l'école de l'auteur.
    Referent(Vec<i64>),
    /// Il est visé et l'auteur n'a pas de référent (ou c'est la même personne).
    Personne,
}

async fn destinataire(db: &SqlitePool, moi: i64, cible: &Cible) -> AppResult<Destinataire> {
    let concernes = serde_json::to_string(&cible.concernes())?;
    let contre_admin: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users WHERE id IN (SELECT value FROM json_each(?))
                         AND (is_admin = 1 OR compte_admin = 1))",
    )
    .bind(&concernes)
    .fetch_one(db)
    .await?;
    if !contre_admin {
        return Ok(Destinataire::Admin);
    }
    let referents: Vec<i64> = sqlx::query_scalar(
        "SELECT r.id FROM users r JOIN users m ON m.id = ?1 AND m.organisation_id = r.organisation_id
          WHERE r.org_admin = 1 AND r.compte_admin = 0 AND r.suspended_at IS NULL AND r.id != ?1
            AND NOT EXISTS (SELECT 1 FROM users v
                             WHERE v.id IN (SELECT value FROM json_each(?2)) AND v.org_admin = 1)",
    )
    .bind(moi)
    .bind(&concernes)
    .fetch_all(db)
    .await?;
    Ok(if referents.is_empty() {
        Destinataire::Personne
    } else {
        Destinataire::Referent(referents)
    })
}

/// Enregistre un signalement et prévient qui le lira. L'erreur est un refus à
/// montrer. Aussi pour l'API.
pub(crate) async fn signaler(
    state: &AppState,
    moi: i64,
    genre: &str,
    id: i64,
    form: &Signalement,
) -> AppResult<Result<(), Refus>> {
    let db = &state.db;
    let cible = cible(state, moi, genre, id).await?;
    if !MOTIFS.iter().any(|m| m.0 == form.motif) {
        return Ok(Err("Choisis un motif.".into()));
    }
    let (passage, texte) = (form.passage.trim(), form.texte.trim());
    if [passage, texte]
        .iter()
        .any(|t| t.chars().count() > TEXTE_MAX)
    {
        return Ok(Err(
            format!("{TEXTE_MAX} caractères au plus par champ.").into()
        ));
    }
    if genre == "note" && cible.vise.is_none() {
        return Ok(Err(SA_NOTE.into()));
    }
    let pour = destinataire(db, moi, &cible).await?;
    if pour == Destinataire::Personne {
        return Ok(Err(RECOURS.into()));
    }
    let referent = pour != Destinataire::Admin;
    if referent && form.accord.is_none() {
        return Ok(Err(Refus {
            message: ACCORD.into(),
            accord: Some(AVERTISSEMENT),
        }));
    }
    // Le référent ne lit rien d'une note : le passage n'est pas gardé.
    let passage = (genre == "note" && !referent && !passage.is_empty()).then_some(passage);
    // D'une conversation, le serveur copie lui-même l'extrait : il est exact.
    let extrait = cible.extrait.as_deref().filter(|_| !referent);
    let passage = extrait.or(passage);
    let now = time::now();
    let mut tx = db.begin().await?;
    // Écriture d'abord : la transaction tient le verrou, deux envois
    // simultanés ne passent pas ensemble sous la limite.
    let cree = sqlx::query(
        "INSERT OR IGNORE INTO signalements
                (created_at, auteur_id, organisation_id, cible_type, cible_id, space_id, vise_id,
                 motif, passage_trouve, ecole_prevenue_at, referent, traite_at)
         SELECT ?1, id, organisation_id, ?3, ?4, ?5, ?6, ?7, ?8,
                CASE WHEN ?9 AND organisation_id IS NOT NULL THEN ?1 END,
                ?10, CASE WHEN ?10 THEN ?1 END
           FROM users WHERE id = ?2",
    )
    .bind(now)
    .bind(moi)
    .bind(genre)
    .bind(id)
    .bind(cible.space)
    .bind(cible.vise)
    .bind(&form.motif)
    .bind(extrait.is_some() || passage.is_some_and(|p| contient(&cible.corps, p)))
    .bind(form.ecole.is_some() || referent)
    // Remis au référent : clos dans Survol, donc effacé à 12 mois, et un
    // nouveau fait se signale sans attendre.
    .bind(referent)
    .execute(&mut *tx)
    .await?;
    if cree.rows_affected() == 0 {
        // Déjà signalé et pas encore traité : même accusé, rien de plus.
        return Ok(Ok(()));
    }
    let faits: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM signalements WHERE auteur_id = ? AND created_at > ?",
    )
    .bind(moi)
    .bind(now - 86_400)
    .fetch_one(&mut *tx)
    .await?;
    if faits > PAR_JOUR {
        tx.rollback().await?;
        return Ok(Err(LIMITE.into()));
    }
    // Chiffrés sous un numéro négatif : jamais celui d'une note.
    let n = cree.last_insert_rowid();
    let sceller = |t: &str| cle().texte_scelle(-n, t);
    sqlx::query("UPDATE signalements SET libelle = ?, passage = ?, texte = ? WHERE id = ?")
        .bind(sceller(&cible.libelle))
        .bind(passage.map(sceller))
        .bind((!texte.is_empty()).then(|| sceller(texte)))
        .bind(n)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT OR IGNORE INTO signalement_concernes (signalement_id, user_id)
         SELECT ?, id FROM users WHERE id IN (SELECT value FROM json_each(?))",
    )
    .bind(n)
    .bind(serde_json::to_string(&cible.concernes())?)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    // Un signalement contre un administrateur ne se lit pas non plus dans son
    // journal.
    if !referent {
        tracing::info!("signalement reçu");
    }
    let (lecteurs, page) = match pour {
        Destinataire::Referent(referents) => (referents, "/ecole"),
        _ => (
            sqlx::query_scalar("SELECT id FROM users WHERE is_admin = 1")
                .fetch_all(db)
                .await?,
            ADMIN,
        ),
    };
    for lecteur in lecteurs {
        prevenir(state, lecteur, "Nouveau signalement", page);
    }
    Ok(Ok(()))
}

/// Notification sans contenu : elle s'affiche sur un écran verrouillé.
fn prevenir(state: &AppState, user: i64, titre: &str, url: &str) {
    push::send_later(
        state,
        user,
        Kind::Invitations,
        Payload {
            title: titre.into(),
            body: "Ouvre Survol pour le lire.".into(),
            url: url.into(),
            tag: "signalements".into(),
        },
    );
}

#[derive(Template)]
#[template(path = "signalements/signaler.html")]
struct SignalerPage {
    shell: Shell,
    genre: String,
    id: i64,
    libelle: String,
    /// Compte à bloquer depuis cette page.
    vise: Option<i64>,
    ecole: bool,
    /// La cible est un administrateur de Survol : le référent lira.
    referent: bool,
    avertissement: Avertissement,
    /// Pas de formulaire : personne ne peut lire ce signalement, ou c'est sa
    /// propre note. Quoi faire à la place.
    recours: Option<&'static str>,
    /// Page Membres de cet espace, pour signaler une personne.
    membres: Option<i64>,
    motifs: &'static [(&'static str, &'static str)],
    max: usize,
    /// Le message signalé : sa première ligne.
    citation: Option<String>,
    /// Où mènent la flèche et « Annuler » : la conversation d'où l'on vient, sinon le suivi.
    retour: String,
    retour_nom: &'static str,
}

/// `?conversation=12` : d'où l'on vient. Seul un numéro de conversation est lu, jamais une adresse.
#[derive(Deserialize)]
pub struct Retour {
    conversation: Option<String>,
}

impl Retour {
    /// La conversation d'où l'on vient si on en est encore membre (on a pu la quitter depuis) ; sinon, le suivi.
    async fn vers(&self, state: &AppState, user: i64) -> (String, &'static str) {
        let numero = self
            .conversation
            .as_deref()
            .and_then(|n| n.parse::<i64>().ok())
            .filter(|n| *n > 0);
        match numero {
            Some(n) if crate::messagerie::est_membre(state, user, n).await => {
                (format!("/messages/{n}"), "Retour à la conversation")
            }
            _ => (SUIVI.to_string(), "Retour aux signalements"),
        }
    }
}

/// `GET /signaler/{genre}/{id}`
pub async fn signaler_page(
    ctx: Ctx,
    State(state): State<AppState>,
    Path((genre, id)): Path<(String, i64)>,
    Query(retour): Query<Retour>,
) -> AppResult<Response> {
    let cible = cible(&state, ctx.user.id, &genre, id).await?;
    let pour = destinataire(&state.db, ctx.user.id, &cible).await?;
    let sa_note = genre == "note" && cible.vise.is_none();
    let (retour, retour_nom) = retour.vers(&state, ctx.user.id).await;
    Ok(web::html(SignalerPage {
        retour,
        retour_nom,
        citation: cible.citation,
        referent: matches!(pour, Destinataire::Referent(_)),
        recours: if sa_note {
            Some(SA_NOTE)
        } else {
            (pour == Destinataire::Personne).then_some(RECOURS)
        },
        avertissement: AVERTISSEMENT,
        membres: cible.space.filter(|_| sa_note),
        genre,
        id,
        libelle: cible.libelle,
        vise: cible.vise,
        ecole: ctx.user.organisation_id.is_some(),
        motifs: MOTIFS,
        max: TEXTE_MAX,
        shell: ctx.shell("settings").await?,
    }))
}

/// `POST /signaler/{genre}/{id}`
pub async fn signaler_envoi(
    ctx: Ctx,
    State(state): State<AppState>,
    Path((genre, id)): Path<(String, i64)>,
    axum::Form(form): axum::Form<Signalement>,
) -> AppResult<Response> {
    match signaler(&state, ctx.user.id, &genre, id, &form).await? {
        Ok(()) => {
            ctx.flash_ok("Signalement reçu. Tu peux le suivre ici.")
                .await?;
            Ok(see_other(SUIVI))
        }
        Err(refus) => {
            ctx.flash_error(refus.message).await?;
            Ok(see_other(&format!("/signaler/{genre}/{id}")))
        }
    }
}

// ---------------------------------------------------------------------
// Bloquer
// ---------------------------------------------------------------------

/// Les espaces que `moi` et `autre` ont en commun, selon leur propriétaire.
#[derive(Default, Serialize)]
pub(crate) struct Communs {
    /// Les miens : l'autre en sort.
    #[serde(rename = "mine")]
    les_miens: Vec<String>,
    /// Les siens : j'en sors.
    #[serde(rename = "theirs")]
    les_siens: Vec<String>,
    /// Ceux d'une troisième personne : rien ne change.
    #[serde(rename = "unchanged")]
    autres: Vec<String>,
}

/// Nom de la personne et espaces communs, avant de bloquer ; 404 si on ne la
/// voit pas. Aussi pour l'API.
pub(crate) async fn avant_blocage(
    db: &SqlitePool,
    moi: i64,
    autre: i64,
) -> AppResult<(String, Communs)> {
    if !visible(db, moi, autre).await? {
        return Err(AppError::NotFound);
    }
    let lignes: Vec<(String, i64)> = sqlx::query_as(
        "SELECT s.name, s.user_id FROM spaces s
           JOIN space_access a ON a.space_id = s.id AND a.user_id = ?1
           JOIN space_access b ON b.space_id = s.id AND b.user_id = ?2
          WHERE s.deleted_at IS NULL ORDER BY s.name",
    )
    .bind(moi)
    .bind(autre)
    .fetch_all(db)
    .await?;
    let mut communs = Communs::default();
    for (nom, proprietaire) in lignes {
        if proprietaire == moi {
            communs.les_miens.push(nom);
        } else if proprietaire == autre {
            communs.les_siens.push(nom);
        } else {
            communs.autres.push(nom);
        }
    }
    Ok((nom(db, autre).await?, communs))
}

/// Pose le blocage, retire les invitations en attente entre les deux comptes
/// et sort chacun des espaces de l'autre. Se rejoue sans dommage : le blocage
/// est posé d'abord, plus rien ne peut se partager ensuite. Aussi pour l'API.
pub(crate) async fn bloquer(state: &AppState, moi: i64, autre: i64) -> AppResult<()> {
    let db = &state.db;
    if !visible(db, moi, autre).await? {
        return Err(AppError::NotFound);
    }
    let mut tx = db.begin().await?;
    sqlx::query("INSERT OR IGNORE INTO blocages (user_id, bloque_id, created_at) VALUES (?, ?, ?)")
        .bind(moi)
        .bind(autre)
        .bind(time::now())
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM space_invitations
          WHERE (user_id = ?1 AND space_id IN (SELECT id FROM spaces WHERE user_id = ?2))
             OR (user_id = ?2 AND space_id IN (SELECT id FROM spaces WHERE user_id = ?1))",
    )
    .bind(moi)
    .bind(autre)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let sorties: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT m.space_id, m.user_id FROM space_members m JOIN spaces s ON s.id = m.space_id
          WHERE (m.user_id = ?1 AND s.user_id = ?2) OR (m.user_id = ?2 AND s.user_id = ?1)",
    )
    .bind(moi)
    .bind(autre)
    .fetch_all(db)
    .await?;
    for (space, membre) in sorties {
        remove_member(db, space, membre).await?;
    }
    for user in [moi, autre] {
        state.live.acces_perdu(db, user).await;
    }
    Ok(())
}

/// Lève mon blocage (404 s'il n'existe pas) ; celui de l'autre reste.
pub(crate) async fn debloquer(db: &SqlitePool, moi: i64, autre: i64) -> AppResult<()> {
    let leve = sqlx::query("DELETE FROM blocages WHERE user_id = ? AND bloque_id = ?")
        .bind(moi)
        .bind(autre)
        .execute(db)
        .await?
        .rows_affected();
    if leve == 0 {
        return Err(AppError::NotFound);
    }
    Ok(())
}

/// Les personnes que `moi` a bloquées.
pub(crate) async fn bloques(db: &SqlitePool, moi: i64) -> sqlx::Result<Vec<(i64, String)>> {
    let lignes: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
        "SELECT u.id, u.first_name, u.last_name, u.username
           FROM blocages b JOIN users u ON u.id = b.bloque_id
          WHERE b.user_id = ? ORDER BY b.created_at DESC, u.id",
    )
    .bind(moi)
    .fetch_all(db)
    .await?;
    Ok(lignes
        .into_iter()
        .map(|(id, first, last, username)| {
            (id, nom_vu_par_un_autre(&first, &last, username.as_deref()))
        })
        .collect())
}

#[derive(Template)]
#[template(path = "signalements/bloquer.html")]
struct BloquerPage {
    shell: Shell,
    id: i64,
    nom: String,
    communs: Communs,
    retour: String,
    retour_nom: &'static str,
}

/// `GET /bloquer/{id}` : ce que le blocage va changer, avant de confirmer.
pub async fn bloquer_page(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(retour): Query<Retour>,
) -> AppResult<Response> {
    let (nom, communs) = avant_blocage(&state.db, ctx.user.id, id).await?;
    let (retour, retour_nom) = retour.vers(&state, ctx.user.id).await;
    Ok(web::html(BloquerPage {
        retour,
        retour_nom,
        id,
        nom,
        communs,
        shell: ctx.shell("settings").await?,
    }))
}

/// `POST /bloquer/{id}`
pub async fn bloquer_envoi(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    bloquer(&state, ctx.user.id, id).await?;
    ctx.flash_ok("Personne bloquée. Elle n'en est pas prévenue.")
        .await?;
    Ok(see_other(SUIVI))
}

/// `POST /debloquer/{id}`
pub async fn debloquer_envoi(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    debloquer(&state.db, ctx.user.id, id).await?;
    ctx.flash_ok("Personne débloquée").await?;
    Ok(see_other(SUIVI))
}

// ---------------------------------------------------------------------
// Suivi : mes signalements, les décisions qui me touchent, mes blocages
// ---------------------------------------------------------------------

#[derive(Serialize)]
pub(crate) struct Suivi {
    id: i64,
    #[serde(rename = "target")]
    libelle: String,
    #[serde(rename = "reason")]
    motif: &'static str,
    date: String,
    /// Sans détail : l'auteur n'apprend pas quelle mesure touche l'autre.
    #[serde(rename = "status")]
    etat: &'static str,
}

pub(crate) async fn mes_signalements(db: &SqlitePool, moi: i64) -> AppResult<Vec<Suivi>> {
    type Ligne = (i64, i64, String, String, bool, bool, bool, bool);
    let lignes: Vec<Ligne> = sqlx::query_as(
        "SELECT s.id, s.created_at, s.libelle, s.motif, s.referent = 1, s.traite_at IS NOT NULL,
                EXISTS (SELECT 1 FROM signalement_decisions d
                         WHERE d.signalement_id = s.id AND d.action != 'ecole'),
                EXISTS (SELECT 1 FROM signalement_decisions d
                         WHERE d.signalement_id = s.id AND d.action IN ('retirer', 'suspendre'))
           FROM signalements s WHERE s.auteur_id = ? ORDER BY s.id DESC",
    )
    .bind(moi)
    .fetch_all(db)
    .await?;
    lignes
        .into_iter()
        .map(
            |(id, at, libelle, motif, referent, traite, decide, mesure)| {
                Ok(Suivi {
                    id,
                    libelle: cle().texte(-id, &libelle)?,
                    motif: motif_label(&motif),
                    date: date(at),
                    etat: match (traite, decide, mesure) {
                        _ if referent => "Remis au référent de ton école",
                        (false, ..) => "Reçu, en cours d'examen",
                        (_, _, true) => "Traité : une mesure a été prise",
                        (_, true, _) => "Traité : aucune mesure",
                        _ => "Clos sans examen : tu peux signaler de nouveau",
                    },
                })
            },
        )
        .collect()
}

/// Une décision qui touche le compte : ce qui est fait et pourquoi. Ne dit
/// pas qu'un signalement en est la cause.
struct Recue {
    date: String,
    action: &'static str,
    raison: String,
}

#[derive(Template)]
#[template(path = "signalements/suivi.html")]
struct SuiviPage {
    shell: Shell,
    signalements: Vec<Suivi>,
    recues: Vec<Recue>,
    bloques: Vec<(i64, String)>,
}

/// `GET /settings/signalements`
pub async fn suivi_page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    let moi = ctx.user.id;
    let recues: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT d.at, d.action, d.raison FROM signalement_decisions d
           JOIN signalements s ON s.id = d.signalement_id
          WHERE s.vise_id = ? AND d.action IN ('retirer', 'suspendre') ORDER BY d.id DESC",
    )
    .bind(moi)
    .fetch_all(&state.db)
    .await?;
    Ok(web::html(SuiviPage {
        signalements: mes_signalements(&state.db, moi).await?,
        recues: recues
            .into_iter()
            .map(|(at, action, raison)| Recue {
                date: date(at),
                action: action_label(&action),
                raison,
            })
            .collect(),
        bloques: bloques(&state.db, moi).await?,
        shell: ctx.shell("settings").await?,
    }))
}

// ---------------------------------------------------------------------
// L'école
// ---------------------------------------------------------------------

/// Ce que « Gérer l'école » montre d'un signalement transmis.
pub struct Transmis {
    pub date: String,
    pub motif: &'static str,
    pub etat: &'static str,
    /// L'administrateur de Survol ne le lit pas : à l'école d'agir.
    pub referent: bool,
    /// Dans un groupe : il peut n'être que concerné, pas visé.
    pub groupe: bool,
    /// Ce que l'auteur a écrit, dans ce seul cas : il en a été prévenu.
    pub texte: Option<String>,
}

/// Les signalements transmis à cette école : ni nom, ni extrait, et le texte
/// de l'auteur seulement contre un administrateur de Survol. Celui qui
/// vise un de ses administrateurs n'y est pas : il ne doit pas l'apprendre.
/// `lecteur` : un référent qui est aussi administrateur de Survol
/// (`compte_admin`) ne voit pas ce qui vise un administrateur.
pub async fn transmis(
    db: &SqlitePool,
    organisation: i64,
    lecteur: i64,
) -> AppResult<Vec<Transmis>> {
    type Ligne = (i64, i64, String, bool, bool, i64, bool, Option<String>);
    let lignes: Vec<Ligne> = sqlx::query_as(
        "SELECT s.id, s.ecole_prevenue_at, s.motif, s.traite_at IS NOT NULL,
                EXISTS (SELECT 1 FROM signalement_decisions d
                         WHERE d.signalement_id = s.id AND d.action != 'ecole'),
                s.referent,
                EXISTS (SELECT 1 FROM signalement_concernes c
                         WHERE c.signalement_id = s.id AND c.user_id IS NOT s.vise_id),
                CASE WHEN s.referent = 1 THEN s.texte END
           FROM signalements s
          WHERE s.organisation_id = ?1 AND s.ecole_prevenue_at IS NOT NULL
            AND NOT EXISTS (SELECT 1 FROM users u
                             WHERE (u.id = s.vise_id OR u.id IN (SELECT user_id FROM signalement_concernes
                                                                  WHERE signalement_id = s.id))
                               AND u.org_admin = 1)
            AND (s.referent = 0
                 OR NOT EXISTS (SELECT 1 FROM users l WHERE l.id = ?2 AND l.compte_admin = 1))
          ORDER BY s.id DESC",
    )
    .bind(organisation)
    .bind(lecteur)
    .fetch_all(db)
    .await?;
    lignes
        .into_iter()
        .map(|(id, at, motif, traite, decide, referent, groupe, texte)| {
            Ok(Transmis {
                date: date(at),
                motif: motif_label(&motif),
                etat: match (referent, traite, decide) {
                    (1, ..) => "à traiter par l'école",
                    (_, false, _) => "en cours d'examen",
                    (_, true, true) => "traité",
                    (_, true, false) => "clos sans examen",
                },
                referent: referent == 1,
                groupe,
                texte: texte.map(|t| cle().texte(-id, &t)).transpose()?,
            })
        })
        .collect()
}

// ---------------------------------------------------------------------
// L'administrateur de Survol
// ---------------------------------------------------------------------

fn action_label(action: &str) -> &'static str {
    match action {
        "classer" => "Classé sans mesure",
        "retirer" => "Partage retiré",
        "suspendre" => "Compte suspendu",
        "reactiver" => "Compte réactivé",
        _ => "École prévenue",
    }
}

/// Signalements à traiter : la pastille du menu Instance.
pub async fn ouverts(db: &SqlitePool) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT count(*) FROM signalements_admin WHERE traite_at IS NULL")
        .fetch_one(db)
        .await
}

#[derive(sqlx::FromRow)]
struct Ligne {
    id: i64,
    created_at: i64,
    auteur_id: Option<i64>,
    organisation_id: Option<i64>,
    cible_type: String,
    vise_id: Option<i64>,
    motif: String,
    libelle: String,
    passage: Option<String>,
    passage_trouve: bool,
    texte: Option<String>,
    ecole_prevenue_at: Option<i64>,
    traite_at: Option<i64>,
    ecole: Option<String>,
    autres: i64,
    suspendu: bool,
    admin: bool,
}

struct Fiche {
    id: i64,
    date: String,
    genre: &'static str,
    motif: &'static str,
    danger: bool,
    libelle: String,
    passage: Option<String>,
    passage_trouve: bool,
    texte: Option<String>,
    auteur: String,
    vise: Option<String>,
    ecole: Option<String>,
    /// L'école peut encore être prévenue.
    ecole_a_prevenir: bool,
    /// Autres signalements ouverts qui visent la même personne.
    autres: i64,
    traite: bool,
    retirable: bool,
    suspendable: bool,
    /// Date, action, raison.
    journal: Vec<(String, &'static str, String)>,
}

async fn fiches(db: &SqlitePool, traites: bool) -> AppResult<Vec<Fiche>> {
    let lignes: Vec<Ligne> = sqlx::query_as(
        "SELECT s.id, s.created_at, s.auteur_id, s.organisation_id, s.cible_type, s.vise_id,
                s.motif, s.libelle, s.passage, s.passage_trouve, s.texte, s.ecole_prevenue_at,
                s.traite_at, o.nom AS ecole,
                (SELECT count(*) FROM signalements_admin a
                  WHERE a.vise_id = s.vise_id AND a.id != s.id AND a.traite_at IS NULL) AS autres,
                u.suspended_at IS NOT NULL AS suspendu,
                coalesce(u.is_admin, 0) AS admin
           FROM signalements_admin s
           LEFT JOIN organisations o ON o.id = s.organisation_id
           LEFT JOIN users u ON u.id = s.vise_id
          WHERE (s.traite_at IS NOT NULL) = ?1
          ORDER BY s.traite_at DESC, s.motif != 'danger', s.id
          LIMIT CASE WHEN ?1 THEN ?2 ELSE -1 END",
    )
    .bind(traites)
    .bind(TRAITES_MONTRES)
    .fetch_all(db)
    .await?;
    let mut fiches = Vec::new();
    for l in lignes {
        let journal: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT at, action, raison FROM signalement_decisions
              WHERE signalement_id = ? ORDER BY id",
        )
        .bind(l.id)
        .fetch_all(db)
        .await?;
        let ouvrir = |t: Option<String>| t.map(|t| cle().texte(-l.id, &t)).transpose();
        fiches.push(Fiche {
            id: l.id,
            date: date(l.created_at),
            genre: match l.cible_type.as_str() {
                "note" => "Note",
                "espace" => "Espace",
                "agenda" => "Agenda",
                "evenement" => "Événement",
                "message" => "Message",
                "conversation" => "Conversation",
                _ => "Personne",
            },
            motif: motif_label(&l.motif),
            danger: l.motif == "danger",
            libelle: cle().texte(-l.id, &l.libelle)?,
            passage: ouvrir(l.passage)?,
            passage_trouve: l.passage_trouve,
            texte: ouvrir(l.texte)?,
            auteur: match l.auteur_id {
                Some(id) => nom(db, id).await?,
                None => "Compte supprimé".into(),
            },
            vise: match l.vise_id {
                Some(id) => Some(nom(db, id).await?),
                None => None,
            },
            ecole: l.ecole,
            ecole_a_prevenir: l.organisation_id.is_some() && l.ecole_prevenue_at.is_none(),
            autres: l.autres,
            traite: l.traite_at.is_some(),
            retirable: matches!(
                l.cible_type.as_str(),
                "note" | "espace" | "agenda" | "evenement" | "message"
            ),
            suspendable: l.vise_id.is_some() && !l.suspendu && !l.admin,
            journal: journal
                .into_iter()
                .map(|(at, action, raison)| (date(at), action_label(&action), raison))
                .collect(),
        });
    }
    Ok(fiches)
}

#[derive(Template)]
#[template(path = "signalements/admin.html")]
struct AdminPage {
    shell: Shell,
    /// À traiter, puis les derniers traités.
    groupes: [(&'static str, Vec<Fiche>); 2],
    /// Comptes suspendus : numéro, nom, date.
    suspendus: Vec<(i64, String, String)>,
    /// Avant la date promise à tous : la case « Urgence » se montre.
    urgence: bool,
    max: usize,
}

/// `GET /settings/instance/signalements`
pub async fn admin_page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    require_admin(&state, &ctx).await?;
    let lignes: Vec<(i64, String, String, Option<String>, i64)> = sqlx::query_as(
        "SELECT id, first_name, last_name, username, suspended_at FROM users
          WHERE suspended_at IS NOT NULL ORDER BY suspended_at DESC",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(web::html(AdminPage {
        groupes: [
            ("À traiter", fiches(&state.db, false).await?),
            ("Traités", fiches(&state.db, true).await?),
        ],
        suspendus: lignes
            .into_iter()
            .map(|(id, first, last, username, at)| {
                (
                    id,
                    nom_vu_par_un_autre(&first, &last, username.as_deref()),
                    date(at),
                )
            })
            .collect(),
        urgence: time::now() < state.config.messagerie_pour_tous,
        max: TEXTE_MAX,
        shell: ctx.shell("settings").await?,
    }))
}

#[derive(Deserialize)]
pub struct DecisionForm {
    action: String,
    #[serde(default)]
    raison: String,
    /// Case « Urgence » : suspendre malgré [`TROP_TOT`].
    #[serde(default)]
    urgence: Option<String>,
}

/// Les textes légaux promettent de ne pas suspendre avant cette date un compte
/// d'avant le 23 décembre 2026 qui n'a pas accepté les nouvelles conditions.
const TROP_TOT: &str = "Ce compte n'a pas accepté les conditions du 23 décembre 2026 : pas de suspension avant le 8 janvier 2027. En cas d'urgence seulement (contenu illégal, attaque ou danger pour quelqu'un), coche « Urgence ».";

/// `POST /settings/instance/signalements/{id}`
pub async fn decider(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<DecisionForm>,
) -> AppResult<Response> {
    require_admin(&state, &ctx).await?;
    let urgence = form.urgence.is_some();
    match appliquer(
        &state,
        ctx.user.id,
        id,
        &form.action,
        form.raison.trim(),
        urgence,
    )
    .await?
    {
        Ok(()) => ctx.flash_ok(action_label(&form.action)).await?,
        Err(refus) => ctx.flash_error(refus).await?,
    }
    Ok(see_other(ADMIN))
}

async fn appliquer(
    state: &AppState,
    par: i64,
    id: i64,
    action: &str,
    raison: &str,
    urgence: bool,
) -> AppResult<Result<(), &'static str>> {
    let db = &state.db;
    type Vise = (String, i64, Option<i64>, Option<i64>, Option<i64>, i64);
    let (genre, cible, space, vise, auteur, signale_le): Vise = sqlx::query_as(
        "SELECT cible_type, cible_id, space_id, vise_id, auteur_id, created_at
           FROM signalements_admin WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or(AppError::NotFound)?;
    if raison.is_empty() || raison.chars().count() > TEXTE_MAX {
        return Ok(Err(
            "Écris la raison de la décision (1 000 caractères au plus).",
        ));
    }
    let now = time::now();
    match action {
        "classer" => {}
        "ecole" => {
            let fait = sqlx::query(
                "UPDATE signalements SET ecole_prevenue_at = ?
                  WHERE id = ? AND organisation_id IS NOT NULL AND ecole_prevenue_at IS NULL
                    AND NOT EXISTS (SELECT 1 FROM users u
                                     WHERE (u.id = signalements.vise_id
                                            OR u.id IN (SELECT user_id FROM signalement_concernes
                                                         WHERE signalement_id = signalements.id))
                                       AND u.org_admin = 1)",
            )
            .bind(now)
            .bind(id)
            .execute(db)
            .await?
            .rows_affected();
            if fait == 0 {
                return Ok(Err(
                    "École déjà prévenue, ou signalement qui vise son administrateur.",
                ));
            }
        }
        "retirer" => {
            let fait = match (genre.as_str(), space) {
                ("note", Some(space)) => retirer_note(state, cible, space, signale_le).await?,
                ("espace", _) => retirer_espace(state, cible, vise, signale_le).await?,
                ("agenda", Some(space)) => retirer_agenda(db, cible, space, signale_le).await?,
                ("evenement", Some(space)) => {
                    retirer_evenement(db, cible, space, signale_le).await?
                }
                ("message", _) => messagerie::retirer_signale(state, cible).await?,
                _ => false,
            };
            if !fait {
                return Ok(Err("Ce contenu n'est plus partagé : rien à retirer."));
            }
        }
        "suspendre" => {
            if let Some(vise) = vise
                && !urgence
                && !messagerie::accord::conditions_en_vigueur(state, vise).await?
            {
                return Ok(Err(TROP_TOT));
            }
            // `session_epoch` change : une session gardée ne se rouvre pas
            // quand le compte est réactivé.
            let fait = sqlx::query(
                "UPDATE users SET suspended_at = ?, suspension_motif = ?,
                        session_epoch = session_epoch + 1
                  WHERE id = ? AND is_admin = 0 AND suspended_at IS NULL",
            )
            .bind(now)
            .bind(raison)
            .bind(vise)
            .execute(db)
            .await?
            .rows_affected();
            if fait == 0 {
                return Ok(Err("Ce compte ne peut pas être suspendu, ou l'est déjà."));
            }
            // Les téléphones et les notifications du compte : la réactivation n'en ressuscite aucun.
            if let Some(vise) = vise {
                crate::appli::jetons::retirer_tout(&mut *db.acquire().await?, vise).await?;
                crate::push::oublier(db, vise).await?;
                state.live.acces_perdu(db, vise).await;
            }
        }
        _ => return Err(AppError::NotFound),
    }
    let mut tx = db.begin().await?;
    sqlx::query(
        "INSERT INTO signalement_decisions (signalement_id, action, raison, par_id, at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(action)
    .bind(raison)
    .bind(par)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    // Prévenir l'école ne clôt pas le signalement.
    if action != "ecole" {
        sqlx::query("UPDATE signalements SET traite_at = ? WHERE id = ?")
            .bind(now)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    tracing::info!(action, "signalement : décision");
    if action != "ecole"
        && let Some(auteur) = auteur
    {
        prevenir(state, auteur, "Réponse à ton signalement", SUIVI);
    }
    if action == "retirer"
        && let Some(vise) = vise
    {
        prevenir(state, vise, "Une décision concerne ton compte", SUIVI);
    }
    Ok(Ok(()))
}

/// Sort une note de l'espace partagé : elle va dans le Perso de son auteur.
/// Une note plus récente que le signalement a repris le numéro d'une note
/// effacée : on n'y touche pas.
async fn retirer_note(state: &AppState, note: i64, space: i64, signale_le: i64) -> AppResult<bool> {
    let db = &state.db;
    let trouve: Option<(i64, i64)> = sqlx::query_as(
        "SELECT n.user_id, p.id FROM notes n
           JOIN spaces p ON p.user_id = n.user_id AND p.slug = 'perso'
          WHERE n.id = ? AND n.space_id = ? AND p.id != n.space_id AND n.created_at <= ?",
    )
    .bind(note)
    .bind(space)
    .bind(signale_le)
    .fetch_optional(db)
    .await?;
    let Some((auteur, perso)) = trouve else {
        return Ok(false);
    };
    sqlx::query("UPDATE notes SET space_id = ?, folder_id = NULL WHERE id = ?")
        .bind(perso)
        .bind(note)
        .execute(db)
        .await?;
    state.live.lecture_seule(db, note).await;
    // Ses images la suivent si l'auteur a encore accès à l'espace.
    let acces: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM space_access WHERE user_id = ? AND space_id = ?)",
    )
    .bind(auteur)
    .bind(space)
    .fetch_one(db)
    .await?;
    if acces {
        crate::notes::carry_images(state, auteur, note, space, perso, None).await?;
    }
    Ok(true)
}

/// L'agenda du groupe disparaît chez tout le monde, comme par « Ne plus
/// partager » (`calendar::groupe::retirer`) : le rendre à qui le gère lui
/// donnerait parfois le lien d'un membre parti. Plus récent que le signalement,
/// il a repris, avant 0090, le numéro d'un agenda effacé : on n'y touche pas.
async fn retirer_agenda(
    db: &SqlitePool,
    agenda: i64,
    space: i64,
    signale_le: i64,
) -> AppResult<bool> {
    Ok(sqlx::query(
        "DELETE FROM calendar_sources
          WHERE id = ? AND space_id = ? AND partagee = 1 AND created_at <= ?",
    )
    .bind(agenda)
    .bind(space)
    .bind(signale_le)
    .execute(db)
    .await?
    .rows_affected()
        == 1)
}

/// L'événement reste à son auteur, qui est de nouveau seul à le voir. Un numéro
/// effacé ne désigne plus rien (0095).
async fn retirer_evenement(
    db: &SqlitePool,
    evenement: i64,
    space: i64,
    signale_le: i64,
) -> AppResult<bool> {
    Ok(sqlx::query(
        "UPDATE events SET partage = 0
          WHERE id = ? AND space_id = ? AND partage = 1 AND created_at <= ?",
    )
    .bind(evenement)
    .bind(space)
    .bind(signale_le)
    .execute(db)
    .await?
    .rows_affected()
        == 1)
}

/// L'espace redevient celui de son seul propriétaire : ni membre, ni
/// invitation, ni lien public vers ses fichiers.
///
/// Un espace n'a pas de date de création : on exige le même propriétaire et un
/// membre d'avant le signalement, sinon son numéro a pu être redonné.
async fn retirer_espace(
    state: &AppState,
    space: i64,
    proprietaire: Option<i64>,
    signale_le: i64,
) -> AppResult<bool> {
    let db = &state.db;
    let le_meme: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM spaces s JOIN space_members m ON m.space_id = s.id
                         WHERE s.id = ? AND s.user_id = ? AND m.joined_at <= ?)",
    )
    .bind(space)
    .bind(proprietaire)
    .bind(signale_le)
    .fetch_one(db)
    .await?;
    if !le_meme {
        return Ok(false);
    }
    sqlx::query("DELETE FROM space_invitations WHERE space_id = ?")
        .bind(space)
        .execute(db)
        .await?;
    // Les invitations sur Survol qui y mènent aussi (`parrainage`) : le lien reste, sans le groupe.
    sqlx::query("UPDATE invitations SET space_id = NULL WHERE space_id = ?")
        .bind(space)
        .execute(db)
        .await?;
    sqlx::query(
        "UPDATE share_links SET revoked_at = ? WHERE revoked_at IS NULL
           AND file_id IN (SELECT id FROM files WHERE space_id = ?)",
    )
    .bind(time::now())
    .bind(space)
    .execute(db)
    .await?;
    vider(db, space).await?;
    state.live.acces_revus(db).await;
    groupe::effacer_confies(&mut *db.acquire().await?, space).await?;
    Ok(true)
}

/// `POST /settings/instance/comptes/{id}/reactiver`
pub async fn reactiver(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    require_admin(&state, &ctx).await?;
    let mut tx = state.db.begin().await?;
    let fait = sqlx::query(
        "UPDATE users SET suspended_at = NULL, suspension_motif = NULL
          WHERE id = ? AND suspended_at IS NOT NULL",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if fait == 0 {
        return Err(AppError::NotFound);
    }
    // Au journal du signalement qui avait suspendu le compte, s'il est encore là.
    sqlx::query(
        "INSERT INTO signalement_decisions (signalement_id, action, raison, par_id, at)
         SELECT d.signalement_id, 'reactiver', 'Compte réactivé', ?1, ?2
           FROM signalement_decisions d JOIN signalements s ON s.id = d.signalement_id
          WHERE s.vise_id = ?3 AND d.action = 'suspendre' ORDER BY d.id DESC LIMIT 1",
    )
    .bind(ctx.user.id)
    .bind(time::now())
    .bind(id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    tracing::info!("compte réactivé");
    ctx.flash_ok("Compte réactivé").await?;
    Ok(see_other(ADMIN))
}

/// Ménage : un signalement traité s'efface avec son journal 12 mois après la
/// dernière décision. Un signalement ouvert reste.
pub async fn purger(db: &SqlitePool, now: i64) -> sqlx::Result<u64> {
    Ok(sqlx::query(
        "DELETE FROM signalements WHERE traite_at IS NOT NULL
           AND max(traite_at, coalesce((SELECT max(at) FROM signalement_decisions d
                                         WHERE d.signalement_id = signalements.id), 0)) <= ?",
    )
    .bind(now - GARDE_JOURS * 86_400)
    .execute(db)
    .await?
    .rows_affected())
}

#[cfg(test)]
mod tests {
    use super::contient;

    #[test]
    fn le_passage_se_retrouve_malgre_le_markdown() {
        let note = "# Titre\n\nTu es **vraiment** nul,\nsors d'ici.";
        assert!(contient(note, "tu es vraiment nul, sors d’ici"));
        assert!(!contient(note, "tu es gentil"));
        assert!(!contient(note, " … "));
    }
}
