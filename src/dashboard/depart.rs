//! Bloc « Pour commencer » de l'Accueil d'un compte neuf : ce qu'il reste à
//! faire, lu dans les vraies données. Une étape faite disparaît ; toutes faites,
//! ou le bloc fermé à la main (`POST /visite`, `users.visite_vue_le`), il ne se
//! montre plus. Il remplace la visite guidée, que l'Aide relance.

use crate::AppState;
use crate::auth::session::Ctx;
use crate::calendar::ajout::Rappel;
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
    /// Ce qu'il reste à faire, dans l'ordre ; vide s'il ne reste que le rappel.
    pub etapes: Vec<Etape>,
    /// Des cours, et aucun rappel : le proposer, jamais l'allumer d'office.
    pub rappel: Option<Rappel>,
    /// Proposer l'espace Entreprise (voir `spaces::proposer_entreprise`).
    pub entreprise: bool,
    /// Compte d'école sans Alternance : proposer le journal, sur la même ligne.
    pub journal: bool,
}

/// Agenda, note et travail à plusieurs : ce que le compte a déjà fait.
type Fait = (Option<String>, Option<String>, bool, bool, bool);

/// Le bloc à montrer, s'il reste une étape. Dans Perso seulement : la liste est
/// celle du compte, pas d'un groupe. Jamais dans la démo statique ni en lecture
/// seule, où rien ne peut être créé.
pub async fn depart(state: &AppState, ctx: &Ctx) -> AppResult<Option<Depart>> {
    if crate::DEMO || ctx.lecture_seule || !ctx.user.visite_a_voir || !ctx.active.is_overview() {
        return Ok(None);
    }
    let (nom, ecole, agenda, note, groupe): Fait = sqlx::query_as(
        "SELECT u.username,
                (SELECT o.nom FROM organisations o WHERE o.id = u.organisation_id),
                EXISTS (SELECT 1 FROM agendas_vus WHERE user_id = u.id),
                EXISTS (SELECT 1 FROM notes WHERE user_id = u.id),
                EXISTS (SELECT 1 FROM space_members m JOIN spaces s ON s.id = m.space_id
                         WHERE m.user_id = u.id OR s.user_id = u.id)
                OR EXISTS (SELECT 1 FROM space_invitations i JOIN spaces s ON s.id = i.space_id
                            WHERE s.user_id = u.id)
           FROM users u WHERE u.id = ?",
    )
    .bind(ctx.user.id)
    .fetch_one(&state.db)
    .await?;

    let eleve = ctx.user.organisation_id.is_some();
    let mut etapes = Vec::new();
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
    if !agenda && !ctx.tools.is_cut("calendar") {
        let etape = Etape {
            titre: "Ajoute ton agenda",
            texte: if eleve {
                "Un lien à coller, et tes cours ou tes rendez-vous arrivent tout seuls. On te montre où le trouver."
            } else {
                "Un lien à coller, et tes rendez-vous arrivent tout seuls. On te montre où le trouver."
            },
            href: AGENDA,
            bouton: "Ajouter",
        };
        // Une école donne le lien ; les autres comptes ont à le chercher, et commencent par écrire.
        etapes.insert(if eleve { 0 } else { etapes.len() }, etape);
    }
    // Un élève arrive en classe, téléphone en main : une seule chose à la fois.
    if eleve {
        etapes.truncate(1);
    }
    let rappel = if agenda && !ctx.tools.is_cut("calendar") {
        Rappel::lire(state, ctx).await?.filter(|r| !r.actif)
    } else {
        None
    };
    if etapes.is_empty() && rappel.is_none() {
        return Ok(None);
    }
    let compte: Vec<String> = nom
        .map(|nom| format!("@{nom}"))
        .into_iter()
        .chain(ecole)
        .collect();
    Ok(Some(Depart {
        compte: compte.join(" · "),
        etapes,
        rappel,
        entreprise: crate::spaces::proposer_entreprise(ctx),
        // Alternance reste éteint d'office : c'est à la personne de l'allumer.
        journal: eleve
            && ["journal", "candidatures"]
                .iter()
                .all(|id| ctx.tools.tool(id).is_none()),
    }))
}

/// Le bloc propose déjà d'ajouter l'emploi du temps : « Aujourd'hui », juste
/// dessous sur le téléphone, ne le redit pas.
pub async fn propose_l_agenda(state: &AppState, ctx: &Ctx) -> AppResult<bool> {
    Ok(depart(state, ctx)
        .await?
        .is_some_and(|d| d.etapes.iter().any(|e| e.href == AGENDA)))
}
