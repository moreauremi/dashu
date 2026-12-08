//! Phase « service » : le vault, source de vérité des notes.
//!
//! Contiendra la lecture et l'écriture atomique des fichiers
//! `<type>/<slug>.md` (écriture dans un temporaire, puis renommage dans le
//! même dossier), l'en-tête YAML via `modele::Frontmatter`, et le balayage
//! des modifications faites hors du service.
