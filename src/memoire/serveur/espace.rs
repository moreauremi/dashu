//! L'espace de stockage d'un locataire : son index SQLite, son vault et son
//! verrou d'écriture (SPEC, « Locataires »).
//!
//! `principal` est l'espace d'origine (`DATABASE_URL`, `MEMOIRE_VAULT`). Un
//! autre locataire vit sous `<racine>/comptes/<id>/{vault,runs,index.db}` et
//! n'existe que si ce dossier existe : `dashu memoire locataire creer` le
//! crée, le service ne crée jamais rien de lui-même. L'espace s'ouvre à la
//! première requête et se referme (sort de la table) dès que le dossier
//! disparaît.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use axum::http::StatusCode;
use axum::response::Response;
use sqlx::SqlitePool;
use tokio::sync::Mutex;

use super::limites::{Classe, Quotas, message_trop_d_appels};
use super::{Jeton, Service};
use crate::mcp::rpc::http_error;
use crate::memoire::index;
use crate::memoire::locataire::Locataire;
use crate::memoire::vault::Vault;
use crate::memoire::vecteurs::fond::EncodeurPartage;

/// Même texte pour un locataire absent et pour un refus : rien ne révèle
/// quels locataires existent.
pub(super) const REFUS_LOCATAIRE: &str = "locataire absent ou refusé";

/// L'encodeur des vecteurs et la révision de son modèle, une fois chargé.
pub(crate) type Encodeur = Arc<OnceLock<(EncodeurPartage, String)>>;

pub struct Espace {
    pub pool: SqlitePool,
    pub vault: Vault,
    /// Une écriture (ou un balayage) à la fois : le vault et l'index restent
    /// d'accord.
    pub(super) verrou: Mutex<()>,
    locataire: Locataire,
    /// Le même encodeur pour tous les espaces (un seul exemplaire des poids) ;
    /// les vecteurs de chacun restent dans son index.
    encodeur: Encodeur,
    /// `None` pour `principal`.
    pub(super) quotas: Option<Quotas>,
}

impl Espace {
    pub(super) fn principal(pool: SqlitePool, vault: Vault, encodeur: Encodeur) -> Arc<Espace> {
        Arc::new(Espace {
            pool,
            vault,
            verrou: Mutex::new(()),
            locataire: Locataire::valider(Locataire::PRINCIPAL).expect("principal est valide"),
            encodeur,
            quotas: None,
        })
    }

    pub fn est_principal(&self) -> bool {
        self.locataire.as_str() == Locataire::PRINCIPAL
    }

    pub(super) fn encodeur(&self) -> Option<&(EncodeurPartage, String)> {
        self.encodeur.get()
    }

    /// Ouvre l'espace d'un locataire dont le dossier existe déjà.
    async fn ouvrir(
        locataire: Locataire,
        racine: &Path,
        quotas: Quotas,
        encodeur: Encodeur,
    ) -> anyhow::Result<Arc<Espace>> {
        let (vault, _) = locataire.chemins(racine).expect("pas principal");
        let index = locataire.index(racine).expect("pas principal");
        // L'index existe dès la création : s'il manque, le dossier est en cours
        // de suppression, et l'ouvrir le recréerait. (Une suppression pile
        // entre ce test et la fin de l'ouverture peut encore laisser un dossier
        // vide : `locataire liste` le montre, `supprimer` l'enlève.)
        if !tokio::fs::try_exists(&index).await? {
            anyhow::bail!("{REFUS_LOCATAIRE}");
        }
        let pool = index::ouvrir(&format!("sqlite://{}", index.display())).await?;
        let vault = Vault::new(&vault);
        vault.preparer().await?;
        Ok(Arc::new(Espace {
            pool,
            vault,
            verrou: Mutex::new(()),
            locataire,
            encodeur,
            quotas: Some(quotas),
        }))
    }
}

/// Les espaces ouverts des locataires autres que `principal`.
pub(super) type Ouverts = Mutex<HashMap<String, Arc<Espace>>>;

