//! Historique d'une note (SPEC, « Historique d'une note ») : retrouver et
//! remettre une version d'avant.
//!
//! Une version est le titre et le texte tels qu'ils étaient juste avant une
//! écriture, chiffrés comme dans `notes`. [`garder`] la range, dans la même
//! transaction que l'écriture :
//!
//! * toujours, avant une écriture de Claude, de l'API ou d'une remise ;
//! * au plus une fois toutes les dix minutes quand une personne écrit.
//!
//! Qui lit la note lit ses versions, sauf celles remplacées avant son arrivée
//! dans l'espace. Une note qui change d'espace perd les siennes (déclencheur de
//! la migration 0092).

use askama::Template;
use axum::extract::{Path, State};
use axum::response::Response;
use sqlx::{SqliteConnection, SqlitePool};

use super::{cle, markdown, nom_de};
use crate::AppState;
use crate::api::{self, ApiUser, NoteChanges};
use crate::auth::session::{Ctx, Shell};
use crate::time;
use crate::trash::VIA_SITE;
use crate::verrou::{self, Element};
use crate::web::{self, AppError, AppResult, see_other};

/// Versions gardées par note.
pub const VERSIONS: i64 = 30;
/// Jours de garde.
pub const JOURS: i64 = 30;
/// Octets de versions au plus dans un espace. Hors de la place de son propriétaire.
/// Compté par espace : un membre ne chasse jamais l'historique d'un autre espace.
const PAR_ESPACE: i64 = 20_000_000;
/// Octets de versions au plus dans tous les espaces d'un compte, archivés et
/// corbeilles compris : huit espaces pleins. Seul l'espace où l'on écrit se vide.
const PAR_COMPTE: i64 = 8 * PAR_ESPACE;
/// Une personne qui écrit laisse au plus une version par séance de dix minutes.
const SEANCE: i64 = 600;

/// Garde le texte rangé de la note `note`, que l'appelant va remplacer.
/// `via` : `None` pour une personne qui écrit, sinon qui écrit à sa place.
///
/// Au-delà des limites, partent d'abord les textes que Claude a lui-même écrits
/// moins de dix minutes avant de les remplacer : une rafale ne chasse pas la
/// version d'avant sa première écriture, ni ce qu'une personne a écrit au milieu.
/// Puis les plus anciennes. Jamais celle qui vient d'être rangée.
///
/// raccourci : relit la taille de toutes les versions du compte sous le verrou
/// d'écriture (0,2 s pour 30 000 versions, sur l'atelier), tenir un total par espace si une écriture de Claude traîne.
pub(crate) async fn garder(
    conn: &mut SqliteConnection,
    note: i64,
    user: i64,
    via: Option<&str>,
    now: i64,
) -> sqlx::Result<()> {
    // Une note écrite depuis moins de dix minutes n'a pas encore de version ; un
    // texte que Claude vient d'écrire se garde avant d'être repris.
    let rangee = sqlx::query(
        "INSERT INTO note_versions (note_id, created_at, user_id, via, taille, title, body_md)
         SELECT n.id, ?2, ?3, ?4, length(n.title) + length(n.body_md), n.title, n.body_md
           FROM notes n
          WHERE n.id = ?1 AND n.encrypted = 1 AND (n.title != '' OR n.body_md != '')
            AND (?4 IS NOT NULL OR ?2 - ?5 >= coalesce(
              (SELECT iif(v.via IS NULL, v.created_at, 0) FROM note_versions v
                WHERE v.note_id = n.id ORDER BY v.id DESC LIMIT 1), n.created_at))",
    )
    .bind(note)
    .bind(now)
    .bind(user)
    .bind(via)
    .bind(SEANCE)
    .execute(&mut *conn)
    .await?;
    if rangee.rows_affected() == 0 {
        return Ok(());
    }
    sqlx::query(
        "WITH v AS (
           SELECT v.id, v.note_id, v.taille,
                  coalesce(v.id != ?2 AND v.via IS NOT NULL AND lag(v.via) OVER suite IS NOT NULL
                           AND v.created_at - lag(v.created_at) OVER suite < ?3, 0) AS rafale
             FROM notes n JOIN note_versions v ON v.note_id = n.id
            WHERE n.space_id = (SELECT space_id FROM notes WHERE id = ?1)
           WINDOW suite AS (PARTITION BY v.note_id ORDER BY v.id)),
         rang AS (
           SELECT id, row_number() OVER (PARTITION BY note_id ORDER BY rafale, id DESC) AS n,
                  sum(taille) OVER (ORDER BY rafale, id DESC) AS total
             FROM v),
         ailleurs AS (
           SELECT coalesce(sum(v.taille), 0) AS total
             FROM notes ici JOIN spaces s ON s.id = ici.space_id
             JOIN spaces a ON a.user_id = s.user_id AND a.id != s.id
             JOIN notes n ON n.space_id = a.id JOIN note_versions v ON v.note_id = n.id
            WHERE ici.id = ?1)
         DELETE FROM note_versions
          WHERE id != ?2 AND id IN (
            SELECT id FROM rang
             WHERE n > ?4 OR total > min(?5, ?6 - (SELECT total FROM ailleurs)))",
    )
    .bind(note)
    .bind(rangee.last_insert_rowid())
    .bind(SEANCE)
    .bind(VERSIONS)
    .bind(PAR_ESPACE)
    .bind(PAR_COMPTE)
    .execute(conn)
    .await?;
    Ok(())
}

