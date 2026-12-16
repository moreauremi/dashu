//! Les commandes `dashu memoire …`, sur le serveur de la mémoire.
//!
//! * `dashu memoire` : le service, sur `127.0.0.1:3100` ;
//! * `dashu memoire jeton creer <nom> <lecture|journal|ecriture>` : affiche le
//!   jeton une seule fois (seule son empreinte SHA-256 est gardée) ;
//! * `dashu memoire jeton liste` : nom, portée, création, dernière
//!   utilisation, jamais le jeton ;
//! * `dashu memoire jeton revoquer <nom>` ;
//! * `dashu memoire locataire creer` : tire un identifiant (16 caractères
//!   hexadécimaux), crée `comptes/<id>/{vault,runs,index.db}` sous
//!   `MEMOIRE_RACINE` et l'affiche ; `locataire liste` : les identifiants
//!   existants ; `locataire supprimer <id>` : supprime son dossier entier
//!   (jamais `principal`). Un locataire n'existe que par son dossier. Pas de
//!   balayage automatique des orphelins (dossier sans compte dashu) : `liste`
//!   les montre, `supprimer` les enlève ;
//! * `dashu memoire epingler <slug>` / `desepingler <slug>` : épingle une note
//!   (son corps entre en entier dans `contexte`) ou la désépingle. Seul
//!   moyen côté serveur : ni MCP ni l'API n'épinglent, pour qu'une note
//!   piégée ne s'installe pas au début de toutes les sessions. Marche
//!   service arrêté ou non (le balayage suivant le prend en compte) ;
//! * `dashu memoire reindexer [<id>]` (sans identifiant : `principal`) : reconstruit notes, liens, recherche et runs
//!   à partir des fichiers ; jetons, relevés de quota et révisions restent,
//!   les compteurs de lecture repartent de zéro. Marche service arrêté ;
//! * `dashu memoire modele verifier <dossier>` : contrôle les SHA-256 des
//!   fichiers du modèle de recherche vectorielle (`vecteurs::modele`) ;
//! * `dashu memoire modele etat` : morceaux de texte, vecteurs calculés et en
//!   attente (marche service arrêté ou non) ;
//! * `dashu memoire modele encoder <dossier> <texte>` : charge le modèle et
//!   affiche le nombre de dimensions et les 8 premières valeurs du vecteur.
//!
//! Réglage par l'environnement seulement (`ServiceConfig::from_env`), sans
//! aucune variable de dashu.

use std::io::Write;

use super::index;
use super::locataire::Locataire;
use super::modele::Scope;
use super::runs;
use super::serveur::{self, ServiceConfig};
use super::vault::Vault;
use super::vecteurs;
#[cfg(feature = "vecteurs")]
use super::vecteurs::Encodeur;

const USAGE: &str = "usage :
  dashu memoire                                   lance le service (127.0.0.1:3100)
  dashu memoire jeton creer <nom> <lecture|journal|ecriture>
  dashu memoire jeton liste
  dashu memoire jeton revoquer <nom>
  dashu memoire locataire creer                   crée un locataire et affiche son identifiant
  dashu memoire locataire liste                   les identifiants des locataires
  dashu memoire locataire supprimer <id>          supprime un locataire et tout son dossier (irréversible)
  dashu memoire epingler <slug>                   épingle une note (jamais par MCP)
  dashu memoire desepingler <slug>                la désépingle
  dashu memoire reindexer [<id>]                  reconstruit l'index depuis le vault et les runs (ou celui d'un locataire)
  dashu memoire modele verifier <dossier>         contrôle les SHA-256 du modèle de vecteurs
  dashu memoire modele etat                       morceaux, vecteurs calculés et en attente
  dashu memoire modele encoder <dossier> <texte>  encode le texte tel quel (préfixe query: ou passage:)";

/// Point d'entrée de `dashu memoire <args…>` (`args` : ce qui suit `memoire`).
pub async fn run(args: &[&str]) -> anyhow::Result<()> {
    let config = ServiceConfig::from_env();
    if args.is_empty() {
        init_tracing();
        return serveur::serve(config).await;
    }
    let mut out = std::io::stdout();
    executer(&config, args, &mut out).await
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "info,sqlx=warn".into());
    // Couleurs seulement dans un terminal (journald, sinon, classe les
    // lignes en « blob »).
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stdout()))
        .try_init();
}

fn date(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0)
        .map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_default()
}

