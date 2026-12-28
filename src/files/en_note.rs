//! « Modifier comme une note » : un fichier Markdown devient une vraie note,
//! dans le même espace et le même dossier ; l'original va à la corbeille.
//! Une seule fonction, [`en_note`], pour le site, `/api/v1` et l'app.

use sqlx::{SqliteConnection, SqlitePool};

use super::{Fichier, voir};
use crate::AppState;
use crate::notes::{self, cle};
use crate::time;
use crate::trash::{self, Who};
use crate::verrou::{self, Element, Sorte};
use crate::web::AppError;

/// Pourquoi la demande est refusée (rien n'a changé).
pub(crate) enum Echec {
    NotFound,
    /// 400 : pas du Markdown, pas du UTF-8.
    Mauvais(String),
    /// 413 : plus grand qu'une note.
    Gros(String),
    /// 409 : fichier de Temporaire, ou encore utilisé ailleurs.
    Conflit(String),
    /// 409 : un lien de partage est actif, la conversion le couperait.
    Partage,
    /// Le fichier est en lecture seule pour ce compte.
    Protege(String),
    Interne(anyhow::Error),
}

const PARTAGE: &str =
    "Un lien de partage est actif : révoque-le d'abord (Partager), il serait coupé.";

impl<E: Into<anyhow::Error>> From<E> for Echec {
    fn from(error: E) -> Self {
        Self::Interne(error.into())
    }
}

pub(super) const A_UN_AUTRE: &str = "Il est à un autre membre\u{a0}: seul l'auteur ou le créateur du groupe peut en faire une note, l'original va à la corbeille.";

/// L'original part à la corbeille : il faut le droit de le supprimer.
async fn retirable(db: impl sqlx::SqliteExecutor<'_>, user: i64, id: i64) -> Result<(), Echec> {
    match verrou::retirer(db, user, Sorte::Fichier, id, None).await {
        Err(AppError::Protege(_)) => Err(Echec::Protege(A_UN_AUTRE.into())),
        autre => autre.map_err(refus),
    }
}

/// Le refus de [`verrou::verifier`].
fn refus(error: AppError) -> Echec {
    match error {
        AppError::Protege(m) => Echec::Protege(m),
        AppError::Internal(e) => Echec::Interne(e),
        _ => Echec::NotFound,
    }
}

impl From<Echec> for AppError {
    fn from(echec: Echec) -> Self {
        match echec {
            Echec::NotFound => Self::NotFound,
            Echec::Mauvais(m) | Echec::Conflit(m) => Self::BadRequest(m),
            Echec::Partage => Self::BadRequest(PARTAGE.into()),
            Echec::Gros(m) => Self::TooLarge(m),
            Echec::Protege(m) => Self::Protege(m),
            Echec::Interne(e) => Self::Internal(e),
        }
    }
}

impl From<Echec> for crate::api::ApiError {
    fn from(echec: Echec) -> Self {
        match echec {
            Echec::Conflit(m) => Self::new(axum::http::StatusCode::CONFLICT, m),
            Echec::Partage => Self::new(axum::http::StatusCode::CONFLICT, PARTAGE),
            autre => AppError::from(autre).into(),
        }
    }
}

/// La note obtenue, et si la demande était un rejeu.
pub(crate) struct Fait {
    pub note: i64,
    pub deja_fait: bool,
    /// Jours de garde de l'original dans la corbeille.
    pub jours: i64,
}

/// Le nom sans `.md` ni `.markdown` (insensible à la casse), `None` si ce n'est pas l'un des deux.
pub(super) fn titre_du_nom(name: &str) -> Option<&str> {
    let (stem, ext) = name.rsplit_once('.')?;
    matches!(ext.to_ascii_lowercase().as_str(), "md" | "markdown").then_some(stem)
}

/// Texte d'un fichier Markdown : UTF-8 (BOM accepté), fins de ligne `\n`.
fn lire_texte(bytes: Vec<u8>) -> Result<String, Echec> {
    let text = String::from_utf8(bytes).map_err(|_| {
        Echec::Mauvais(
            "Ce fichier n'est pas du texte UTF-8 : il ne peut pas devenir une note.".into(),
        )
    })?;
    let text = notes::normalize_newlines(text.trim_start_matches('\u{feff}'));
    if text.chars().count() > crate::api::BODY_MAX_CHARS {
        return Err(trop_gros());
    }
    Ok(text)
}

