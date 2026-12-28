//! Le seul endroit qui décide qui lit un fichier, et le seul qui sait où est
//! son contenu sur le disque.
//!
//! [`Contenu`] ne se fabrique qu'ici (champ privé, jamais décodé d'une requête
//! ailleurs) : ouvrir un fichier sans passer par une des portes de ce module ne
//! compile pas. Les portes :
//! * [`voir`] : pour un compte, la règle complète. C'est la porte normale ;
//! * [`par_message`] : un accès donné dans un message, en lecture seulement ;
//! * [`par_lien`] : un lien de partage, sans compte ;
//! * [`pour_export`] : l'export d'un compte, tous ses fichiers en une requête ;
//! * [`pour_vignette`] : le service de conversion, à l'arrivée d'un fichier ;
//! * [`Contenu::nouveau`] : un fichier qui arrive, rien à lire encore ;
//! * [`remove_stored`] : purge, corbeille, suppression de compte : efface sans
//!   rien ouvrir.
//!
//! La sauvegarde copie le dossier entier hors de dashu (`deploy/`).

use std::path::PathBuf;

use sqlx::{SqliteExecutor, SqlitePool};

use crate::AppState;
use crate::config::FilesConfig;
use crate::messagerie::partage;
use crate::verrou::Element;
use crate::web::{self, AppResult};

/// La règle, en SQL : rangé dans un espace que le compte voit, ou le sien dans
/// Temporaire. `?1` est le compte ; à écrire dans une requête où `expires_at`,
/// `space_id` et `user_id` sont ceux de `files`. Pour une écriture qui doit
/// tenir le contrôle et l'usage ensemble, et pour une liste ; sinon [`voir`].
macro_rules! fichier_visible {
    () => {
        "((expires_at IS NULL AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1))
           OR (expires_at IS NOT NULL AND user_id = ?1))"
    };
}
pub(crate) use fichier_visible;

/// Le contenu d'un fichier sur le disque, une fois l'accès décidé.
pub(crate) struct Contenu(String);

impl Contenu {
    /// Clé neuve, tirée au hasard : il n'y a encore rien à lire.
    pub(crate) fn nouveau() -> Self {
        Self(web::csrf::random_token())
    }

    /// La clé, pour l'enregistrer ou l'effacer (elle n'ouvre rien seule).
    pub(crate) fn cle(&self) -> &str {
        &self.0
    }

    /// Emplacement du contenu : `<dossier>/<ab>/<abcdef…>`.
    pub(crate) fn chemin(&self, files: &FilesConfig) -> PathBuf {
        files.dir.join(&self.0[..2]).join(&self.0)
    }

    /// La vignette, à côté du contenu : `<clé>.thumb.jpg`.
    pub(crate) fn vignette(&self, files: &FilesConfig) -> PathBuf {
        self.chemin(files).with_extension("thumb.jpg")
    }

    /// Le grand aperçu, à côté du contenu : `<clé>.preview.jpg`.
    pub(crate) fn apercu(&self, files: &FilesConfig) -> PathBuf {
        self.chemin(files).with_extension("preview.jpg")
    }
}

/// Un fichier que le compte a le droit de voir (voir [`voir`]).
pub(crate) struct Fichier {
    pub(crate) space_id: i64,
    pub(crate) folder_id: Option<i64>,
    pub(crate) name: String,
    pub(crate) mime: String,
    pub(crate) size: i64,
    pub(crate) created_at: i64,
    pub(crate) updated_at: i64,
    pub(crate) thumb: i64,
    pub(crate) preview: i64,
    /// Échéance d'un fichier de Temporaire ; `None` pour un fichier rangé.
    pub(crate) expires_at: Option<i64>,
    pub(crate) from_link: bool,
    pub(crate) contenu: Contenu,
}

/// La ligne lue par [`voir`]. Privée : un `FromRow` sur [`Fichier`] laisserait
/// n'importe quelle requête en fabriquer un.
#[derive(sqlx::FromRow)]
struct Ligne {
    space_id: i64,
    folder_id: Option<i64>,
    name: String,
    mime: String,
    size: i64,
    created_at: i64,
    updated_at: i64,
    thumb: i64,
    preview: i64,
    expires_at: Option<i64>,
    from_link: bool,
    storage_key: String,
}