/// Les commandes autres que le service, écrites dans `out` (testable).
pub async fn executer(
    config: &ServiceConfig,
    args: &[&str],
    out: &mut impl Write,
) -> anyhow::Result<()> {
    match args {
        ["jeton", "creer", nom, portee] => {
            let scope: Scope = portee.parse().map_err(anyhow::Error::msg)?;
            let pool = index::ouvrir(&config.database_url).await?;
            let jeton = index::creer_jeton(&pool, nom, scope, crate::time::now()).await?;
            writeln!(
                out,
                "Jeton « {nom} » (portée {scope}), affiché une seule fois :"
            )?;
            writeln!(out, "{jeton}")?;
            Ok(())
        }
        ["jeton", "liste"] => {
            let pool = index::ouvrir(&config.database_url).await?;
            let jetons = index::lister_jetons(&pool).await?;
            if jetons.is_empty() {
                writeln!(out, "Aucun jeton.")?;
            }
            for j in jetons {
                let dernier = j
                    .last_used_at
                    .map_or_else(|| "jamais utilisé".to_string(), date);
                writeln!(
                    out,
                    "{}\t{}\tcréé {}\t{}",
                    j.name,
                    j.scope,
                    date(j.created_at),
                    dernier
                )?;
            }
            Ok(())
        }
        ["jeton", "revoquer", nom] => {
            let pool = index::ouvrir(&config.database_url).await?;
            if index::revoquer_jeton(&pool, nom).await? {
                writeln!(out, "Jeton « {nom} » révoqué.")?;
                Ok(())
            } else {
                anyhow::bail!("aucun jeton « {nom} »")
            }
        }
        ["locataire", "creer"] => {
            let l = serveur::espace::creer_locataire(&config.racine).await?;
            writeln!(out, "{}", l.as_str())?;
            Ok(())
        }
        ["locataire", "supprimer", id] => {
            // L'identifiant exact, jamais `principal` : `supprimer_locataire` refuse.
            let l = Locataire::valider(id).map_err(anyhow::Error::msg)?;
            if serveur::espace::supprimer_locataire(&config.racine, &l).await? {
                writeln!(
                    out,
                    "Locataire {id} supprimé (irréversible : seule la sauvegarde permet de revenir)."
                )?;
            } else {
                writeln!(out, "Locataire {id} : déjà absent.")?;
            }
            Ok(())
        }
        ["locataire", "liste"] => {
            let ids = serveur::espace::lister_locataires(&config.racine)?;
            if ids.is_empty() {
                writeln!(out, "Aucun locataire.")?;
            }
            for l in ids {
                writeln!(out, "{}", l.as_str())?;
            }
            Ok(())
        }
        [commande @ ("epingler" | "desepingler"), slug] => {
            let vault = Vault::new(&config.vault);
            let epingler = *commande == "epingler";
            if vault.epingler(slug, epingler).await? {
                writeln!(
                    out,
                    "{} : {slug} (pris en compte au prochain balayage, 30 s au plus).",
                    if epingler {
                        "Épinglée"
                    } else {
                        "Désépinglée"
                    }
                )?;
            } else {
                writeln!(
                    out,
                    "« {slug} » est déjà {}.",
                    if epingler {
                        "épinglée"
                    } else {
                        "désépinglée"
                    }
                )?;
            }
            Ok(())
        }
        ["reindexer"] => {
            let pool = index::ouvrir(&config.database_url).await?;
            let vault = Vault::new(&config.vault);
            vault.preparer().await?;
            let bilan = index::synchroniser(&pool, &vault, true, crate::time::now()).await?;
            let nb_runs = runs::reindexer(&pool, &config.runs).await?;
            writeln!(
                out,
                "Index reconstruit : {} notes, {} retirées, {nb_runs} runs.",
                bilan.indexees, bilan.retirees
            )?;
            Ok(())
        }
        ["reindexer", id] => {
            // Un locataire : son index est refait d'après son vault (restauration).
            let l = Locataire::valider(id).map_err(anyhow::Error::msg)?;
            serveur::espace::preparer_locataire(&config.racine, &l).await?;
            let (vault, _) = l.chemins(&config.racine).expect("pas principal");
            let index = l.index(&config.racine).expect("pas principal");
            let pool = index::ouvrir(&format!("sqlite://{}", index.display())).await?;
            let bilan =
                index::synchroniser(&pool, &Vault::new(&vault), true, crate::time::now()).await?;
            writeln!(
                out,
                "Index du locataire {id} reconstruit : {} notes, {} retirées.",
                bilan.indexees, bilan.retirees
            )?;
            Ok(())
        }
        ["modele", "etat"] => {
            let pool = index::ouvrir(&config.database_url).await?;
            let e = vecteurs::stockage::etat(&pool).await?;
            writeln!(
                out,
                "{} morceaux : {} vecteurs calculés, {} en attente.",
                e.morceaux, e.calcules, e.en_attente
            )?;
            Ok(())
        }
        #[cfg(not(feature = "vecteurs"))]
        ["modele", "verifier" | "encoder", ..] => {
            anyhow::bail!("recherche vectorielle absente de ce binaire (option vecteurs)")
        }
        #[cfg(feature = "vecteurs")]
        ["modele", "verifier", dossier] => {
            for ligne in vecteurs::modele::verifier(dossier.as_ref(), vecteurs::modele::EMPREINTES)?
            {
                writeln!(out, "{ligne}")?;
            }
            Ok(())
        }
        #[cfg(feature = "vecteurs")]
        ["modele", "encoder", dossier, texte] => {
            let e5 = vecteurs::E5::charger(dossier.as_ref())?;
            let v = e5.encoder(&[texte])?.remove(0);
            writeln!(out, "{} dimensions : {:?}", v.len(), &v[..v.len().min(8)])?;
            Ok(())
        }
        _ => anyhow::bail!("{USAGE}"),
    }
}