fn trop_gros() -> Echec {
    Echec::Gros(format!(
        "Ce fichier est trop long pour une note ({} caractères au plus).",
        crate::api::BODY_MAX_CHARS
    ))
}

/// Rejeu : la note déjà tirée de ce fichier (maintenant à la corbeille), si
/// `user` y a accès.
pub(super) async fn deja(db: &SqlitePool, user: i64, id: i64) -> Result<Option<Fait>, Echec> {
    let note: Option<(i64, i64)> = sqlx::query_as(
        "SELECT id, space_id FROM notes WHERE source_file_id = ?
           AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)
         ORDER BY id LIMIT 1",
    )
    .bind(id)
    .bind(user)
    .fetch_optional(db)
    .await?;
    let Some((note, space)) = note else {
        return Ok(None);
    };
    Ok(Some(Fait {
        note,
        deja_fait: true,
        jours: trash::days_of_space(db, space).await?,
    }))
}

/// Ce qui pointe encore vers le fichier et casserait s'il partait à la
/// corbeille, dans les tables. Appelée deux
/// fois : avant de lire le fichier, puis dans la transaction (un lien de
/// partage créé entre-temps ne passe pas).
async fn lies(conn: &mut SqliteConnection, id: i64, now: i64) -> Result<(), Echec> {
    let compte = |sql: &'static str| sqlx::query_scalar::<sqlx::Sqlite, i64>(sql).bind(id);
    if compte(
        "SELECT count(*) FROM share_links WHERE file_id = ? AND revoked_at IS NULL AND expires_at > ?",
    )
    .bind(now)
    .fetch_one(&mut *conn)
    .await?
        > 0
    {
        return Err(Echec::Partage);
    }
    if compte("SELECT count(*) FROM cand_fichiers WHERE file_id = ?")
        .fetch_one(&mut *conn)
        .await?
        > 0
    {
        return Err(Echec::Conflit(
            "Ce fichier est joint à une candidature : retire-le de la candidature d'abord.".into(),
        ));
    }
    let modele = format!("fichier:{id}");
    let modeles = sqlx::query_scalar::<sqlx::Sqlite, i64>(
        "SELECT (SELECT count(*) FROM onelife_settings WHERE default_template = ?1)
              + (SELECT count(*) FROM onelife_audits WHERE template = ?1)",
    )
    .bind(&modele)
    .fetch_one(&mut *conn)
    .await?;
    if modeles > 0 {
        return Err(Echec::Conflit(
            "Ce fichier sert de modèle ONELIFE : choisis un autre modèle d'abord.".into(),
        ));
    }
    Ok(())
}

/// Tout ce qui s'oppose à la conversion, avant d'écrire. Les messages de la
/// messagerie ne comptent pas : ils sont privés (on ne dirait jamais à
/// quelqu'un qu'une conversation où il n'est pas cite ce fichier), et un
/// `/files/<id>` écrit dans un message n'est qu'un texte.
async fn utilise(db: &SqlitePool, id: i64, space: i64, now: i64) -> Result<(), Echec> {
    lies(&mut *db.acquire().await?, id, now).await?;
    // Une note de l'espace qui le cite (image collée, lien) : ses textes sont
    // chiffrés, on les lit un par un. raccourci : lecture de toutes les notes
    // de l'espace, à revoir si un espace dépasse quelques milliers de notes.
    let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM notes WHERE space_id = ?")
        .bind(space)
        .fetch_all(db)
        .await?;
    let mut lecteur = cle::Lecteur::ouvrir(db).await?;
    for note in ids {
        if let Some((_, body)) = lecteur.lire(note).await?
            && notes::attachments(&body).contains(&id)
        {
            return Err(Echec::Conflit(
                "Une note cite ce fichier : le lien casserait. Retire le lien de la note d'abord."
                    .into(),
            ));
        }
    }
    Ok(())
}

/// Le titre et le texte de la note que donnerait ce fichier, ou ce qui s'oppose
/// à la conversion. N'écrit rien : la page du fichier s'en sert aussi.
pub(super) async fn verifier(
    state: &AppState,
    id: i64,
    fichier: &Fichier,
) -> Result<(String, String), Echec> {
    let files = state.config.files.as_ref().ok_or(Echec::NotFound)?;
    if fichier.expires_at.is_some() {
        return Err(Echec::Conflit(
            "Garde d'abord ce fichier dans un dossier (Ranger), puis modifie-le comme une note."
                .into(),
        ));
    }
    let title = titre_du_nom(&fichier.name).filter(|_| fichier.mime == "text/markdown");
    let Some(title) = title else {
        return Err(Echec::Mauvais(
            "Seul un fichier Markdown (.md) peut devenir une note.".into(),
        ));
    };
    // 4 octets au plus par caractère, plus le BOM.
    if fichier.size > 4 * crate::api::BODY_MAX_CHARS as i64 + 3 {
        return Err(trop_gros());
    }
    let body = lire_texte(tokio::fs::read(fichier.contenu.chemin(files)).await?)?;
    let title: String = title.trim().chars().take(notes::TITLE_MAX_CHARS).collect();
    utilise(&state.db, id, fichier.space_id, time::now()).await?;
    Ok((title, body))
}

