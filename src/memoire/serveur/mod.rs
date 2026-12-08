//! Phase « service » : le serveur HTTP de la mémoire.
//!
//! Contiendra le routeur REST (`/health`, `/api/notes`, `/api/graphe`,
//! `/api/contexte`, `/api/runs`, `/api/quota`, `/api/vault.zip`), les jetons
//! `mem_…` et leurs portées, le refus de tout en-tête `Origin` et le balayage
//! périodique du vault. Le serveur MCP est dans `mcp`.

pub mod mcp;
