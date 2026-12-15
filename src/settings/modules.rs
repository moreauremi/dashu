//! Réglages › Instance › Modules (plan « librairie de modules », étape 2) :
//! l'état de chaque module sur ce serveur, en lecture seule, pour
//! l'administrateur. L'état se lit dans la configuration existante, sans
//! second registre : un module est installé quand son réglage l'est.

use askama::Template;

use crate::AppState;
use crate::registry::{self, Acces};
use crate::web::AppResult;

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

/// Accès d'un outil du registre.
fn acces(id: &str) -> Acces {
    registry::get(id).map_or(Acces::Admin, |t| t.acces)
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
            acces: acces("files"),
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
            acces: acces("memoire"),
            commande: "adresse et jeton du service dans /etc/dashu/dashu.env (README, « Mémoire »)",
        },
        Module {
            nom: "Recherche par le sens",
            detail: "Cet écran ne le contrôle pas : il tourne côté service.",
            etat: Etat::Ailleurs,
            acces: acces("memoire"),
            commande: "",
        },
        Module {
            nom: "1Life",
            detail: "Génération de l'audit par l'API d'Anthropic (ANTHROPIC_API_KEY).",
            etat: etat(c.ai.key.is_some()),
            acces: acces("1life"),
            commande: "ANTHROPIC_API_KEY dans /etc/dashu/dashu.env",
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