fn refus() -> Response {
    http_error(StatusCode::FORBIDDEN, REFUS_LOCATAIRE)
}

impl Service {
    /// L'espace où ce jeton agit : le seul point d'accès aux notes. Un
    /// locataire inconnu (pas de dossier) : 403, rien n'est créé.
    #[allow(clippy::result_large_err)]
    pub async fn espace(&self, jeton: &Jeton) -> Result<Arc<Espace>, Response> {
        let l = &jeton.locataire;
        if l.base(&self.config.racine).is_none() {
            return Ok(self.principal.clone());
        }
        match self.ouvrir_espace(l).await {
            Ok(Some(e)) => Ok(e),
            Ok(None) => Err(refus()),
            Err(error) => {
                tracing::error!(locataire = l.as_str(), "ouverture de l'espace : {error:#}");
                Err(http_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "erreur interne",
                ))
            }
        }
    }

    /// L'espace d'un locataire autre que `principal`, ouvert au besoin ;
    /// `None` si son dossier n'existe pas (rien n'est créé). Le seul chemin
    /// d'ouverture, pour les requêtes comme pour la tâche des vecteurs.
    pub async fn ouvrir_espace(&self, l: &Locataire) -> anyhow::Result<Option<Arc<Espace>>> {
        let Some(base) = l.base(&self.config.racine) else {
            anyhow::bail!("{REFUS_LOCATAIRE}");
        };
        let mut ouverts = self.ouverts.lock().await;
        // Dossier supprimé (par `dashu memoire locataire supprimer`, dans un
        // autre processus) : l'espace ouvert n'existe plus.
        if !std::fs::symlink_metadata(&base).is_ok_and(|m| m.is_dir()) {
            ouverts.remove(l.as_str());
            return Ok(None);
        }
        if let Some(e) = ouverts.get(l.as_str()) {
            return Ok(Some(e.clone()));
        }
        let e = Espace::ouvrir(
            l.clone(),
            &self.config.racine,
            self.config.quotas,
            self.encodeur.clone(),
        )
        .await?;
        ouverts.insert(l.as_str().to_string(), e.clone());
        Ok(Some(e))
    }

    /// `DELETE /api/locataire` : retire l'espace de la table, attend
    /// l'écriture en cours, ferme le pool, puis supprime le dossier entier.
    /// Idempotent ; refuse `principal`. `ouverts` reste pris jusqu'au bout :
    /// personne ne rouvre l'espace pendant la suppression.
    pub async fn supprimer_locataire(&self, l: &Locataire) -> anyhow::Result<bool> {
        let Some(base) = l.base(&self.config.racine) else {
            anyhow::bail!("{REFUS_LOCATAIRE}");
        };
        let mut ouverts = self.ouverts.lock().await;
        let ouvert = ouverts.remove(l.as_str());
        let _garde = match &ouvert {
            Some(e) => Some(e.verrou.lock().await),
            None => None,
        };
        if let Some(e) = &ouvert {
            e.pool.close().await;
        }
        supprimer_dossier(&base).await
    }

    /// Compte un appel du locataire de ce jeton (après `espace`, qui a vérifié
    /// qu'il existe) : `Err(secondes à attendre)` au-delà des limites.
    /// `principal` n'est jamais limité.
    pub fn limiter(&self, jeton: &Jeton, classe: Classe) -> Result<(), i64> {
        let l = jeton.locataire.as_str();
        if l == Locataire::PRINCIPAL {
            return Ok(());
        }
        self.limiteur.verifier(l, classe, crate::time::now())
    }

    /// L'espace d'une route REST de lecture, un appel de lecture compté :
    /// 429 avec `Retry-After` au-delà des limites.
    #[allow(clippy::result_large_err)]
    pub async fn espace_lecture(&self, jeton: &Jeton) -> Result<Arc<Espace>, Response> {
        let e = self.espace(jeton).await?;
        self.limiter(jeton, Classe::Lecture).map_err(|secondes| {
            let mut r = http_error(
                StatusCode::TOO_MANY_REQUESTS,
                &message_trop_d_appels(secondes),
            );
            if let Ok(v) = secondes.to_string().parse() {
                r.headers_mut().insert(axum::http::header::RETRY_AFTER, v);
            }
            r
        })?;
        Ok(e)
    }

    /// L'espace de `principal`, pour une route qui ne sert que lui (runs,
    /// quota, usage, historique, contexte d'épinglage) : 404 pour tout autre
    /// locataire, comme si la route n'existait pas.
    #[allow(clippy::result_large_err)]
    pub fn reserve(&self, jeton: &Jeton) -> Result<&Arc<Espace>, Response> {
        if jeton.locataire.as_str() == Locataire::PRINCIPAL {
            Ok(&self.principal)
        } else {
            Err(http_error(StatusCode::NOT_FOUND, "route inconnue"))
        }
    }
}