/// Efface les versions de plus de [`JOURS`] jours (avec la corbeille, toutes les heures).
pub(crate) async fn purger(db: &SqlitePool, now: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM note_versions WHERE created_at < ?")
        .bind(now - JOURS * 86_400)
        .execute(db)
        .await?;
    Ok(())
}

/// Les versions `v` de la note ?2 que le compte ?1 peut lire : la note se lit,
/// et la version était encore le texte de la note quand il était déjà là.
macro_rules! lisibles {
    ($colonnes:literal, $suite:literal) => {
        concat!(
            "SELECT ",
            $colonnes,
            " FROM note_versions v JOIN notes n ON n.id = v.note_id JOIN spaces s ON s.id = n.space_id
              WHERE n.id = ?2 AND n.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
                AND (s.user_id = ?1 OR v.created_at >= (
                  SELECT m.joined_at FROM space_members m
                   WHERE m.space_id = n.space_id AND m.user_id = ?1))",
            $suite
        )
    };
}

/// Le titre et le texte d'une version, en clair.
async fn lire(db: &SqlitePool, user: i64, note: i64, version: i64) -> AppResult<(String, String)> {
    let (titre, texte): (String, String) =
        sqlx::query_as(lisibles!("v.title, v.body_md", " AND v.id = ?3"))
            .bind(user)
            .bind(note)
            .bind(version)
            .fetch_optional(db)
            .await?
            .ok_or(AppError::NotFound)?;
    let cle = cle::cle();
    Ok((cle.titre(note, &titre)?, cle.texte(note, &texte)?))
}

#[derive(sqlx::FromRow)]
struct Rangee {
    id: i64,
    created_at: i64,
    via: Option<String>,
    moi: bool,
    /// Le prénom ou le @nom d'un membre actuel, sinon rien.
    qui: Option<String>,
}

struct Ligne {
    id: i64,
    quand: String,
    avant: String,
}

impl Ligne {
    fn new(v: Rangee, now: i64) -> Self {
        let par = v.qui.as_deref().unwrap_or("un ancien membre");
        let avant = match (v.via.as_deref(), v.moi) {
            (None, true) => "Avant ta modification".into(),
            (None, false) => format!("Avant une modification par {par}"),
            (Some(VIA_SITE), true) => "Avant le retour à une autre version".into(),
            (Some(VIA_SITE), false) => format!("Avant le retour à une autre version, par {par}"),
            (Some(via), true) => format!("Avant une modification de {via}"),
            (Some(via), false) => format!("Avant une modification de {via}, demandée par {par}"),
        };
        Self {
            id: v.id,
            quand: format!(
                "{} à {}",
                time::relative_day(time::paris_date(v.created_at), time::paris_date(now)),
                time::hm(v.created_at)
            ),
            avant,
        }
    }
}

