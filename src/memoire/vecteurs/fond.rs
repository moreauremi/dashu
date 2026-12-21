//! La tâche de fond : calcule les vecteurs des morceaux qui n'en ont pas, à
//! tour de rôle : un lot pour `principal`, puis un lot par locataire présent
//! sur le disque, chacun dans son propre index.
//!
//! Elle ne tourne que si un encodeur est donné : un dossier de modèle
//! (`MEMOIRE_MODELE`, avec l'option `vecteurs`) ou un encodeur injecté (tests).
//! Le modèle se charge une fois, au démarrage de la tâche, pour tous les espaces. Absent,
//! refusé ou en erreur : un message au journal, une seule fois, la tâche
//! s'arrête et le service marche comme sans vecteurs.
//!
//! L'encodeur chargé est rangé dans le service (`Service::encodeur`) : les
//! requêtes encodent leur question avec le même exemplaire des poids, jamais
//! un second.

use std::collections::HashSet;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::Duration;

use sqlx::SqlitePool;

use super::{Encodeur, stockage};
use crate::memoire::serveur::Service;
use crate::memoire::serveur::espace::lister_locataires;

/// Morceaux calculés d'un coup (un lot à la fois, dans un fil à part).
///
/// 2 et non 16 : l'attention de l'encodeur garde lot × 12 têtes × 512 × 512
/// flottants, soit 570 Mo de plus à 16 morceaux de 512 jetons (pic de mémoire
/// anonyme 1 328 Mio contre 927 Mio à 2, mesuré), et l'indexation n'en est pas
/// plus lente (180 s contre 211 s pour 567 morceaux).
const LOT: i64 = 2;

pub type EncodeurPartage = Arc<dyn Encodeur + Send + Sync>;

/// Un encodeur déjà prêt et la révision du modèle qu'il représente (tests).
#[derive(Clone)]
pub struct EncodeurInjecte {
    pub encodeur: EncodeurPartage,
    pub revision: String,
}

impl fmt::Debug for EncodeurInjecte {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "EncodeurInjecte({})", self.revision)
    }
}

/// Charge l'encodeur du dossier (lecture et vérification dans un fil
/// bloquant : le fichier fait 470 Mo).
#[cfg(feature = "vecteurs")]
async fn charger(dossier: PathBuf) -> anyhow::Result<(EncodeurPartage, String)> {
    let revision = crate::memoire::vault::revision(super::modele::EMPREINTES.as_bytes());
    let e5 = tokio::task::spawn_blocking(move || super::E5::charger(&dossier)).await??;
    Ok((Arc::new(e5), revision))
}

#[cfg(not(feature = "vecteurs"))]
async fn charger(_dossier: PathBuf) -> anyhow::Result<(EncodeurPartage, String)> {
    anyhow::bail!("option vecteurs absente de ce binaire")
}

/// Lance la tâche si un encodeur est configuré.
pub fn lancer(service: &Arc<Service>, modele: Option<PathBuf>, injecte: Option<EncodeurInjecte>) {
    if modele.is_none() && injecte.is_none() {
        tracing::info!("recherche vectorielle inactive : MEMOIRE_MODELE n'est pas donné");
        return;
    }
    let pause = service.config().vecteurs_pause;
    if let Some(i) = injecte {
        let _ = service.encodeur.set((i.encodeur, i.revision));
    }
    let service = Arc::downgrade(service);
    tokio::spawn(async move {
        if let Err(error) = boucle(service, modele, pause).await {
            tracing::warn!(
                "recherche vectorielle inactive, la recherche par mots continue : {error:#}"
            );
        }
    });
}

async fn boucle(
    service: Weak<Service>,
    modele: Option<PathBuf>,
    pause: Duration,
) -> anyhow::Result<()> {
    let mut calcules = 0usize;
    // Les index dont les vecteurs d'un autre modèle sont déjà remis en attente.
    let mut verifies = HashSet::new();
    // Les locataires dont l'échec a déjà été signalé au journal.
    let mut signales = HashSet::new();
    loop {
        let Some(s) = service.upgrade() else {
            return Ok(());
        };
        // Chargé tout de suite, pas au premier morceau à calculer : après un
        // redémarrage où tout est calculé, les requêtes ont besoin de lui.
        let enc = match s.encodeur.get().cloned() {
            Some(e) => e,
            None => {
                let dossier = modele.clone().expect("dossier ou encodeur injecté");
                tracing::info!(dossier = %dossier.display(), "chargement du modèle de vecteurs");
                let _ = s.encodeur.set(charger(dossier).await?);
                continue;
            }
        };
        // Tour de rôle : `principal` d'abord, puis un lot par locataire. Un
        // locataire très actif ne retarde donc personne.
        let mut faits = lot(&s.principal.pool, "principal", &enc, &mut verifies).await?;
        let presents = lister_locataires(&s.config().racine).unwrap_or_else(|error| {
            tracing::warn!("liste des locataires : {error:#}");
            Vec::new()
        });
        for l in &presents {
            let fait = match s.ouvrir_espace(l).await {
                Ok(Some(e)) => lot(&e.pool, l.as_str(), &enc, &mut verifies).await,
                // Supprimé depuis la liste : rien à faire, rien à recréer.
                Ok(None) => continue,
                Err(error) => Err(error),
            };
            match fait {
                Ok(n) => {
                    faits += n;
                    signales.remove(l.as_str());
                }
                // Supprimé pendant le lot (pool fermé) : on passe au suivant.
                Err(_) if !l.base(&s.config().racine).is_some_and(|b| b.is_dir()) => {}
                Err(error) => {
                    if signales.insert(l.as_str().to_string()) {
                        tracing::warn!(locataire = l.as_str(), "vecteurs : {error:#}");
                    }
                }
            }
        }
        calcules += faits;
        drop(s);
        if faits == 0 {
            if calcules > 0 {
                tracing::info!(calcules, "vecteurs à jour");
                calcules = 0;
            }
            tokio::time::sleep(pause).await;
        } else {
            // Laisse la main aux requêtes entre deux tours.
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// Un lot de morceaux sans vecteur dans l'index `pool` ; rend leur nombre.
/// `cle` nomme l'index (`principal` ou l'identifiant d'un locataire) : à sa
/// première visite, ses vecteurs d'un autre modèle repartent en attente.
async fn lot(
    pool: &SqlitePool,
    cle: &str,
    (enc, revision): &(EncodeurPartage, String),
    verifies: &mut HashSet<String>,
) -> anyhow::Result<usize> {
    if !verifies.contains(cle) {
        let n = stockage::invalider_autres_modeles(pool, revision).await?;
        if n > 0 {
            tracing::info!(n, cle, "vecteurs d'un autre modèle remis en attente");
        }
        verifies.insert(cle.to_string());
    }
    let lot = stockage::a_calculer(pool, LOT).await?;
    if lot.is_empty() {
        return Ok(0);
    }
    let textes: Vec<String> = lot
        .iter()
        .map(|(_, _, t)| format!("passage: {t}"))
        .collect();
    let enc = enc.clone();
    let vecteurs = tokio::task::spawn_blocking(move || {
        let refs: Vec<&str> = textes.iter().map(String::as_str).collect();
        enc.encoder(&refs)
    })
    .await??;
    anyhow::ensure!(
        vecteurs.len() == lot.len(),
        "l'encodeur a rendu {} vecteurs pour {} textes",
        vecteurs.len(),
        lot.len()
    );
    for ((id, hash, _), v) in lot.iter().zip(&vecteurs) {
        stockage::ranger(pool, *id, hash, v, revision).await?;
    }
    Ok(lot.len())
}