/// `dashu memoire locataire creer` : tire un identifiant, crée ses dossiers
/// et son index.
pub async fn creer_locataire(racine: &Path) -> anyhow::Result<Locataire> {
    tokio::fs::create_dir_all(racine.join("comptes")).await?;
    loop {
        let l = Locataire::nouveau();
        let base = l.base(racine).expect("pas principal");
        // `create_dir` échoue si l'identifiant existe déjà : on en tire un autre.
        match tokio::fs::create_dir(&base).await {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
        preparer_locataire(racine, &l).await?;
        return Ok(l);
    }
}

/// Crée les dossiers et l'index d'un locataire, sans rien changer s'ils
/// existent déjà. Rend `true` si le locataire vient d'être créé. Refuse
/// `principal`.
pub async fn preparer_locataire(racine: &Path, l: &Locataire) -> anyhow::Result<bool> {
    let (Some((vault, runs)), Some(index)) = (l.chemins(racine), l.index(racine)) else {
        anyhow::bail!("{REFUS_LOCATAIRE}");
    };
    let neuf = !tokio::fs::try_exists(&index).await?;
    tokio::fs::create_dir_all(&vault).await?;
    tokio::fs::create_dir_all(&runs).await?;
    index::ouvrir(&format!("sqlite://{}", index.display()))
        .await?
        .close()
        .await;
    Ok(neuf)
}

/// Supprime le dossier d'un locataire (`comptes/<id>`), et rien d'autre.
/// `true` s'il existait ; absent : `false`, sans erreur. Un lien symbolique est
/// enlevé lui-même, jamais suivi.
pub async fn supprimer_dossier(base: &Path) -> anyhow::Result<bool> {
    match tokio::fs::symlink_metadata(base).await {
        Ok(m) if m.is_dir() => tokio::fs::remove_dir_all(base).await?,
        Ok(_) => tokio::fs::remove_file(base).await?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    }
    Ok(true)
}

/// `dashu memoire locataire supprimer <id>` (service arrêté ou non : le
/// service voit le dossier disparaître). Refuse `principal`.
pub async fn supprimer_locataire(racine: &Path, l: &Locataire) -> anyhow::Result<bool> {
    let Some(base) = l.base(racine) else {
        anyhow::bail!("{REFUS_LOCATAIRE}");
    };
    supprimer_dossier(&base).await
}

/// `dashu memoire locataire liste` : les dossiers de `comptes/` dont le nom
/// est un identifiant valide, triés.
pub fn lister_locataires(racine: &Path) -> anyhow::Result<Vec<Locataire>> {
    let dossier: PathBuf = racine.join("comptes");
    let mut ids = Vec::new();
    match std::fs::read_dir(&dossier) {
        Ok(entrees) => {
            for e in entrees {
                let e = e?;
                if e.file_type()?.is_dir()
                    && let Some(l) = e
                        .file_name()
                        .to_str()
                        .and_then(|n| Locataire::valider(n).ok())
                    && l.as_str() != Locataire::PRINCIPAL
                {
                    ids.push(l);
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    ids.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    Ok(ids)
}
