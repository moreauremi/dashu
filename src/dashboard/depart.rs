//! Bloc « Pour commencer » de l'Accueil d'un compte neuf : ce qu'il reste à
//! faire, lu dans les vraies données. Une étape faite disparaît ; toutes faites,
//! ou le bloc fermé à la main (`POST /visite`, `users.visite_vue_le`), il ne se
//! montre plus. Il remplace la visite guidée, que l'Aide relance.

use sqlx::SqlitePool;

use crate::auth::session::Ctx;
use crate::web::AppResult;

/// Où mène l'étape « Ajoute ton agenda ».
const AGENDA: &str = "/calendar/ajouter";

/// L'étape « Travaille à plusieurs » : la page la remplace par la fenêtre
/// « Nouvel espace » quand le compte peut en créer un.
pub const GROUPE: &str = "/settings/espaces#espaces";

pub struct Etape {
    pub titre: &'static str,
    pub texte: &'static str,
    pub href: &'static str,
    pub bouton: &'static str,
}

pub struct Depart {
    /// « @ines.morel · Campus Demo » ; vide sans nom d'utilisateur ni école.
    pub compte: String,
    /// Ce qu'il reste à faire, dans l'ordre ; jamais vide.
    pub etapes: Vec<Etape>,
    /// Proposer l'espace Entreprise (voir `spaces::proposer_entreprise`).
    pub entreprise: bool,
    /// Compte d'école sans Alternance : « En alternance ? Allume le journal ».
    pub journal: bool,
    /// L'étape de l'iPhone (écran d'accueil, rappels) : aucun appareil ne reçoit
    /// encore les rappels. Le navigateur la montre ou non (`app.js`).
    pub iphone: bool,
}

/// Agenda, note, travail à plusieurs et rappels : ce que le compte a déjà fait.
type Fait = (Option<String>, Option<String>, bool, bool, bool, bool);

/// Le bloc à montrer, s'il reste une étape. Jamais dans la démo statique ni en
/// lecture seule, où rien ne peut être créé.
pub async fn depart(db: &SqlitePool, ctx: &Ctx) -> AppResult<Option<Depart>> {
    if crate::DEMO || ctx.lecture_seule || !ctx.user.visite_a_voir {
        return Ok(None);
    }
    let (nom, ecole, agenda, note, groupe, rappels): Fait = sqlx::query_as(
        "SELECT u.username,
                (SELECT o.nom FROM organisations o WHERE o.id = u.organisation_id),
                EXISTS (SELECT 1 FROM agendas_vus WHERE user_id = u.id),
                EXISTS (SELECT 1 FROM notes WHERE user_id = u.id),
                EXISTS (SELECT 1 FROM space_members m JOIN spaces s ON s.id = m.space_id
                         WHERE m.user_id = u.id OR s.user_id = u.id)
                OR EXISTS (SELECT 1 FROM space_invitations i JOIN spaces s ON s.id = i.space_id
                            WHERE s.user_id = u.id),
                EXISTS (SELECT 1 FROM push_subscriptions WHERE user_id = u.id)
           FROM users u WHERE u.id = ?",
    )
    .bind(ctx.user.id)
    .fetch_one(db)
    .await?;

    let mut etapes = Vec::new();
    if !agenda && !ctx.tools.is_cut("calendar") {
        etapes.push(Etape {
            titre: "Ajoute ton agenda",
            texte: "Un lien à coller, et tes cours ou tes rendez-vous arrivent tout seuls. On te montre où le trouver.",
            href: AGENDA,
            bouton: "Ajouter",
        });
    }
    if !note && ctx.tools.is_shown("notes") {
        etapes.push(Etape {
            titre: "Écris ta première note",
            texte: "Elle s'enregistre toute seule.",
            href: "/notes/new",
            bouton: "Écrire",
        });
    }
    if !groupe {
        etapes.push(Etape {
            titre: "Travaille à plusieurs",
            texte: "Crée un espace pour ton groupe, puis invite par @nom.",
            href: GROUPE,
            bouton: "Créer",
        });
    }
    if etapes.is_empty() {
        return Ok(None);
    }
    // Après le contrôle : cette étape ne garde jamais le bloc ouvert à elle seule.
    etapes.push(Etape {
        titre: "Mets Survol à ta main",
        texte: "Thème, taille, ta couleur\u{a0}: trois choix, et c'est chez toi.",
        href: crate::settings::display::PERSONNALISER,
        bouton: "Personnaliser",
    });
    let compte: Vec<String> = nom
        .map(|nom| format!("@{nom}"))
        .into_iter()
        .chain(ecole)
        .collect();
    Ok(Some(Depart {
        compte: compte.join(" · "),
        etapes,
        entreprise: crate::spaces::proposer_entreprise(ctx),
        // Alternance reste éteint d'office : on dit seulement où l'allumer.
        journal: ctx.user.organisation_id.is_some()
            && ["journal", "candidatures"]
                .iter()
                .all(|id| ctx.tools.tool(id).is_none()),
        iphone: !rappels,
    }))
}

/// Le bloc propose déjà d'ajouter l'emploi du temps : « Aujourd'hui », juste
/// dessous sur le téléphone, ne le redit pas.
pub async fn propose_l_agenda(db: &SqlitePool, ctx: &Ctx) -> AppResult<bool> {
    Ok(depart(db, ctx)
        .await?
        .is_some_and(|d| d.etapes.iter().any(|e| e.href == AGENDA)))
}
