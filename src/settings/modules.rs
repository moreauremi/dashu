//! Réglages › Instance › Modules (plan « librairie de modules », étape 2) :
//! l'état de chaque module sur ce serveur, en lecture seule, pour
//! l'administrateur. L'état se lit dans la configuration existante, sans
//! second registre : un module est installé quand son réglage l'est.

use askama::Template;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::AppState;
use crate::auth::session::Ctx;
use crate::registry::{self, Acces, Tool};
use crate::web::{self, AppError, AppResult, see_other};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Etat {
    Installe,
    Absent,
    /// L'état réel est ailleurs que dans ce binaire : rien n'est contrôlé.
    Ailleurs,
}

pub struct Module {
    pub nom: &'static str,
    pub detail: &'static str,
    pub etat: Etat,
    pub acces: Acces,
    /// Quoi taper sur le serveur pour l'installer, seulement s'il est absent.
    pub commande: &'static str,
}

#[derive(Template)]
#[template(path = "settings/_modules.html")]
pub struct ModulesCard {
    pub modules: Vec<Module>,
}

/// Accès d'un outil du registre. La mémoire s'ouvre à tous les comptes quand
/// `MEMOIRE_TOKEN_SERVICE` est réglé (chacun sur sa propre mémoire).
fn acces(state: &AppState, id: &str) -> Acces {
    if id == "memoire" && ouverte(state) {
        return Acces::Tous;
    }
    registry::get(id).map_or(Acces::Admin, |t| t.acces)
}

/// La mémoire est ouverte à chaque compte. Elle reste `Autorises` dans le
/// registre : le compte active ou coupe lui-même son autorisation (voir
/// [`registry::set_grant`]). Paiement allumé, elle est Ultra
/// (`abonnement::Niveau`) : plus d'interrupteur libre, les autorisations déjà
/// posées restent.
fn ouverte(state: &AppState) -> bool {
    state.config.stripe.is_none() && state.memoire.as_ref().is_some_and(|m| m.ouverte())
}

fn etat(installe: bool) -> Etat {
    if installe {
        Etat::Installe
    } else {
        Etat::Absent
    }
}

pub fn modules(state: &AppState) -> Vec<Module> {
    let c = &state.config;
    vec![
        Module {
            nom: "Fichiers",
            detail: "Envoi, aperçus et partage de fichiers (FILES_DIR).",
            etat: etat(c.files.is_some()),
            acces: acces(state, "files"),
            commande: "bash install.sh --fichiers",
        },
        Module {
            nom: "Conversions",
            detail: "Service dashu-worker : ffmpeg, pandoc, Typst… (WORK_DIR).",
            etat: etat(c.work_dir.is_some()),
            acces: Acces::Tous,
            commande: "bash install.sh --conversions",
        },
        Module {
            nom: "Téléchargeur de liens",
            detail: "yt-dlp, pour un seul compte (DOWNLOADER_EMAIL).",
            etat: etat(c.downloader_email.is_some()),
            acces: Acces::Autorises,
            commande: "dashu-telechargeur activer toi@example.com",
        },
        Module {
            nom: "Connecteur Claude",
            detail: "Dans le binaire : jeton personnel ou OAuth, par compte.",
            etat: Etat::Installe,
            acces: Acces::Tous,
            commande: "",
        },
        Module {
            nom: "Mémoire (outil)",
            detail: "Lecture de la mémoire de Claude, par le service mémoire.",
            etat: etat(state.memoire.is_some()),
            acces: acces(state, "memoire"),
            commande: "adresse et jeton du service dans /etc/dashu/dashu.env (README, « Mémoire »)",
        },
        Module {
            nom: "Recherche par le sens",
            detail: "Cet écran ne le contrôle pas : il tourne côté service.",
            etat: Etat::Ailleurs,
            acces: acces(state, "memoire"),
            commande: "",
        },
        Module {
            nom: "1Life",
            detail: "Génération de l'audit par l'API d'Anthropic (ANTHROPIC_API_KEY).",
            etat: etat(c.ai.key.is_some()),
            acces: acces(state, "1life"),
            commande: "ANTHROPIC_API_KEY dans /etc/dashu/dashu.env",
        },
        Module {
            nom: "Réunion",
            detail: "À l'essai : la transcription se fait dans le navigateur, le serveur donne le moteur (156 Mo).",
            etat: etat(c.reunion_dir.join("nemotron.onnx").exists()),
            acces: acces(state, "reunion"),
            commande: "dashu-reunion activer toi@example.com",
        },
        Module {
            nom: "Journal d'alternance",
            detail: "Dans le binaire : chaque compte l'allume lui-même (Réglages › Outils).",
            etat: Etat::Installe,
            acces: Acces::Tous,
            commande: "",
        },
        Module {
            nom: "Candidatures",
            detail: "Dans le binaire : chaque compte l'allume lui-même (Réglages › Outils).",
            etat: Etat::Installe,
            acces: Acces::Tous,
            commande: "",
        },
        Module {
            nom: "Minuteur de travail",
            detail: "Dans le binaire : chaque compte l'allume lui-même (Réglages › Outils).",
            etat: Etat::Installe,
            acces: Acces::Tous,
            commande: "",
        },
        Module {
            nom: "Révisions",
            detail: "Dans le binaire : chaque compte l'allume lui-même (Réglages › Outils).",
            etat: Etat::Installe,
            acces: Acces::Tous,
            commande: "",
        },
        Module {
            nom: "Portfolio",
            detail: "Pilote du portfolio : widget et page Synthèses.",
            etat: etat(state.portfolio.is_some()),
            acces: Acces::Admin,
            commande: "Adresse et jeton dans la carte Instance, plus haut",
        },
        Module {
            nom: "Validation iPhone",
            detail: "Dans le binaire : relaie les demandes de l'hôte.",
            etat: Etat::Installe,
            acces: Acces::Admin,
            commande: "",
        },
    ]
}

