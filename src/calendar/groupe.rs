//! L'agenda d'un groupe : une personne colle un lien iCal (`ajout`), vérifie
//! trois dates, puis le partage avec un espace. Tous ses membres en ont les
//! dates, par la vue `agendas_vus`, dès qu'ils y sont et tant qu'ils y sont.
//!
//! Le lien reste un secret : ni la page, ni l'API ne le rendent, à personne.

use axum::extract::{Path, State};
use axum::response::Response;
use serde::Deserialize;
use sqlx::{Sqlite, SqliteConnection, SqlitePool, Transaction};

use super::ajout::permis;
use crate::AppState;
use crate::auth::session::Ctx;
use crate::spaces::{Space, nom_vu_par_un_autre};
use crate::time;
use crate::web::{AppError, AppResult, see_other};

/// Agendas partagés au plus dans un espace.
pub(crate) const PARTAGES_MAX: usize = 5;

/// Dates au plus dans un agenda partagé : chaque membre les lit à chaque page.
pub(super) const DATES_MAX: i64 = 5000;

/// Ce qui arrive au lien quand la personne qui l'a collé s'en va : dit avant de
/// partager, et fait par [`confier`]. Les deux se changent ensemble.
pub(crate) const APRES_DEPART: &str = "Le lien reste au groupe même si tu pars ou si tu supprimes ton compte\u{a0}; tu peux arrêter de le partager avant.";

/// Un départ (d'un espace, ou de tous : `None`) : les agendas partagés restent au
/// groupe, confiés au propriétaire de l'espace jusqu'à la fin du groupe
/// ([`effacer_confies`]).
pub(crate) async fn confier(
    tx: &mut Transaction<'_, Sqlite>,
    user: i64,
    espace: Option<i64>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE calendar_sources
            SET confie = 1,
                user_id = (SELECT s.user_id FROM spaces s WHERE s.id = calendar_sources.space_id)
          WHERE user_id = ?1 AND partagee = 1 AND (?2 IS NULL OR space_id = ?2)
            AND space_id IN (SELECT id FROM spaces WHERE user_id <> ?1)",
    )
    .bind(user)
    .bind(espace)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Le groupe n'existe plus (espace supprimé, vidé, ou compte du propriétaire
/// supprimé) : chacun reprend dans son Perso ses agendas, partagés ou non, et
/// ses événements. À appeler avant d'effacer l'espace.
pub(crate) async fn rendre(conn: &mut SqliteConnection, espace: i64) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE calendar_sources AS c SET partagee = 0, space_id = p.id
           FROM spaces p, spaces e
          WHERE p.user_id = c.user_id AND p.slug = 'perso'
            AND e.id = c.space_id AND e.id = ? AND e.user_id <> c.user_id",
    )
    .bind(espace)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE events AS c SET space_id = p.id
           FROM spaces p, spaces e
          WHERE p.user_id = c.user_id AND p.slug = 'perso'
            AND e.id = c.space_id AND e.id = ? AND e.user_id <> c.user_id",
    )
    .bind(espace)
    .execute(conn)
    .await?;
    Ok(())
}

/// L'espace reste, mais plus le groupe (contenu versé ailleurs, ou espace rendu à
/// son seul propriétaire) : les agendas laissés par des personnes parties
/// s'effacent, avec leurs dates. Dans la corbeille, ils attendent avec l'espace :
/// ils reviennent ou s'effacent avec lui.
pub(crate) async fn effacer_confies(conn: &mut SqliteConnection, espace: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM calendar_sources WHERE space_id = ? AND confie = 1")
        .bind(espace)
        .execute(conn)
        .await?;
    Ok(())
}

/// L'espace avec lequel un agenda peut être partagé : un des siens ou un espace
/// rejoint, en service, jamais Perso. Tout autre : 404.
pub(super) fn ouvert(ctx: &Ctx, espace: i64) -> AppResult<&Space> {
    ctx.space_by_id(espace)
        .filter(|s| !s.is_overview() && !s.archived)
        .ok_or(AppError::NotFound)
}

