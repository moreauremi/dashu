//! Phase « service » : l'index SQLite, reconstructible depuis le vault.
//!
//! Contiendra les requêtes sur les tables de `migrations_memoire/` (notes,
//! liens, révisions, jetons, recherche plein texte FTS5), le graphe et la
//! reconstruction complète (`dashu memoire reindexer`).
