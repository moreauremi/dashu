//! Phase « service » : le serveur MCP de la mémoire.
//!
//! Contiendra `POST /mcp` et les six outils (`contexte`, `chercher`, `lire`,
//! `ecrire`, `modifier`, `archiver`), bâtis sur `crate::mcp::rpc`. La réponse
//! à `tools/list` reste sous `modele::TOOLS_LIST_MAX_OCTETS`, et les outils
//! d'écriture sont masqués aux jetons de portée inférieure.