/// Le fichier `id`, si `compte` le voit ; `None` sinon, qu'il existe ou non
/// (l'appelant répond 404, jamais 403).
pub(crate) async fn voir(
    db: impl SqliteExecutor<'_>,
    compte: i64,
    id: i64,
) -> sqlx::Result<Option<Fichier>> {
    let ligne = sqlx::query_as::<sqlx::Sqlite, Ligne>(concat!(
        "SELECT space_id, folder_id, name, mime, size, created_at, updated_at, thumb, preview,
                expires_at, from_link, storage_key
           FROM files WHERE id = ?2 AND ",
        fichier_visible!()
    ))
    .bind(compte)
    .bind(id)
    .fetch_optional(db)
    .await?;
    Ok(ligne.map(|l| Fichier {
        space_id: l.space_id,
        folder_id: l.folder_id,
        name: l.name,
        mime: l.mime,
        size: l.size,
        created_at: l.created_at,
        updated_at: l.updated_at,
        thumb: l.thumb,
        preview: l.preview,
        expires_at: l.expires_at,
        from_link: l.from_link,
        contenu: Contenu(l.storage_key),
    }))
}

/// Un fichier atteint par un message : ni son espace, ni son dossier.
pub(crate) struct Donne {
    pub(crate) name: String,
    pub(crate) mime: String,
    pub(crate) size: i64,
    /// Sa vignette est prête.
    pub(crate) thumb: bool,
    pub(crate) contenu: Contenu,
}

/// Porte des accès donnés dans Messages : la règle est [`partage::regle`]. Pour
/// les cartes et `/messages/acces/…`, jamais à la place de [`voir`].
pub(crate) async fn par_message(
    state: &AppState,
    lecteur: i64,
    id: i64,
) -> AppResult<Option<Donne>> {
    let Some(regle) = partage::regle(state, lecteur, Element::Fichier(id)).await? else {
        return Ok(None);
    };
    let ligne: Option<(String, String, i64, i64, String)> = sqlx::query_as(&format!(
        "SELECT e.name, e.mime, e.size, e.thumb, e.storage_key FROM files e WHERE e.id = ?2 AND {regle}"
    ))
    .bind(lecteur)
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    Ok(ligne.map(|(name, mime, size, thumb, cle)| Donne {
        name,
        mime,
        size,
        thumb: thumb == 1,
        contenu: Contenu(cle),
    }))
}

/// Un fichier atteint par un lien de partage valable.
pub(crate) struct Partage {
    pub(crate) name: String,
    pub(crate) size: i64,
    /// Échéance du lien.
    pub(crate) expires_at: i64,
    pub(crate) contenu: Contenu,
}

/// Porte des liens de partage : le visiteur n'a pas de compte, son jeton (dont
/// voici l'empreinte) en tient lieu. Lien ni expiré ni révoqué, créateur non
/// suspendu, fichier toujours là et rangé.
pub(crate) async fn par_lien(
    db: &SqlitePool,
    token_hash: &str,
    now: i64,
) -> sqlx::Result<Option<Partage>> {
    let suspendu: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM share_links l JOIN users u ON u.id = l.user_id
                         WHERE l.token_hash = ? AND u.suspended_at IS NOT NULL)",
    )
    .bind(token_hash)
    .fetch_one(db)
    .await?;
    if suspendu {
        return Ok(None);
    }
    // Le créateur du lien doit encore avoir accès à l'espace du fichier : un
    // fichier sorti d'un espace partagé vers l'espace privé d'un autre membre,
    // ou un membre parti, ne laisse pas de lien ouvert derrière lui.
    Ok(sqlx::query!(
        r#"SELECT f.name, f.size, f.storage_key, l.expires_at
           FROM share_links l JOIN files f ON f.id = l.file_id
           WHERE l.token_hash = ? AND l.revoked_at IS NULL AND l.expires_at > ? AND f.expires_at IS NULL
             AND f.space_id IN (SELECT space_id FROM space_access WHERE user_id = l.user_id)"#,
        token_hash,
        now
    )
    .fetch_optional(db)
    .await?
    .map(|row| Partage {
        name: row.name,
        size: row.size,
        expires_at: row.expires_at,
        contenu: Contenu(row.storage_key),
    }))
}

