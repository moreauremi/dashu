//! L'accord de chaque compte, avant d'entrer dans la messagerie (Antoine,
//! 23 décembre 2026). Sans lui : pas de conversation, et personne ne peut
//! joindre ni voir le compte dans Messages, sans qu'on dise pourquoi.
//!
//! À partir de `MESSAGERIE_POUR_TOUS_LE`, chacun est joignable sans avoir
//! accepté, sauf refus ou retrait ; mais Messages montre toujours les
//! conditions avant de s'ouvrir une première fois.
//!
//! La date et la version acceptées restent après un retrait (c'est la preuve) :
//! `messages_retrait_le` décide. Retirer : le compte quitte ses groupes et perd
//! ses invitations ;
//! ses conversations à deux restent chez l'autre, où plus rien ne part (même
//! refus que pour un compte suspendu), et lui reviennent s'il accepte de
//! nouveau. Ses messages suivent la règle des 12 mois.

use askama::Template;
use axum::extract::State;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::{demandes, refus, sortir};
use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::time;
use crate::web::{self, AppError, AppResult, see_other};

/// Version des conditions que l'accord porte : la date des CGU, à changer avec
/// elles et avec la date citée dans [`conditions`].
pub const VERSION: &str = "2026-12-23";

/// Accepter Messages vaut accepter les CGU : dite dans [`conditions`], et sur le site à côté du bouton, sans déplier.
const CGU: &str = "En acceptant, tu acceptes dès maintenant les conditions d'utilisation du 23 décembre 2026, dont les règles sur le signalement et la suspension.";

/// Ce qui se passe si on retire son accord (Réglages, site et app).
pub const RETRAIT: &str = "Fermer Messages : tu quittes tes groupes, plus personne ne peut t'écrire, et tes conversations à deux ne s'ouvrent plus chez toi. Tes messages restent chez les autres, 12 mois au plus après leur envoi. Si tu rouvres Messages, tu retrouves tes conversations à deux, pas tes groupes. Supprime avant les messages que tu ne veux pas laisser. Signale d'abord ce qui doit l'être.";

/// Les autres peuvent-ils joindre et voir le compte `u` ? Fragment SQL.
pub(super) fn donne(state: &AppState) -> &'static str {
    if pour_tous(state) {
        "u.messages_retrait_le IS NULL"
    } else {
        "(u.messages_accord_le IS NOT NULL AND u.messages_retrait_le IS NULL)"
    }
}

fn pour_tous(state: &AppState) -> bool {
    time::now() >= state.config.messagerie_pour_tous
}

/// Où en est un compte avec la messagerie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ouverture {
    /// Éteinte, ou école qui ne l'a pas ouverte.
    Absente,
    /// À proposer : le compte n'a pas encore répondu (son école, ou `None`).
    AAccepter(Option<i64>),
    /// Le compte a refusé, ou retiré son accord.
    Retiree(Option<i64>),
    /// Dans cette école, ou entre comptes personnels (`None`).
    Ouverte(Option<i64>),
}

impl Ouverture {
    /// A refusé, ou retiré son accord (page des réglages).
    pub fn refusee(&self) -> bool {
        matches!(self, Self::Retiree(_))
    }

    pub fn ouverte(&self) -> bool {
        matches!(self, Self::Ouverte(_))
    }

    pub fn absente(&self) -> bool {
        *self == Self::Absente
    }
}

/// La messagerie existe dans une école qui l'a ouverte, et pour tout compte
/// personnel : il peut toujours envoyer une demande (`demandes`).
pub async fn ouverture(state: &AppState, user: i64) -> sqlx::Result<Ouverture> {
    if !state.config.messagerie {
        return Ok(Ouverture::Absente);
    }
    let ligne: Option<(Option<i64>, bool, bool)> = sqlx::query_as(
        "SELECT u.organisation_id, u.messages_accord_le IS NOT NULL,
                u.messages_retrait_le IS NOT NULL
           FROM users u LEFT JOIN organisations o ON o.id = u.organisation_id
          WHERE u.id = ? AND u.suspended_at IS NULL
            AND (u.organisation_id IS NULL OR (o.closed_at IS NULL AND o.messagerie_ouverte = 1))",
    )
    .bind(user)
    .fetch_optional(&state.db)
    .await?;
    Ok(match ligne {
        None => Ouverture::Absente,
        Some((ecole, _, true)) => Ouverture::Retiree(ecole),
        Some((ecole, false, false)) => Ouverture::AAccepter(ecole),
        Some((ecole, true, false)) => Ouverture::Ouverte(ecole),
    })
}

