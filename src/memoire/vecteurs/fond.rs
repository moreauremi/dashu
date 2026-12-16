//! La tâche de fond : calcule les vecteurs des morceaux qui n'en ont pas.
//!
//! Elle ne tourne que si un encodeur est donné : un dossier de modèle
//! (`MEMOIRE_MODELE`, avec l'option `vecteurs`) ou un encodeur injecté (tests).
//! Le modèle se charge une fois, au premier morceau à calculer. Absent,
//! refusé ou en erreur : un message au journal, une seule fois, la tâche
//! s'arrête et le service marche comme sans vecteurs.
//!
//! L'encodeur chargé est rangé dans le service (`Service::encodeur`) : les
//! requêtes encodent leur question avec le même exemplaire des poids, jamais
//! un second.

use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::Duration;

use super::{Encodeur, stockage};
use crate::memoire::serveur::Service;

/// Morceaux calculés d'un coup (un lot à la fois, dans un fil à part).
const LOT: i64 = 16;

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
    loop {
        let Some(s) = service.upgrade() else {
            return Ok(());
        };
        let lot = stockage::a_calculer(&s.principal.pool, LOT).await?;
        if lot.is_empty() {
            if calcules > 0 {
                let e = stockage::etat(&s.principal.pool).await?;
                tracing::info!(
                    calcules = e.calcules,
                    morceaux = e.morceaux,
                    "vecteurs à jour"
                );
                calcules = 0;
            }
            drop(s);
            tokio::time::sleep(pause).await;
            continue;
        }
        let Some((enc, revision)) = s.encodeur.get().cloned() else {
            let dossier = modele.clone().expect("dossier ou encodeur injecté");
            tracing::info!(dossier = %dossier.display(), "chargement du modèle de vecteurs");
            let charge = charger(dossier).await?;
            let n = stockage::invalider_autres_modeles(&s.principal.pool, &charge.1).await?;
            if n > 0 {
                tracing::info!(n, "vecteurs d'un autre modèle remis en attente");
            }
            let _ = s.encodeur.set(charge);
            continue;
        };
        let textes: Vec<String> = lot
            .iter()
            .map(|(_, _, t)| format!("passage: {t}"))
            .collect();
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
            stockage::ranger(&s.principal.pool, *id, hash, v, &revision).await?;
        }
        calcules += lot.len();
        drop(s);
        // Laisse la main aux requêtes entre deux lots.
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
