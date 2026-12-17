//! `dashu validation …` : ce que l'hôte commande, par
//! `/usr/local/sbin/dashu-validation` (deploy/lxc/dashu-validation), en root
//! dans le conteneur, lancé sous l'utilisateur dashu.
//!
//!   dashu validation deposer <id> <expire>      octets sur l'entrée standard
//!   dashu validation lire <id>                  une ligne, voir `lire`
//!   dashu validation resultat <id> <faite|echouee|refusee>   texte sur l'entrée
//!   dashu validation annuler <id>
//!
//! Chaque entrée est vérifiée avant tout usage (voir le module parent).

use std::io::{Read, Write};

use anyhow::ensure;
use sqlx::SqlitePool;

use super::{MAX_OCTETS_SOCIAL, MAX_RESULTAT, annuler, deposer, lire, resultat};

pub const USAGE: &str = "usage :
  dashu validation deposer <id> <expire>     range les octets de l'entrée standard (16 Kio au plus ; 6 Mio pour social)
  dashu validation lire <id>                 attente, non, oui … ou cle …
  dashu validation resultat <id> <faite|echouee|refusee>   texte sur l'entrée standard (2 Kio au plus)
  dashu validation annuler <id>";

/// Lit l'entrée standard, `max` octets au plus : un octet de plus est refusé.
fn entree(input: &mut impl Read, max: usize) -> anyhow::Result<Vec<u8>> {
    let mut octets = Vec::new();
    input.take(max as u64 + 1).read_to_end(&mut octets)?;
    ensure!(octets.len() <= max, "plus de {max} octets sur l'entrée");
    Ok(octets)
}

/// Une commande de `dashu validation`, à l'heure `now` ; ce qu'elle écrit
/// va dans `out`, ses refus sont des erreurs.
pub async fn executer(
    db: &SqlitePool,
    args: &[&str],
    input: &mut impl Read,
    out: &mut impl Write,
    now: i64,
) -> anyhow::Result<()> {
    match args {
        ["deposer", id, expire] => {
            let octets = entree(input, MAX_OCTETS_SOCIAL)?;
            deposer(db, id, expire, &octets, now).await?;
            writeln!(out, "déposée : {id}")?;
        }
        ["lire", id] => writeln!(out, "{}", lire(db, id, now).await?)?,
        ["resultat", id, statut] => {
            let texte = entree(input, MAX_RESULTAT)?;
            resultat(db, id, statut, &texte).await?;
            writeln!(out, "résultat noté : {statut}")?;
        }
        ["annuler", id] => writeln!(out, "{id} : {}", annuler(db, id, now).await?)?,
        _ => anyhow::bail!("{USAGE}"),
    }
    Ok(())
}