/// Le compte est-il déjà tenu par les conditions du 23 décembre 2026 ? Oui s'il
/// est né depuis, s'il les a acceptées, ou une fois la date promise à tous
/// passée. Avant, on ne le suspend pas, sauf urgence (`signalements`).
pub async fn conditions_en_vigueur(state: &AppState, user: i64) -> sqlx::Result<bool> {
    if pour_tous(state) {
        return Ok(true);
    }
    let depuis = VERSION.parse().map_or(i64::MAX, time::day_start);
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users
                         WHERE id = ? AND (created_at >= ? OR messages_accord_le IS NOT NULL))",
    )
    .bind(user)
    .bind(depuis)
    .fetch_one(&state.db)
    .await
}

/// Ce qu'on lit avant d'accepter, sur le site comme dans l'app.
#[derive(Serialize)]
pub struct Conditions {
    pub version: &'static str,
    #[serde(rename = "title")]
    pub titre: &'static str,
    #[serde(rename = "paragraphs")]
    pub textes: Vec<String>,
    /// Le site : l'essentiel en trois lignes (icône, phrase), les textes derrière « Tout lire ».
    #[serde(skip)]
    pub en_bref: [(&'static str, &'static str); 3],
    /// Le site : [`CGU`], tant qu'accepter Messages les fait accepter.
    #[serde(skip)]
    pub cgu: Option<&'static str>,
    #[serde(rename = "agree")]
    pub bouton: &'static str,
    /// Le bouton du refus ; `None` : déjà refusé.
    #[serde(rename = "decline")]
    pub refuser: Option<&'static str>,
    /// La question des demandes par `@nom`, facultative ; `None` à l'école.
    #[serde(rename = "requests")]
    pub question: Option<demandes::Question>,
}

/// Textes d'Antoine Rousseau (23 décembre 2026).
pub fn conditions(state: &AppState, ouverture: Ouverture) -> Conditions {
    let ecole = matches!(
        ouverture,
        Ouverture::AAccepter(Some(_)) | Ouverture::Retiree(Some(_)) | Ouverture::Ouverte(Some(_))
    );
    let pour_tous = pour_tous(state);
    let qui = match (ecole, pour_tous) {
        (true, false) => {
            "Tu peux écrire aux personnes de ton école qui ont ouvert Messages elles aussi. Elles pourront t'écrire."
        }
        (false, false) => {
            "Tu peux écrire à une personne avec qui tu partages un espace, si elle a ouvert Messages elle aussi. Elle pourra t'écrire."
        }
        (true, true) => {
            "Tu peux écrire aux personnes de ton école, sauf à celles qui ont choisi de ne pas ouvrir Messages. Elles pourront t'écrire."
        }
        (false, true) => {
            "Tu peux écrire à une personne avec qui tu partages un espace, sauf si elle a choisi de ne pas ouvrir Messages. Elle pourra t'écrire."
        }
    };
    let mut textes: Vec<String> = [
        qui,
        "Les messages ne sont pas chiffrés comme tes notes, et s'effacent après 12 mois. Rémi héberge Survol : il s'est engagé à ne pas les lire, mais il garde un accès technique au serveur.",
        "Si quelqu'un signale un message, une copie de ce message et de quelques autres autour est transmise à l'administrateur de Survol.",
    ]
    .map(String::from)
    .into();
    if !ecole {
        textes.extend(["Quelqu'un qui connaît ton @nom exact peut demander à t'écrire, seulement si tu l'as permis dans Réglages › Compte. Tu acceptes ou non chaque demande.".to_string()]);
    }
    if pour_tous {
        textes.extend(["Si tu choisis de ne pas ouvrir Messages, personne ne peut t'écrire ni t'y trouver. Tu peux changer d'avis à tout moment dans Réglages › Compte.".to_string()]);
    } else {
        textes.extend([
            "Sans ton accord, personne ne peut t'écrire ni te trouver dans Messages. Tu peux changer d'avis à tout moment dans Réglages › Compte.".to_string(),
            format!(
                "À partir du {}, Messages s'ouvre pour tous les comptes, sauf ceux qui ont choisi de ne pas l'ouvrir.",
                time::date_long(time::paris_date(state.config.messagerie_pour_tous))
            ),
            CGU.to_string(),
        ]);
    }
    Conditions {
        version: VERSION,
        titre: "Avant d'ouvrir Messages",
        textes,
        en_bref: [
            ("users", qui),
            (
                "eye",
                "Tes messages s'effacent après 12 mois. Ils ne sont pas chiffrés comme tes notes : Rémi, qui héberge Survol, pourrait les lire, mais s'est engagé à ne pas le faire.",
            ),
            (
                "alert",
                "Un message signalé part chez l'administrateur de Survol, avec quelques messages autour.",
            ),
        ],
        cgu: (!pour_tous).then_some(CGU),
        bouton: if pour_tous {
            "J'ai compris, ouvrir Messages"
        } else {
            "J'accepte dès maintenant"
        },
        refuser: (!ouverture.refusee()).then_some("Ne pas ouvrir Messages"),
        question: (!ecole).then_some(demandes::QUESTION),
    }
}