/// Transforme le fichier `id` en note, ou rend la note déjà faite (rejeu).
pub(crate) async fn en_note(state: &AppState, who: Who<'_>, id: i64) -> Result<Fait, Echec> {
    let db = &state.db;
    match convertir(state, who, id).await {
        // Fichier parti, avant ou pendant (une autre demande) : la note de cette autre demande.
        Err(echec) if voir(db, who.user, id).await?.is_none() => {
            deja(db, who.user, id).await?.ok_or(echec)
        }
        fait => fait,
    }
}

/// Tout ou rien : une transaction.
async fn convertir(state: &AppState, who: Who<'_>, id: i64) -> Result<Fait, Echec> {
    let db = &state.db;
    let fichier = voir(db, who.user, id).await?.ok_or(Echec::NotFound)?;
    let space = fichier.space_id;
    verrou::verifier(db, who.user, Element::Fichier(id))
        .await
        .map_err(refus)?;
    let (title, body) = verifier(state, id, &fichier).await?;

    // La note d'abord : cette première écriture prend le verrou, la suite se
    // voit seule. Si le fichier est parti entre-temps, rien n'est écrit. Un fichier
    // en lecture seule donne une note en lecture seule, toujours à son auteur.
    let now = time::now();
    let mut tx = db.begin().await?;
    let note = sqlx::query(
        "INSERT INTO notes (user_id, space_id, folder_id, created_at, updated_at, source_file_id, lecture_seule)
         SELECT CASE WHEN lecture_seule = 1 THEN user_id ELSE ? END, ?, ?, ?, ?, id, lecture_seule
           FROM files WHERE id = ?",
    )
    .bind(who.user)
    .bind(space)
    .bind(fichier.folder_id)
    .bind(now)
    .bind(now)
    .bind(id)
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    voir(&mut *tx, who.user, id)
        .await?
        .filter(|f| f.space_id == space && f.expires_at.is_none())
        .ok_or(Echec::NotFound)?;
    // Recomptés dans le verrou : un lien de partage ou une candidature créés
    // depuis la première vérification arrêtent tout (la transaction s'annule).
    verrou::verifier(&mut *tx, who.user, Element::Fichier(id))
        .await
        .map_err(refus)?;
    retirable(&mut *tx, who.user, id).await?;
    lies(&mut tx, id, now).await?;
    cle::ecrire(&mut tx, note, &title, &body).await?;
    trash::file_in(&mut tx, who, id, space).await?;
    tx.commit().await?;
    tracing::info!("fichier Markdown devenu note");
    Ok(Fait {
        note,
        deja_fait: false,
        jours: trash::days_of_space(db, space).await?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_nom_perd_son_extension_markdown() {
        assert_eq!(titre_du_nom("Cours.md"), Some("Cours"));
        assert_eq!(titre_du_nom("a.b.MARKDOWN"), Some("a.b"));
        assert_eq!(titre_du_nom("notes.txt"), None);
        assert_eq!(titre_du_nom("md"), None);
    }

    #[test]
    fn le_texte_perd_son_bom_et_ses_retours_windows() {
        let texte = lire_texte("\u{feff}a\r\nb".as_bytes().to_vec())
            .ok()
            .unwrap();
        assert_eq!(texte, "a\nb");
    }

    #[test]
    fn un_fichier_qui_n_est_pas_utf8_ou_trop_long_est_refuse() {
        assert!(matches!(
            lire_texte(vec![0xff, 0xfe, b'a']),
            Err(Echec::Mauvais(_))
        ));
        let limite = "é".repeat(crate::api::BODY_MAX_CHARS);
        assert!(lire_texte(limite.into_bytes()).is_ok());
        let trop = "é".repeat(crate::api::BODY_MAX_CHARS + 1);
        assert!(matches!(lire_texte(trop.into_bytes()), Err(Echec::Gros(_))));
    }
}