/// Combien de personnes ont accès à l'espace.
pub(super) async fn personnes(db: &SqlitePool, espace: i64) -> AppResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM space_access WHERE space_id = ?")
            .bind(espace)
            .fetch_one(db)
            .await?,
    )
}

/// « 1 date », « 212 dates ».
pub(crate) fn dates(n: i64) -> String {
    match n {
        0 | 1 => format!("{n} date"),
        n => format!("{n} dates"),
    }
}

/// Un agenda partagé, vu par un membre.
pub(crate) struct Partage {
    pub(crate) id: i64,
    pub(crate) nom: String,
    /// « 212 dates · géré par Inès · mis à jour il y a 12 min »
    pub(crate) detail: String,
    /// La dernière lecture a échoué : ce qu'il faut savoir et faire.
    pub(crate) panne: Option<String>,
    /// La personne qui a collé le lien, et le propriétaire de l'espace.
    pub(crate) retirable: bool,
    /// Géré par un autre : `moi` peut le signaler (`signalements`).
    pub(crate) signalable: bool,
}

type Ligne = (
    i64,
    String,
    i64,
    Option<i64>,
    bool,
    i64,
    String,
    String,
    Option<String>,
);

/// Les agendas partagés d'un espace où `moi` a accès.
pub(crate) async fn partages(db: &SqlitePool, espace: &Space, moi: i64) -> AppResult<Vec<Partage>> {
    let lignes: Vec<Ligne> = sqlx::query_as(
        "SELECT s.id, s.name, (SELECT count(*) FROM calendar_events WHERE source_id = s.id),
                s.last_fetched_at, s.last_error IS NOT NULL, u.id, u.first_name, u.last_name, u.username
           FROM calendar_sources s JOIN users u ON u.id = s.user_id
          WHERE s.space_id = ? AND s.partagee = 1 ORDER BY s.name, s.id",
    )
    .bind(espace.id)
    .fetch_all(db)
    .await?;
    let now = time::now();
    Ok(lignes
        .into_iter()
        .map(
            |(id, nom, total, lu, en_echec, qui, prenom, famille, username)| {
                let a_moi = qui == moi;
                let qui = nom_vu_par_un_autre(&prenom, &famille, username.as_deref());
                let detail = format!(
                    "{} · géré par {}{}",
                    dates(total),
                    if a_moi { "toi" } else { qui.as_str() },
                    lu.map(|t| format!(" · mis à jour {}", time::ago(t, now)))
                        .unwrap_or_default(),
                );
                let panne = en_echec.then(|| {
                    format!(
                        "Survol n'arrive plus à lire ce lien. Les dernières dates restent affichées. {}",
                        if a_moi {
                            "S'il ne remarche pas, arrête de le partager, puis colle un lien neuf.".to_string()
                        } else {
                            format!("S'il ne remarche pas, demande à {qui} d'en coller un neuf.")
                        }
                    )
                });
                Partage {
                    id,
                    nom,
                    detail,
                    panne,
                    retirable: a_moi || espace.mine,
                    signalable: !a_moi,
                }
            },
        )
        .collect())
}

#[derive(Deserialize)]
pub struct PartagerForm {
    espace: i64,
}