impl ModulesCard {
    pub fn render_html(state: &AppState) -> AppResult<String> {
        Ok(Self {
            modules: modules(state),
        }
        .render()?)
    }
}

// ---------------------------------------------------------------------
// Réglages › Modules, pour chaque compte (étape 3) : un interrupteur par
// module `Tous` installé, qui le coupe (ou, pour un module éteint par défaut
// comme le Journal, l'allume) pour tous les espaces du compte
// (`registry::set_enabled`). Les modules `Autorises` n'ont pas d'interrupteur.
// ---------------------------------------------------------------------

pub enum EtatCompte {
    Actif,
    Coupe,
    /// Module réservé, accordé par l'administrateur : rien à régler ici.
    Accorde,
}

pub struct Ligne {
    pub tool: &'static Tool,
    pub etat: EtatCompte,
}

/// Le module est installé sur ce serveur (même lecture que la carte Instance).
pub(crate) fn installe(state: &AppState, id: &str) -> bool {
    let c = &state.config;
    match id {
        "files" => c.files.is_some(),
        "tools" => c.work_dir.is_some(),
        "memoire" => state.memoire.is_some(),
        "1life" => c.ai.key.is_some(),
        _ => true,
    }
}

/// Les modules que ce compte voit : ceux qu'il règle, et les réservés qu'on
/// lui a accordés. Les autres (absents, non accordés, accueil) n'y sont pas.
async fn lignes(state: &AppState, user_id: i64) -> AppResult<Vec<Ligne>> {
    let rows = registry::granted(&state.db, user_id).await?;
    let has = |t: &Tool| rows.iter().any(|g| g == t.id);
    // Pas d'interrupteur de la mémoire pour un compte d'organisation : elle
    // lui est fermée (voir `registry::granted`).
    let organisation = crate::organisations::du_compte(&state.db, user_id)
        .await?
        .is_some();
    Ok(registry::TOOLS
        .iter()
        .filter(|t| t.maskable && installe(state, t.id))
        .filter_map(|tool| {
            let etat = match tool.acces {
                // Ouverte : sa ligne est l'autorisation que le compte s'est donnée.
                Acces::Autorises if tool.id == "memoire" && ouverte(state) && !organisation => {
                    if has(tool) {
                        EtatCompte::Actif
                    } else {
                        EtatCompte::Coupe
                    }
                }
                Acces::Tous if registry::is_cut(tool, has(tool)) => EtatCompte::Coupe,
                Acces::Tous => EtatCompte::Actif,
                Acces::Autorises if has(tool) => EtatCompte::Accorde,
                _ => return None,
            };
            Some(Ligne { tool, etat })
        })
        .collect())
}

/// Combien d'outils ce compte a allumés, sur combien qu'il voit. Alternance en
/// est un seul, allumé dès qu'un de ses onglets l'est.
pub(crate) async fn compte(state: &AppState, user_id: i64) -> AppResult<(usize, usize)> {
    let lignes = lignes(state, user_id).await?;
    let allumes = lignes
        .iter()
        .filter(|l| !registry::onglet_alternance(l.tool) && !matches!(l.etat, EtatCompte::Coupe))
        .count()
        + usize::from(alternance(&lignes));
    Ok((allumes, lignes.len() + 1 - registry::ALTERNANCE.len()))
}

/// Alternance est allumé : au moins un de ses onglets l'est.
pub fn alternance(lignes: &[Ligne]) -> bool {
    lignes
        .iter()
        .any(|l| registry::onglet_alternance(l.tool) && !matches!(l.etat, EtatCompte::Coupe))
}

