//! La mémoire commune de Claude (SPEC, « Mémoire de Claude »).
//!
//! Plusieurs comptes Claude, sans mémoire propre, puisent dans une mémoire
//! commune : un vault (dossier de notes Markdown, lisible par Obsidian) pour
//! les informations, et des « runs » séparés pour la sortie des agents. Un
//! gardien de quota prévient avant qu'un compte atteigne 100 %.
//!
//! Le même binaire porte les deux moitiés. `dashu memoire` est le service,
//! dans son propre conteneur : il écrit les notes (fichiers Markdown, source
//! de vérité), tient un index SQLite reconstructible, reçoit les runs et les
//! relevés de quota, et parle MCP (Model Context Protocol, le protocole par
//! lequel Claude appelle des outils) et REST. L'outil « Mémoire » de dashu
//! n'est qu'un lecteur : un client HTTP en lecture seule et des pages.
//! `modele` est le contrat que les deux moitiés partagent.

pub mod cli;
pub mod client;
pub mod equipe;
pub mod historique;
pub mod index;
pub mod liens;
pub mod locataire;
pub mod modele;
pub mod pages;
pub mod prix;
pub mod quota;
pub mod runs;
pub mod secrets;
pub mod serveur;
pub mod usage;
pub mod vault;
pub mod vecteurs;