/// `POST /calendar/sources/{id}/partager` : cet agenda, à soi, passe au groupe.
pub async fn partager(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<PartagerForm>,
) -> AppResult<Response> {
    permis(&ctx)?;
    let espace = ouvert(&ctx, form.espace)?;
    // Un agenda Google relié est lu avec l'accès de la personne : il reste à elle.
    let personnel: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM calendar_sources WHERE id = ? AND user_id = ? AND ical_empreinte = ?)",
    )
    .bind(id)
    .bind(ctx.user.id)
    .bind(super::liens::empreinte(super::google::SOURCE))
    .fetch_one(&state.db)
    .await?;
    if personnel {
        return Err(AppError::BadRequest(
            "Ton agenda Google est personnel : colle plutôt le lien de l'agenda du groupe.".into(),
        ));
    }
    // Une seule requête : l'accès, les plafonds et le doublon tiennent même si
    // deux membres partagent en même temps.
    let fait = sqlx::query(
        "UPDATE calendar_sources SET partagee = 1, space_id = ?2
          WHERE id = ?1 AND user_id = ?3 AND partagee = 0
            AND EXISTS (SELECT 1 FROM space_access WHERE user_id = ?3 AND space_id = ?2)
            AND (SELECT count(*) FROM calendar_sources g WHERE g.space_id = ?2 AND g.partagee = 1) < ?4
            AND (SELECT count(*) FROM calendar_events WHERE source_id = ?1) <= ?5
            AND NOT EXISTS (SELECT 1 FROM calendar_sources g
                             WHERE g.space_id = ?2 AND g.partagee = 1 AND g.ical_empreinte = calendar_sources.ical_empreinte)",
    )
    .bind(id)
    .bind(espace.id)
    .bind(ctx.user.id)
    .bind(PARTAGES_MAX as i64)
    .bind(DATES_MAX)
    .execute(&state.db)
    .await?
    .rows_affected()
        == 1;
    let membres = format!("/settings/spaces/{}/members", espace.id);
    if fait {
        tracing::info!("agenda partagé avec un espace");
        ctx.flash_ok(format!("Agenda partagé avec « {} »", espace.name))
            .await?;
        return Ok(see_other(&membres));
    }
    let deja: Option<(bool, bool, bool)> = sqlx::query_as(
        "SELECT s.partagee, EXISTS (SELECT 1 FROM calendar_sources g
                                     WHERE g.space_id = ?2 AND g.partagee = 1 AND g.ical_empreinte = s.ical_empreinte),
                (SELECT count(*) FROM calendar_events WHERE source_id = s.id) > ?4
           FROM calendar_sources s WHERE s.id = ?1 AND s.user_id = ?3",
    )
    .bind(id)
    .bind(espace.id)
    .bind(ctx.user.id)
    .bind(DATES_MAX)
    .fetch_optional(&state.db)
    .await?;
    let refus = match deja.ok_or(AppError::NotFound)? {
        (true, ..) => "Cet agenda est déjà partagé avec un groupe.",
        (_, true, _) => "Le groupe a déjà cet agenda\u{a0}: quelqu'un a partagé le même lien.",
        (.., true) => {
            "Cet agenda a plus de 5\u{a0}000 dates\u{a0}: c'est trop pour un groupe. Choisis moins de semaines sur le site d'où il vient, puis colle le nouveau lien."
        }
        _ => "Cinq agendas partagés au plus dans un groupe. Arrête d'en partager un d'abord.",
    };
    ctx.flash_error(refus).await?;
    Ok(see_other(&membres))
}

/// `POST /calendar/sources/{id}/retirer` : l'agenda du groupe disparaît chez tout
/// le monde. Seulement la personne qui le gère et le propriétaire de l'espace.
pub async fn retirer(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    permis(&ctx)?;
    let espace: i64 = sqlx::query_scalar(
        "DELETE FROM calendar_sources
          WHERE id = ?1 AND partagee = 1
            AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?2)
            AND (user_id = ?2 OR space_id IN (SELECT id FROM spaces WHERE user_id = ?2))
          RETURNING space_id",
    )
    .bind(id)
    .bind(ctx.user.id)
    .fetch_optional(&state.db)
    .await?
    .ok_or(AppError::NotFound)?;
    ctx.flash_ok("Cet agenda n'est plus partagé").await?;
    Ok(see_other(&format!("/settings/spaces/{espace}/members")))
}