/// Accepte les conditions `version` : celles qu'on a lues, sinon refus. Un
/// accord en cours garde sa date ; après un retrait, c'est un nouvel accord.
pub async fn accepter(state: &AppState, user: i64, version: &str) -> AppResult<()> {
    if ouverture(state, user).await? == Ouverture::Absente {
        return Err(AppError::NotFound);
    }
    if version != VERSION {
        return Err(refus("Ces conditions ont changé : relis-les."));
    }
    sqlx::query(
        "UPDATE users SET messages_accord_le = ?, messages_accord_version = ?,
                messages_retrait_le = NULL
          WHERE id = ? AND (messages_accord_le IS NULL OR messages_retrait_le IS NOT NULL)",
    )
    .bind(time::now())
    .bind(version)
    .bind(user)
    .execute(&state.db)
    .await?;
    Ok(())
}

/// Refuse, ou retire son accord (voir l'en-tête). Se
/// relance sans risque.
pub async fn retirer(state: &AppState, user: i64) -> AppResult<()> {
    if ouverture(state, user).await? == Ouverture::Absente {
        return Err(AppError::NotFound);
    }
    // D'abord l'accord : plus aucune invitation ne peut arriver ensuite.
    sqlx::query(
        "UPDATE users SET messages_retrait_le = coalesce(messages_retrait_le, ?) WHERE id = ?",
    )
    .bind(time::now())
    .bind(user)
    .execute(&state.db)
    .await?;
    sqlx::query("DELETE FROM conversation_membres WHERE user_id = ? AND etat = 'invite'")
        .bind(user)
        .execute(&state.db)
        .await?;
    let groupes: Vec<i64> = sqlx::query_scalar(
        "SELECT c.id FROM conversations c JOIN conversation_membres m ON m.conversation_id = c.id
          WHERE m.user_id = ? AND m.etat = 'actif' AND c.genre = 'groupe'",
    )
    .bind(user)
    .fetch_all(&state.db)
    .await?;
    for groupe in groupes {
        sortir(state, groupe, user, "parti").await?;
    }
    Ok(())
}

/// Ménage : la preuve d'un accord retiré s'efface 12 mois après la date où tous
/// sont joignables, ou après le retrait s'il est plus tardif. Le retrait reste :
/// il décide. Un accord en cours dure autant que le compte.
pub async fn purger(db: &SqlitePool, now: i64, pour_tous: i64) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE users SET messages_accord_le = NULL, messages_accord_version = NULL
          WHERE messages_accord_le IS NOT NULL AND max(messages_retrait_le, ?) <= ?",
    )
    .bind(pour_tous)
    .bind(now - super::GARDE_JOURS * 86_400)
    .execute(db)
    .await?;
    Ok(())
}

/// Accord, version, retrait : pour l'export et les réglages de l'app.
pub async fn trace(
    db: &SqlitePool,
    user: i64,
) -> sqlx::Result<(Option<i64>, Option<String>, Option<i64>)> {
    sqlx::query_as(
        "SELECT messages_accord_le, messages_accord_version, messages_retrait_le
           FROM users WHERE id = ?",
    )
    .bind(user)
    .fetch_one(db)
    .await
}

#[derive(Template)]
#[template(path = "messages/accord.html")]
struct AccordPage {
    conditions: Conditions,
    shell: Shell,
}

/// La page à la place de Messages, tant que le compte n'a pas accepté.
pub(super) async fn page(ctx: Ctx, state: &AppState, ouverture: Ouverture) -> AppResult<Response> {
    Ok(web::html(AccordPage {
        conditions: conditions(state, ouverture),
        shell: ctx.shell("messages").await?,
    }))
}

#[derive(Deserialize)]
pub struct AccordForm {
    #[serde(default)]
    version: String,
    /// `oui` ou `non` : la réponse à [`demandes::QUESTION`], facultative.
    demandes: Option<String>,
}

/// `POST /messages/accord`
pub async fn accepter_envoi(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<AccordForm>,
) -> AppResult<Response> {
    accepter(&state, ctx.user.id, &form.version).await?;
    if let Some(oui) = form.demandes {
        demandes::regler(&state, ctx.user.id, oui == "oui").await?;
    }
    Ok(see_other("/messages"))
}

/// `POST /messages/retrait`
pub async fn retirer_envoi(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    retirer(&state, ctx.user.id).await?;
    ctx.flash_ok("Messages est fermé pour toi. Tu peux l'ouvrir dans Réglages › Compte.")
        .await?;
    Ok(see_other("/settings/compte"))
}
