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
    /// raccourci : vecteurs pour principal seulement, tour de rôle à faire
    /// (SPEC, étape 4) ; les autres locataires cherchent par les mots.
    encodeur: Option<Encodeur>,
}

impl Espace {
    pub(super) fn principal(pool: SqlitePool, vault: Vault, encodeur: Encodeur) -> Arc<Espace> {
        Arc::new(Espace {
            pool,
            vault,
            verrou: Mutex::new(()),
            locataire: Locataire::valider(Locataire::PRINCIPAL).expect("principal est valide"),
            encodeur: Some(encodeur),
        })
    }

    pub fn est_principal(&self) -> bool {
        self.locataire.as_str() == Locataire::PRINCIPAL
    }

    pub(super) fn encodeur(&self) -> Option<&(EncodeurPartage, String)> {
        self.encodeur.as_ref()?.get()
    }

    /// Ouvre l'espace d'un locataire dont le dossier existe déjà.
    async fn ouvrir(locataire: Locataire, racine: &Path) -> anyhow::Result<Arc<Espace>> {
        let (vault, _) = locataire.chemins(racine).expect("pas principal");
        let index = locataire.index(racine).expect("pas principal");
        let pool = index::ouvrir(&format!("sqlite://{}", index.display())).await?;
        let vault = Vault::new(&vault);
        vault.preparer().await?;
        Ok(Arc::new(Espace {
            pool,
            vault,
            verrou: Mutex::new(()),
            locataire,
            encodeur: None,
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
        let Some(base) = l.base(&self.config.racine) else {
            return Ok(self.principal.clone());
        };
        let mut ouverts = self.ouverts.lock().await;
        // Dossier supprimé (par `dashu memoire locataire supprimer`, dans un
        // autre processus) : l'espace ouvert n'existe plus.
        if !std::fs::symlink_metadata(&base).is_ok_and(|m| m.is_dir()) {
            ouverts.remove(l.as_str());
            return Err(refus());
        }
        if let Some(e) = ouverts.get(l.as_str()) {
            return Ok(e.clone());
        }
        let e = Espace::ouvrir(l.clone(), &self.config.racine)
            .await
            .map_err(|error| {
                tracing::error!(locataire = l.as_str(), "ouverture de l'espace : {error:#}");
                http_error(StatusCode::INTERNAL_SERVER_ERROR, "erreur interne")
            })?;
        ouverts.insert(l.as_str().to_string(), e.clone());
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
        let (vault, runs) = l.chemins(racine).expect("pas principal");
        tokio::fs::create_dir(&vault).await?;
        tokio::fs::create_dir(&runs).await?;
        let index = l.index(racine).expect("pas principal");
        index::ouvrir(&format!("sqlite://{}", index.display()))
            .await?
            .close()
            .await;
        return Ok(l);
    }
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