/// Un module payant que le compte n'a pas : nom, icône, le niveau qui l'ouvre.
type Grise = (&'static str, &'static str, &'static str);

/// Les modules payants que le compte n'a pas, grisés avec le niveau qui les
/// ouvre (Premium : connecteur et API ; Ultra : Mémoire), et si le compte
/// peut s'abonner. Compte d'une école aux options Premium : « bientôt
/// disponible », sans achat. Jamais 1Life (il sort du produit vendu). Vide
/// pour une école sans options, ou quand le paiement est éteint.
async fn premium(state: &AppState, user_id: i64) -> AppResult<(Vec<Grise>, bool)> {
    use crate::abonnement::{Ecole, ecole};
    let bientot = match ecole(&state.db, user_id).await? {
        Ecole::Fermee => return Ok((Vec::new(), false)),
        Ecole::Ouverte => true,
        Ecole::Aucune if state.config.stripe.is_none() => return Ok((Vec::new(), false)),
        Ecole::Aucune => false,
    };
    let memoire = registry::granted(&state.db, user_id)
        .await?
        .iter()
        .any(|g| g == "memoire");
    let mut grises = Vec::new();
    if state.memoire.is_some() && (bientot || !memoire) {
        grises.push((
            "Mémoire",
            "brain",
            if bientot {
                "Ultra : bientôt disponible"
            } else {
                "Avec Ultra"
            },
        ));
    }
    if bientot || !crate::abonnement::api_permise(state, user_id).await? {
        grises.push((
            "Connecteur Claude et API",
            "link",
            if bientot {
                "Premium : bientôt disponible"
            } else {
                "Avec Premium"
            },
        ));
    }
    let achat = !bientot && !grises.is_empty();
    Ok((grises, achat))
}

#[derive(Template)]
#[template(path = "settings/_modules_compte.html")]
pub struct CompteCard {
    pub lignes: Vec<Ligne>,
    pub grises: Vec<Grise>,
    pub achat: bool,
}

impl CompteCard {
    pub async fn render_html(state: &AppState, user_id: i64) -> AppResult<String> {
        let (grises, achat) = premium(state, user_id).await?;
        Ok(Self {
            lignes: lignes(state, user_id).await?,
            grises,
            achat,
        }
        .render()?)
    }
}

/// Réponse htmx à un interrupteur : la carte, et la barre latérale avec celle
/// du téléphone (hx-swap-oob).
#[derive(Template)]
#[template(path = "settings/modules_fragment.html")]
struct Fragment {
    lignes: Vec<Ligne>,
    grises: Vec<Grise>,
    achat: bool,
    nav: Vec<&'static Tool>,
    tabs: Vec<&'static crate::tabbar::Tab>,
    base: String,
    /// Couleur de l'espace actif (l'onglet allumé de la barre).
    accent: String,
}

#[derive(Deserialize)]
pub struct ModuleForm {
    /// Case cochée : `1` ; décochée, le navigateur n'envoie rien.
    actif: Option<String>,
}

/// Allume ou coupe les deux onglets d'Alternance.
pub(crate) async fn regler_alternance(db: &SqlitePool, user: i64, actif: bool) -> AppResult<()> {
    for tool in registry::ALTERNANCE.into_iter().filter_map(registry::get) {
        registry::set_enabled(db, user, tool, actif).await?;
    }
    Ok(())
}

/// `POST /settings/modules/{id}` : active (`actif=1`) ou coupe un module pour
/// tout le compte. 404 pour tout ce qui n'a pas d'interrupteur : module
/// inconnu, `Autorises` ou `Admin` (aucune requête ne les accorde, sauf la
/// mémoire ouverte à tous, jamais à un compte d'organisation), accueil,
/// module non installé. `alternance` règle ses deux onglets d'un coup.
pub async fn set(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    axum::Form(form): axum::Form<ModuleForm>,
) -> AppResult<Response> {
    let actif = form.actif.is_some();
    let nom = if id == "alternance" {
        regler_alternance(&state.db, ctx.user.id, actif).await?;
        "Alternance"
    } else {
        let tool = registry::get(&id)
            .filter(|t| t.maskable && installe(&state, t.id))
            .filter(|t| {
                t.acces == Acces::Tous
                    || (t.id == "memoire" && ouverte(&state) && ctx.user.organisation_id.is_none())
            })
            .ok_or(AppError::NotFound)?;
        if tool.acces == Acces::Tous {
            registry::set_enabled(&state.db, ctx.user.id, tool, actif).await?;
        } else {
            registry::set_grant(&state.db, ctx.user.id, tool, actif).await?;
        }
        tool.name
    };

    if web::is_fragment_request(&headers) {
        let tools = registry::load(&state, ctx.user.id, ctx.active.id).await?;
        let tabs = crate::tabbar::du_site(
            ctx.user.mobile_tabs.as_deref(),
            tools.is_shown("files"),
            ctx.messages.is_some(),
        )
        .into_iter()
        .filter(|tab| registry::tool_of_tab(tab.key).is_none_or(|id| tools.is_shown(id)))
        .filter(|tab| tab.permis(ctx.messages.is_some()))
        .collect();
        let (grises, achat) = premium(&state, ctx.user.id).await?;
        return Ok(web::html(Fragment {
            lignes: lignes(&state, ctx.user.id).await?,
            grises,
            achat,
            nav: tools.visible().collect(),
            tabs,
            base: format!("/e/{}", ctx.active.slug),
            accent: ctx.active.color.to_string(),
        }));
    }
    let verbe = if actif { "activé" } else { "coupé" };
    ctx.flash_ok(format!("{nom} {verbe}")).await?;
    Ok(see_other("/settings/modules"))
}
