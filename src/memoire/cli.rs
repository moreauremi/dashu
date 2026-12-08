//! Phase « service » : les commandes `dashu memoire …`.
//!
//! Contiendra le lancement du service (`dashu memoire`), la gestion des
//! jetons (`jeton creer|liste|revoquer`) et `reindexer`. Pour l'instant, la
//! commande répond qu'elle n'est pas encore disponible.

/// Point d'entrée de `dashu memoire <args…>` (`args` : ce qui suit `memoire`).
pub async fn run(_args: &[&str]) -> anyhow::Result<()> {
    anyhow::bail!("dashu memoire : pas encore disponible")
}