/// Un fichier à mettre dans l'export d'un compte.
pub(crate) struct AExporter {
    pub(crate) space_id: i64,
    pub(crate) folder_id: Option<i64>,
    pub(crate) name: String,
    pub(crate) updated_at: i64,
    pub(crate) contenu: Contenu,
}

/// Porte de l'export : les fichiers rangés dans les espaces dont le compte est
/// propriétaire (plus étroit que [`voir`]), en une requête et non une par fichier.
pub(crate) async fn pour_export(db: &SqlitePool, user: i64) -> sqlx::Result<Vec<AExporter>> {
    Ok(sqlx::query!(
        r#"SELECT f.space_id, f.folder_id, f.name, f.storage_key, f.updated_at
               FROM files f JOIN spaces s ON s.id = f.space_id
               WHERE s.user_id = ? AND s.trash_of IS NULL AND s.deleted_at IS NULL
                 AND f.deleted_at IS NULL AND f.expires_at IS NULL
               ORDER BY f.id"#,
        user
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|row| AExporter {
        space_id: row.space_id,
        folder_id: row.folder_id,
        name: row.name,
        updated_at: row.updated_at,
        contenu: Contenu(row.storage_key),
    })
    .collect())
}

/// Un fichier dont on fabrique la vignette.
pub(crate) struct PourVignette {
    pub(crate) user_id: i64,
    pub(crate) space_id: i64,
    pub(crate) name: String,
    pub(crate) mime: String,
    pub(crate) size: i64,
    pub(crate) contenu: Contenu,
}

/// Porte des vignettes : aucun compte ne la demande (arrivée d'un fichier,
/// rattrapage au démarrage), et l'image se range à côté du fichier, où
/// [`voir`] la garde. Ne rien rendre à quelqu'un depuis cette porte.
pub(crate) async fn pour_vignette(
    db: &SqlitePool,
    file_id: i64,
) -> sqlx::Result<Option<PourVignette>> {
    Ok(sqlx::query!(
        "SELECT user_id, space_id, name, mime, size, storage_key FROM files WHERE id = ?",
        file_id
    )
    .fetch_optional(db)
    .await?
    .map(|row| PourVignette {
        user_id: row.user_id,
        space_id: row.space_id,
        name: row.name,
        mime: row.mime,
        size: row.size,
        contenu: Contenu(row.storage_key),
    }))
}

/// Efface du disque le contenu d'un fichier, sa vignette et son grand aperçu.
/// À appeler une fois la ligne de `files` supprimée : la clé vient de cette
/// suppression, et rien n'est ouvert.
pub(crate) async fn remove_stored(config: &FilesConfig, key: &str) {
    let contenu = Contenu(key.to_owned());
    for path in [
        contenu.vignette(config),
        contenu.apercu(config),
        contenu.chemin(config),
    ] {
        if let Err(error) = tokio::fs::remove_file(&path).await
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "suppression d'un fichier du disque");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chemin_de_stockage() {
        let files = FilesConfig {
            dir: "/srv/f".into(),
            max_upload_bytes: 0,
            default_quota_bytes: 0,
        };
        let contenu = Contenu("abcdef0123".into());
        assert_eq!(
            contenu.chemin(&files),
            PathBuf::from("/srv/f/ab/abcdef0123")
        );
        assert_eq!(
            contenu.vignette(&files),
            PathBuf::from("/srv/f/ab/abcdef0123.thumb.jpg")
        );
        assert_eq!(
            contenu.apercu(&files),
            PathBuf::from("/srv/f/ab/abcdef0123.preview.jpg")
        );
    }
}