/// La version ouverte.
struct Lue {
    ligne: Ligne,
    titre: String,
    html: String,
}

#[derive(Template)]
#[template(path = "notes/historique.html")]
struct HistoriquePage {
    shell: Shell,
    id: i64,
    nom: String,
    versions: Vec<Ligne>,
    lue: Option<Lue>,
    /// Le compte peut modifier la note, donc remettre une version.
    modifiable: bool,
}

/// `GET /notes/{id}/historique`
pub async fn liste(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    page(ctx, &state.db, id, None).await
}

/// `GET /notes/{id}/historique/{version}` : son texte, en lecture seule.
pub async fn voir(
    ctx: Ctx,
    State(state): State<AppState>,
    Path((id, version)): Path<(i64, i64)>,
) -> AppResult<Response> {
    page(ctx, &state.db, id, Some(version)).await
}

async fn page(ctx: Ctx, db: &SqlitePool, id: i64, version: Option<i64>) -> AppResult<Response> {
    let user = ctx.user.id;
    let titre: String = sqlx::query_scalar(
        "SELECT title FROM notes
          WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
    )
    .bind(id)
    .bind(user)
    .fetch_optional(db)
    .await?
    .ok_or(AppError::NotFound)?;
    let rangees: Vec<Rangee> = sqlx::query_as(lisibles!(
        "v.id, v.created_at, v.via, v.user_id IS ?1 AS moi,
         (SELECT coalesce(nullif(trim(u.first_name), ''), '@' || u.username, 'un membre')
            FROM users u JOIN space_access a ON a.user_id = u.id AND a.space_id = n.space_id
           WHERE u.id = v.user_id) AS qui",
        " ORDER BY v.id DESC"
    ))
    .bind(user)
    .bind(id)
    .fetch_all(db)
    .await?;
    let now = time::now();
    let mut versions: Vec<Ligne> = rangees.into_iter().map(|v| Ligne::new(v, now)).collect();
    let lue = match version {
        Some(version) => {
            let ligne = versions
                .iter()
                .position(|v| v.id == version)
                .ok_or(AppError::NotFound)?;
            let (titre, texte) = lire(db, user, id, version).await?;
            Some(Lue {
                ligne: versions.swap_remove(ligne),
                titre,
                html: markdown::render(&texte),
            })
        }
        None => None,
    };
    let (verrou, _) = verrou::page(db, user, Element::Note(id)).await?;
    Ok(web::html(HistoriquePage {
        id,
        nom: nom_de(db, id, cle::cle().titre(id, &titre)?).await?,
        versions,
        lue,
        modifiable: !verrou.ferme && !ctx.lecture_seule,
        shell: ctx.shell("notes").await?,
    }))
}

/// `POST /notes/{id}/historique/{version}` : remet cette version. L'écriture est
/// celle de l'API ([`api::note_update`]), qui garde d'abord le texte actuel.
pub async fn remettre(
    ctx: Ctx,
    State(state): State<AppState>,
    Path((id, version)): Path<(i64, i64)>,
) -> AppResult<Response> {
    let (titre, texte) = lire(&state.db, ctx.user.id, id, version).await?;
    let changes = NoteChanges {
        title: Some(titre),
        body_md: Some(texte),
        remise: true,
        ..NoteChanges::default()
    };
    let ecrite = match ApiUser::charger(&state, ctx.user.id, VIA_SITE.into()).await {
        Ok(user) => api::note_update(&state, &user, id, changes).await,
        Err(error) => Err(error),
    };
    match ecrite {
        Ok(_) => {
            ctx.flash_ok("Version remise. Le texte d'avant est dans l'historique.")
                .await?;
            Ok(see_other(&format!("/notes/{id}")))
        }
        Err(error) => {
            ctx.flash_error(error.message()).await?;
            Ok(see_other(&format!("/notes/{id}/historique/{version}")))
        }
    }
}
