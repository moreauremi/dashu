//! Minuteur de travail (SPEC, « Minuteur de travail ») : des séances de
//! travail (25 min par défaut, pause de 5 min), lancées depuis une tâche ou
//! sans tâche, et le bilan de la semaine.
//!
//! Module que chaque compte allume lui-même (Réglages › Modules,
//! `actif_par_defaut: false`) : tant qu'il ne l'a pas fait, le middleware
//! répond 404 à toute adresse en `/minuteur` (`module_of_path`), l'API aussi.
//! Les données sont **personnelles** : chaque requête filtre sur `user_id`,
//! aucune ligne n'a d'adresse. Elles partent avec le compte (`ON DELETE
//! CASCADE`) et figurent dans l'export du compte.
//!
//! **Le serveur garde l'heure, le navigateur calcule.** Une séance porte la
//! durée prévue, l'instant de début du segment qui court et les secondes déjà
//! écoulées avant lui. Les passages de phase sont calculés à la lecture
//! ([`avancer`], fonction pure) et rangés ; la passe des rappels
//! (`push::remind`) range aussi ceux que personne n'ouvre. Le serveur ne lit
//! jamais l'heure du navigateur. Le titre d'une tâche n'entre jamais dans un
//! journal : seulement le compte et des durées.

use askama::Template;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::response::Response;
use chrono::{Duration, NaiveDate};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::push::{Payload, notify};
use crate::registry;
use crate::tasks;
use crate::time;
use crate::web::{self, AppError, AppResult, see_other};

pub const DUREE_DEFAUT: i64 = 25;
pub const PAUSE_DEFAUT: i64 = 5;
/// Durée d'une séance au départ, en minutes.
const DUREE_MAX_MIN: i64 = 180;
/// Durée de la pause, en minutes.
const PAUSE_MAX_MIN: i64 = 30;
/// Durée prévue au plus après des prolongations : 4 h.
const TOTAL_MAX_S: i64 = 4 * 3600;
/// Une séance arrêtée avant cela ne compte pas (appui par erreur).
const COMPTE_MIN_S: i64 = 60;
const PROLONGER_DEFAUT_MIN: i64 = 5;
const PROLONGER_MAX_MIN: i64 = 60;
/// Tâches proposées au départ d'une séance.
const CHOIX_MAX: i64 = 100;
/// Une fin de séance plus vieille que cela n'est plus notifiée.
const RAPPEL_FENETRE_S: i64 = 15 * 60;

const COLONNES: &str = "id, user_id, task_id, space_id, titre, phase, duree_s, pause_s, debut, \
                        cumul_s, travail_s, fin_travail, fin, created_at";

// ---------------------------------------------------------------------
// Refus
// ---------------------------------------------------------------------

/// Pourquoi une action n'a pas lieu ; le site et l'API le disent chacun à leur
/// façon.
#[derive(Debug)]
pub enum Refus {
    /// Pas de séance, ou tâche introuvable (ou d'un autre compte).
    Introuvable,
    Invalide(String),
    /// L'état ne le permet pas (une séance est déjà en cours).
    Conflit(String),
    Interne(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for Refus {
    fn from(error: E) -> Self {
        Self::Interne(error.into())
    }
}

pub type Res<T> = Result<T, Refus>;

impl Refus {
    /// Le refus tel que le site le dit (404, 400, 500).
    pub fn pour_le_site(self) -> AppError {
        match self {
            Refus::Introuvable => AppError::NotFound,
            Refus::Invalide(m) | Refus::Conflit(m) => AppError::BadRequest(m),
            Refus::Interne(e) => AppError::Internal(e),
        }
    }
}

// ---------------------------------------------------------------------
// La séance et ses passages de phase
// ---------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Seance {
    pub id: i64,
    pub user_id: i64,
    pub task_id: Option<i64>,
    pub space_id: Option<i64>,
    pub titre: String,
    /// `travail`, `pause` ou `fini`.
    pub phase: String,
    pub duree_s: i64,
    pub pause_s: i64,
    pub debut: Option<i64>,
    pub cumul_s: i64,
    pub travail_s: i64,
    pub fin_travail: Option<i64>,
    pub fin: Option<i64>,
    pub created_at: i64,
}

impl Seance {
    /// Secondes de travail écoulées à `now` (phase `travail`) : jamais
    /// négatives, jamais plus que la durée prévue, même si l'horloge saute.
    pub fn ecoulee(&self, now: i64) -> i64 {
        let courant = self.debut.map_or(0, |d| (now - d).max(0));
        (self.cumul_s + courant).min(self.duree_s)
    }
}

/// Applique les passages de phase dus à l'instant `now`. Pure : le même
/// résultat où et quand on l'appelle, donc deux onglets n'écrivent pas autre
/// chose l'un que l'autre. Le travail fini passe en pause à l'instant où il
/// s'est fini, pas à `now` ; la pause finie passe en `fini` de même.
pub fn avancer(mut s: Seance, now: i64) -> Seance {
    if s.phase == "travail"
        && let Some(debut) = s.debut
    {
        let restant = (s.duree_s - s.cumul_s).max(0);
        if now - debut >= restant {
            let fin = debut + restant;
            s.phase = "pause".into();
            s.travail_s = s.duree_s;
            s.fin_travail = Some(fin);
            s.debut = Some(fin);
            s.cumul_s = 0;
        }
    }
    if s.phase == "pause" {
        let debut = s.debut.unwrap_or(now);
        if now - debut >= s.pause_s {
            s.phase = "fini".into();
            s.fin = Some(debut + s.pause_s);
            s.debut = None;
        }
    }
    s
}

/// Range un passage de phase. Conditionnel à l'ancienne phase : si un autre
/// onglet l'a déjà rangé (avec les mêmes valeurs), rien ne change.
async fn ranger(db: &SqlitePool, avant: &Seance, apres: &Seance) -> sqlx::Result<()> {
    if avant.phase == apres.phase {
        return Ok(());
    }
    sqlx::query(
        "UPDATE minuteur_seances
         SET phase = ?, travail_s = ?, fin_travail = ?, fin = ?, debut = ?, cumul_s = ?
         WHERE id = ? AND phase = ?",
    )
    .bind(&apres.phase)
    .bind(apres.travail_s)
    .bind(apres.fin_travail)
    .bind(apres.fin)
    .bind(apres.debut)
    .bind(apres.cumul_s)
    .bind(apres.id)
    .bind(&avant.phase)
    .execute(db)
    .await?;
    Ok(())
}

/// La séance non finie du compte, à jour à l'instant `now`.
pub async fn active(db: &SqlitePool, user: i64, now: i64) -> sqlx::Result<Option<Seance>> {
    let Some(avant) = sqlx::query_as::<_, Seance>(&format!(
        "SELECT {COLONNES} FROM minuteur_seances WHERE user_id = ? AND phase <> 'fini'"
    ))
    .bind(user)
    .fetch_optional(db)
    .await?
    else {
        return Ok(None);
    };
    let apres = avancer(avant.clone(), now);
    ranger(db, &avant, &apres).await?;
    Ok((apres.phase != "fini").then_some(apres))
}

// ---------------------------------------------------------------------
// Ce qu'on montre (page et API)
// ---------------------------------------------------------------------

/// Une séance telle que la voient la page et l'app : le reste est calculé
/// ici, avec l'heure du serveur.
#[derive(Debug, Serialize)]
pub struct SeanceOut {
    pub id: i64,
    /// `work` (court), `paused` (suspendue) ou `break` (la pause qui suit).
    pub phase: &'static str,
    pub task_id: Option<i64>,
    pub title: String,
    pub space_id: Option<i64>,
    pub duration_s: i64,
    pub break_s: i64,
    /// Secondes qu'il reste dans la phase.
    pub remaining_s: i64,
    /// Secondes écoulées dans la phase, et durée totale de la phase.
    pub elapsed_s: i64,
    pub phase_s: i64,
    /// Instant où le reste tombe à zéro ; `null` si la séance est suspendue.
    pub ends_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct EtatOut {
    pub now: String,
    pub session: Option<SeanceOut>,
}

fn iso(ts: i64) -> String {
    time::paris(ts).to_rfc3339()
}

/// La séance `s` (déjà passée par [`avancer`]) vue à l'instant `now`.
pub fn sortie(s: &Seance, now: i64) -> SeanceOut {
    let (phase, ecoule, total, fin) = if s.phase == "pause" {
        let debut = s.debut.unwrap_or(now);
        (
            "break",
            (now - debut).clamp(0, s.pause_s),
            s.pause_s,
            Some(debut + s.pause_s),
        )
    } else {
        let fin = s.debut.map(|d| d + (s.duree_s - s.cumul_s).max(0));
        let phase = if s.debut.is_some() { "work" } else { "paused" };
        (phase, s.ecoulee(now), s.duree_s, fin)
    };
    SeanceOut {
        id: s.id,
        phase,
        task_id: s.task_id,
        title: s.titre.clone(),
        space_id: s.space_id,
        duration_s: s.duree_s,
        break_s: s.pause_s,
        remaining_s: total - ecoule,
        elapsed_s: ecoule,
        phase_s: total,
        ends_at: fin.map(iso),
    }
}

pub async fn etat(db: &SqlitePool, user: i64) -> sqlx::Result<EtatOut> {
    let now = time::now();
    let session = active(db, user, now).await?.map(|s| sortie(&s, now));
    Ok(EtatOut {
        now: iso(now),
        session,
    })
}

/// « 24:59 » ; au-delà de 99 minutes, « 120:00 » (4 h au plus).
fn mmss(secondes: i64) -> String {
    let s = secondes.max(0);
    format!("{:02}:{:02}", s / 60, s % 60)
}

/// « 25 min », « 1 h 05 ».
pub fn duree_fr(secondes: i64) -> String {
    let minutes = secondes.max(0) / 60;
    if minutes >= 60 {
        format!("{} h {:02}", minutes / 60, minutes % 60)
    } else {
        format!("{minutes} min")
    }
}

// ---------------------------------------------------------------------
// Actions
// ---------------------------------------------------------------------

/// Ce qu'il faut pour démarrer une séance.
pub struct Depart {
    pub task_id: Option<i64>,
    /// Espace de la séance sans tâche ; avec une tâche, c'est celui de la tâche.
    pub space_id: Option<i64>,
    pub minutes: i64,
    pub pause_min: i64,
}

/// Démarre une séance. Refuse s'il y en a déjà une qui travaille ; une pause
/// en cours est terminée.
pub async fn demarrer(db: &SqlitePool, user: i64, depart: &Depart, now: i64) -> Res<Seance> {
    if !(1..=DUREE_MAX_MIN).contains(&depart.minutes) {
        return Err(Refus::Invalide(format!(
            "Durée : de 1 à {DUREE_MAX_MIN} minutes."
        )));
    }
    if !(1..=PAUSE_MAX_MIN).contains(&depart.pause_min) {
        return Err(Refus::Invalide(format!(
            "Pause : de 1 à {PAUSE_MAX_MIN} minutes."
        )));
    }
    if let Some(a) = active(db, user, now).await? {
        if a.phase == "travail" {
            return Err(Refus::Conflit("Une séance est déjà en cours.".into()));
        }
        sqlx::query(
            "UPDATE minuteur_seances SET phase = 'fini', fin = ?, debut = NULL
             WHERE id = ? AND phase = 'pause'",
        )
        .bind(now)
        .bind(a.id)
        .execute(db)
        .await?;
    }
    let (task_id, space_id, titre) = match depart.task_id {
        Some(id) => {
            let row: Option<(String, i64)> = sqlx::query_as(
                "SELECT title, space_id FROM tasks
                 WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
            )
            .bind(id)
            .bind(user)
            .fetch_optional(db)
            .await?;
            let (titre, space) = row.ok_or(Refus::Introuvable)?;
            (Some(id), Some(space), titre)
        }
        None => {
            if let Some(space) = depart.space_id {
                let permis: Option<i64> = sqlx::query_scalar(
                    "SELECT space_id FROM space_access WHERE user_id = ? AND space_id = ?",
                )
                .bind(user)
                .bind(space)
                .fetch_optional(db)
                .await?;
                permis.ok_or(Refus::Introuvable)?;
            }
            (None, depart.space_id, String::new())
        }
    };
    let insere = sqlx::query_as::<_, Seance>(&format!(
        "INSERT INTO minuteur_seances
           (user_id, task_id, space_id, titre, duree_s, pause_s, debut, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING {COLONNES}"
    ))
    .bind(user)
    .bind(task_id)
    .bind(space_id)
    .bind(&titre)
    .bind(depart.minutes * 60)
    .bind(depart.pause_min * 60)
    .bind(now)
    .bind(now)
    .fetch_one(db)
    .await;
    match insere {
        Ok(seance) => {
            tracing::info!(minutes = depart.minutes, "minuteur : séance démarrée");
            Ok(seance)
        }
        // Deux démarrages à la fois : l'index unique n'en laisse passer qu'un.
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            Err(Refus::Conflit("Une séance est déjà en cours.".into()))
        }
        Err(e) => Err(e.into()),
    }
}

/// La séance non finie, ou « introuvable » : les actions n'ont pas de sens sans.
async fn requise(db: &SqlitePool, user: i64, now: i64) -> Res<Seance> {
    active(db, user, now).await?.ok_or(Refus::Introuvable)
}

/// Suspend la séance. Sans effet si elle l'est déjà ou si c'est la pause.
pub async fn pauser(db: &SqlitePool, user: i64, now: i64) -> Res<()> {
    requise(db, user, now).await?;
    sqlx::query(
        "UPDATE minuteur_seances
         SET cumul_s = MIN(duree_s, cumul_s + MAX(0, ? - debut)), debut = NULL
         WHERE user_id = ? AND phase = 'travail' AND debut IS NOT NULL",
    )
    .bind(now)
    .bind(user)
    .execute(db)
    .await?;
    Ok(())
}

/// Reprend une séance suspendue.
pub async fn reprendre(db: &SqlitePool, user: i64, now: i64) -> Res<()> {
    requise(db, user, now).await?;
    sqlx::query(
        "UPDATE minuteur_seances SET debut = ?
         WHERE user_id = ? AND phase = 'travail' AND debut IS NULL",
    )
    .bind(now)
    .bind(user)
    .execute(db)
    .await?;
    Ok(())
}

/// Arrête la séance : le travail fait est gardé s'il dépasse 60 s, sinon la
/// séance disparaît. Pendant la pause : la passe.
pub async fn arreter(db: &SqlitePool, user: i64, now: i64) -> Res<()> {
    let s = requise(db, user, now).await?;
    if s.phase == "pause" {
        sqlx::query(
            "UPDATE minuteur_seances SET phase = 'fini', fin = ?, debut = NULL
             WHERE id = ? AND phase = 'pause'",
        )
        .bind(now)
        .bind(s.id)
        .execute(db)
        .await?;
        return Ok(());
    }
    let fait = s.ecoulee(now);
    if fait < COMPTE_MIN_S {
        sqlx::query("DELETE FROM minuteur_seances WHERE id = ? AND phase = 'travail'")
            .bind(s.id)
            .execute(db)
            .await?;
    } else {
        sqlx::query(
            "UPDATE minuteur_seances
             SET phase = 'fini', travail_s = ?, fin = ?, debut = NULL
             WHERE id = ? AND phase = 'travail'",
        )
        .bind(fait)
        .bind(now)
        .bind(s.id)
        .execute(db)
        .await?;
    }
    tracing::info!(secondes = fait, "minuteur : séance arrêtée");
    Ok(())
}

/// Ajoute `minutes` à la séance ; pendant la pause qui suit, reprend le
/// travail avec ces minutes.
pub async fn prolonger(db: &SqlitePool, user: i64, now: i64, minutes: i64) -> Res<()> {
    if !(1..=PROLONGER_MAX_MIN).contains(&minutes) {
        return Err(Refus::Invalide(format!(
            "Prolonger : de 1 à {PROLONGER_MAX_MIN} minutes."
        )));
    }
    let s = requise(db, user, now).await?;
    if s.duree_s + minutes * 60 > TOTAL_MAX_S {
        return Err(Refus::Conflit("Une séance dure 4 h au plus.".into()));
    }
    let ajout = minutes * 60;
    if s.phase == "pause" {
        sqlx::query(
            "UPDATE minuteur_seances
             SET phase = 'travail', cumul_s = duree_s, duree_s = duree_s + ?, debut = ?,
                 travail_s = 0, fin_travail = NULL
             WHERE id = ? AND phase = 'pause'",
        )
        .bind(ajout)
        .bind(now)
        .bind(s.id)
        .execute(db)
        .await?;
    } else {
        sqlx::query(
            "UPDATE minuteur_seances SET duree_s = duree_s + ? WHERE id = ? AND phase = 'travail'",
        )
        .bind(ajout)
        .bind(s.id)
        .execute(db)
        .await?;
    }
    Ok(())
}

/// « Fait ? » : coche la tâche de la séance (même chemin que le Kanban).
/// « Introuvable » si la séance n'a pas de tâche, si elle a été supprimée ou
/// si le compte n'y a plus accès.
pub async fn fait(db: &SqlitePool, user: i64, now: i64) -> Res<()> {
    let s = requise(db, user, now).await?;
    let id = s.task_id.ok_or(Refus::Introuvable)?;
    if tasks::set_status(db, user, id, "done")
        .await
        .map_err(|e| match e {
            AppError::Internal(e) => Refus::Interne(e),
            _ => Refus::Invalide("Statut refusé.".into()),
        })?
    {
        Ok(())
    } else {
        Err(Refus::Introuvable)
    }
}

// ---------------------------------------------------------------------
// Bilan de la semaine
// ---------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Ligne {
    #[serde(rename = "name")]
    pub nom: String,
    #[serde(rename = "seconds")]
    pub secondes: i64,
    #[serde(skip)]
    pub duree: String,
}

#[derive(Debug, Serialize)]
pub struct Bilan {
    pub week_start: String,
    #[serde(rename = "total_s")]
    pub total_s: i64,
    pub sessions: usize,
    pub by_task: Vec<Ligne>,
    pub by_space: Vec<Ligne>,
}

/// Une séance finie : (tâche, titre gardé, nom de l'espace, secondes).
type Rangee = (Option<i64>, String, Option<String>, i64);

/// Ajoute `secondes` à la ligne de clé `cle` ; le libellé est le plus récent.
fn ajouter(lignes: &mut Vec<(String, String, i64)>, cle: String, nom: &str, secondes: i64) {
    match lignes.iter_mut().find(|(k, _, _)| *k == cle) {
        Some((_, libelle, total)) => {
            *libelle = nom.to_string();
            *total += secondes;
        }
        None => lignes.push((cle, nom.to_string(), secondes)),
    }
}

fn en_lignes(lignes: Vec<(String, String, i64)>) -> Vec<Ligne> {
    let mut lignes: Vec<(String, i64)> = lignes.into_iter().map(|(_, n, s)| (n, s)).collect();
    // Du plus long au plus court, puis par nom : le même ordre à chaque appel.
    lignes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    lignes
        .into_iter()
        .map(|(nom, secondes)| Ligne {
            duree: duree_fr(secondes),
            nom,
            secondes,
        })
        .collect()
}

/// Regroupe les séances (données de la plus ancienne à la plus récente) par
/// tâche et par espace. Une tâche renommée reste une ligne, sous son dernier
/// titre ; une tâche supprimée garde le titre de la séance. Un seul compte,
/// seulement trié du plus long au plus court : ni classement, ni série.
pub fn agreger(semaine: NaiveDate, rangees: &[Rangee]) -> Bilan {
    let mut taches = Vec::new();
    let mut espaces = Vec::new();
    let (mut total, mut sessions) = (0, 0);
    for (task, titre, espace, secondes) in rangees {
        if *secondes <= 0 {
            continue;
        }
        total += secondes;
        sessions += 1;
        let (cle, nom) = match (task, titre.is_empty()) {
            (Some(id), _) => (format!("tache:{id}"), titre.as_str()),
            (None, false) => (format!("titre:{titre}"), titre.as_str()),
            (None, true) => ("sans".to_string(), "Sans tâche"),
        };
        ajouter(&mut taches, cle, nom, *secondes);
        // Sans nom : espace supprimé, ou que le compte ne lit plus (il l'a
        // quitté) : son nom ne doit pas rester dans le bilan.
        let nom_espace = espace.as_deref().unwrap_or("Un autre espace");
        ajouter(&mut espaces, nom_espace.to_string(), nom_espace, *secondes);
    }
    Bilan {
        week_start: semaine.format("%Y-%m-%d").to_string(),
        total_s: total,
        sessions,
        by_task: en_lignes(taches),
        by_space: en_lignes(espaces),
    }
}

/// Le bilan de la semaine du `lundi` (heure de Paris). Une séance compte dans
/// la semaine où elle a commencé ; celle qui court n'y est pas encore. Les
/// bornes viennent de `time::day_start` : la semaine du changement d'heure
/// dure 167 ou 169 heures, pas 168.
pub async fn bilan(db: &SqlitePool, user: i64, lundi: NaiveDate) -> sqlx::Result<Bilan> {
    let du = time::day_start(lundi);
    let au = time::day_start(lundi + Duration::days(7));
    let rangees: Vec<Rangee> = sqlx::query_as(
        "SELECT s.task_id, s.titre, sp.name, s.travail_s
         FROM minuteur_seances s
         LEFT JOIN spaces sp ON sp.id = s.space_id
              AND s.space_id IN (SELECT space_id FROM space_access WHERE user_id = s.user_id)
         WHERE s.user_id = ? AND s.phase <> 'travail' AND s.created_at >= ? AND s.created_at < ?
         ORDER BY s.created_at, s.id",
    )
    .bind(user)
    .bind(du)
    .bind(au)
    .fetch_all(db)
    .await?;
    Ok(agreger(lundi, &rangees))
}

/// Toutes les séances du compte (export du compte), de la plus ancienne à la plus récente.
pub(crate) async fn toutes(db: &SqlitePool, user: i64) -> sqlx::Result<Vec<Seance>> {
    sqlx::query_as(&format!(
        "SELECT {COLONNES} FROM minuteur_seances WHERE user_id = ? ORDER BY id"
    ))
    .bind(user)
    .fetch_all(db)
    .await
}

// ---------------------------------------------------------------------
// Notification de fin (appelée par la passe des rappels, chaque minute)
// ---------------------------------------------------------------------

/// Range les séances dont le travail est fini sans que personne ait ouvert la
/// page, puis notifie chaque fin récente, une fois par séance et par durée
/// (`push_sent`). Sans appareil abonné, `notify` n'envoie rien.
pub async fn remind(state: &AppState, now: i64) -> anyhow::Result<()> {
    let db = &state.db;
    let dus: Vec<i64> = sqlx::query_scalar(
        "SELECT user_id FROM minuteur_seances
         WHERE phase = 'travail' AND debut IS NOT NULL AND debut + duree_s - cumul_s <= ?",
    )
    .bind(now)
    .fetch_all(db)
    .await?;
    for user in dus {
        active(db, user, now).await?;
    }
    let finies: Vec<(i64, i64, i64, i64, String)> = sqlx::query_as(
        "SELECT id, user_id, duree_s, pause_s, titre FROM minuteur_seances
         WHERE fin_travail IS NOT NULL AND fin_travail > ?",
    )
    .bind(now - RAPPEL_FENETRE_S)
    .fetch_all(db)
    .await?;
    for (id, user, duree_s, pause_s, titre) in finies {
        let cle = format!("minuteur:{id}:{duree_s}");
        let pris =
            sqlx::query("INSERT OR IGNORE INTO push_sent (user_id, key, sent_at) VALUES (?, ?, ?)")
                .bind(user)
                .bind(&cle)
                .bind(now)
                .execute(db)
                .await?
                .rows_affected()
                == 1;
        if !pris {
            continue;
        }
        let corps = if titre.is_empty() {
            format!(
                "{} de travail. Pause de {}.",
                duree_fr(duree_s),
                duree_fr(pause_s)
            )
        } else {
            format!("« {titre} » : {} de travail. Fait ?", duree_fr(duree_s))
        };
        let payload = Payload {
            title: "Séance terminée".into(),
            body: corps,
            url: "/minuteur".into(),
            tag: format!("minuteur-{id}"),
        };
        notify(state, user, &payload, true).await?;
    }
    Ok(())
}

// ---------------------------------------------------------------------
// Pages
// ---------------------------------------------------------------------

struct Choix {
    id: i64,
    titre: String,
    espace: String,
    choisi: bool,
}

#[derive(Template)]
#[template(path = "minuteur/page.html")]
struct Page {
    shell: Shell,
    /// `libre`, `travail`, `suspendu` ou `pause`.
    etat: &'static str,
    libelle: String,
    affichage: String,
    reste: i64,
    ecoule: i64,
    total: i64,
    /// La tâche de la séance existe encore et n'est pas cochée : « Fait ? ».
    fait_possible: bool,
    choix: Vec<Choix>,
    duree_defaut: i64,
    pause_defaut: i64,
}

#[derive(Deserialize)]
pub struct PageQuery {
    tache: Option<i64>,
}

/// `GET /minuteur`
pub async fn home(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(query): Query<PageQuery>,
) -> AppResult<Response> {
    if let Some(back) = registry::guard(&ctx, "minuteur").await? {
        return Ok(back);
    }
    let now = time::now();
    let seance = active(&state.db, ctx.user.id, now).await?;
    let mut page = Page {
        shell: ctx.shell("minuteur").await?,
        etat: "libre",
        libelle: String::new(),
        affichage: mmss(DUREE_DEFAUT * 60),
        reste: 0,
        ecoule: 0,
        total: 0,
        fait_possible: false,
        choix: Vec::new(),
        duree_defaut: DUREE_DEFAUT,
        pause_defaut: PAUSE_DEFAUT,
    };
    if let Some(s) = seance {
        let out = sortie(&s, now);
        page.etat = match out.phase {
            "break" => "pause",
            "paused" => "suspendu",
            _ => "travail",
        };
        page.libelle = match (out.phase, out.title.is_empty()) {
            ("break", _) => "Pause".into(),
            ("paused", true) => "En pause".into(),
            ("paused", false) => format!("En pause · {}", out.title),
            (_, true) => "Travail".into(),
            (_, false) => format!("Travail · {}", out.title),
        };
        page.affichage = mmss(out.remaining_s);
        page.reste = out.remaining_s;
        page.ecoule = out.elapsed_s;
        page.total = out.phase_s;
        if let Some(id) = s.task_id {
            page.fait_possible = tasks::done_of(&state.db, ctx.user.id, id).await? == Some(false);
        }
    } else {
        let rows: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT t.id, t.title, sp.name FROM tasks t JOIN spaces sp ON sp.id = t.space_id
             WHERE t.done = 0 AND t.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)
             ORDER BY t.doing DESC, t.due_date IS NULL, t.due_date, t.id LIMIT ?",
        )
        .bind(ctx.user.id)
        .bind(CHOIX_MAX)
        .fetch_all(&state.db)
        .await?;
        page.choix = rows
            .into_iter()
            .map(|(id, titre, espace)| Choix {
                choisi: query.tache == Some(id),
                id,
                titre,
                espace,
            })
            .collect();
    }
    Ok(web::html(page))
}

/// `GET /minuteur/etat` : l'état en JSON, pour que la page se recale.
pub async fn etat_json(ctx: Ctx, State(state): State<AppState>) -> AppResult<Json<EtatOut>> {
    Ok(Json(etat(&state.db, ctx.user.id).await?))
}

#[derive(Deserialize)]
pub struct DemarrerForm {
    #[serde(default)]
    tache: String,
    #[serde(default)]
    minutes: String,
    #[serde(default)]
    pause: String,
}

/// Un nombre saisi : vide = la valeur par défaut, autre chose qu'un entier = refus.
fn nombre(brut: &str, defaut: i64, nom: &str) -> Res<i64> {
    let brut = brut.trim();
    if brut.is_empty() {
        return Ok(defaut);
    }
    brut.parse()
        .map_err(|_| Refus::Invalide(format!("{nom} : un nombre entier de minutes.")))
}

/// Dit pourquoi une action n'a pas eu lieu : un message dans la page, sauf si
/// la page n'a plus de sens (404).
async fn refus(ctx: &Ctx, r: Refus) -> AppResult<Response> {
    match r {
        Refus::Conflit(m) | Refus::Invalide(m) => {
            ctx.flash_error(m).await?;
            Ok(see_other("/minuteur"))
        }
        autre => Err(autre.pour_le_site()),
    }
}

fn lire_depart(form: &DemarrerForm, espace: i64) -> Res<Depart> {
    let tache = form.tache.trim();
    Ok(Depart {
        task_id: if tache.is_empty() {
            None
        } else {
            Some(tache.parse().map_err(|_| Refus::Introuvable)?)
        },
        space_id: Some(espace),
        minutes: nombre(&form.minutes, DUREE_DEFAUT, "Durée")?,
        pause_min: nombre(&form.pause, PAUSE_DEFAUT, "Pause")?,
    })
}

/// `POST /minuteur/demarrer`
pub async fn demarrer_form(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<DemarrerForm>,
) -> AppResult<Response> {
    let result = match lire_depart(&form, ctx.active.id) {
        Ok(depart) => demarrer(&state.db, ctx.user.id, &depart, time::now())
            .await
            .map(|_| ()),
        Err(e) => Err(e),
    };
    match result {
        Ok(()) => Ok(see_other("/minuteur")),
        Err(e) => refus(&ctx, e).await,
    }
}

#[derive(Deserialize)]
pub struct ActionForm {
    #[serde(default)]
    minutes: String,
}

/// `POST /minuteur/{action}` : `pause`, `reprendre`, `arreter`, `prolonger`, `fait`.
pub async fn action(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(nom): Path<String>,
    axum::Form(form): axum::Form<ActionForm>,
) -> AppResult<Response> {
    let (db, user, now) = (&state.db, ctx.user.id, time::now());
    let result = match nom.as_str() {
        "pause" => pauser(db, user, now).await,
        "reprendre" => reprendre(db, user, now).await,
        "arreter" => arreter(db, user, now).await,
        "prolonger" => match nombre(&form.minutes, PROLONGER_DEFAUT_MIN, "Minutes") {
            Ok(m) => prolonger(db, user, now, m).await,
            Err(e) => Err(e),
        },
        "fait" => fait(db, user, now).await,
        _ => return Err(AppError::NotFound),
    };
    match result {
        Ok(()) => {
            if nom == "fait" {
                ctx.flash_ok("Tâche cochée").await?;
            }
            Ok(see_other("/minuteur"))
        }
        // Séance déjà finie dans un autre onglet : on y retourne sans bruit.
        Err(Refus::Introuvable) if nom != "fait" => Ok(see_other("/minuteur")),
        Err(Refus::Introuvable) => {
            ctx.flash_error("Cette tâche a été supprimée.").await?;
            Ok(see_other("/minuteur"))
        }
        Err(e) => refus(&ctx, e).await,
    }
}

// ---------------------------------------------------------------------
// Bilan : page
// ---------------------------------------------------------------------

#[derive(Template)]
#[template(path = "minuteur/semaine.html")]
struct SemainePage {
    shell: Shell,
    titre: String,
    bilan: Bilan,
    total: String,
    max_tache: i64,
    max_espace: i64,
    precedente: String,
    suivante: String,
}

#[derive(Deserialize)]
pub struct DateQuery {
    pub date: Option<String>,
}

/// Le lundi de la semaine demandée (`AAAA-MM-JJ`), ou de la semaine en cours.
pub fn lundi_de(brut: Option<&str>) -> Result<NaiveDate, Refus> {
    let date = match brut {
        Some(b) => NaiveDate::parse_from_str(b, "%Y-%m-%d")
            .ok()
            .filter(|d| d.format("%Y-%m-%d").to_string() == b)
            .ok_or_else(|| Refus::Invalide("Date invalide (AAAA-MM-JJ).".into()))?,
        None => time::paris_date(time::now()),
    };
    if date < NaiveDate::from_ymd_opt(2020, 1, 1).expect("date fixe") {
        return Err(Refus::Invalide("Date trop ancienne.".into()));
    }
    Ok(time::monday_of(date))
}

/// `GET /minuteur/semaine?date=AAAA-MM-JJ`
pub async fn semaine(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(query): Query<DateQuery>,
) -> AppResult<Response> {
    if let Some(back) = registry::guard(&ctx, "minuteur").await? {
        return Ok(back);
    }
    let lundi = lundi_de(query.date.as_deref()).map_err(Refus::pour_le_site)?;
    let dimanche = lundi + Duration::days(6);
    let bilan = bilan(&state.db, ctx.user.id, lundi).await?;
    let lien = |d: NaiveDate| format!("/minuteur/semaine?date={}", d.format("%Y-%m-%d"));
    Ok(web::html(SemainePage {
        shell: ctx.shell("minuteur").await?,
        titre: format!(
            "Semaine du {} au {}",
            time::day_month(lundi),
            time::day_month(dimanche)
        ),
        total: duree_fr(bilan.total_s),
        max_tache: bilan.by_task.first().map_or(1, |l| l.secondes),
        max_espace: bilan.by_space.first().map_or(1, |l| l.secondes),
        precedente: lien(lundi - Duration::days(7)),
        suivante: lien(lundi + Duration::days(7)),
        bilan,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seance(debut: Option<i64>, cumul_s: i64) -> Seance {
        Seance {
            id: 1,
            user_id: 1,
            task_id: None,
            space_id: None,
            titre: String::new(),
            phase: "travail".into(),
            duree_s: 1500,
            pause_s: 300,
            debut,
            cumul_s,
            travail_s: 0,
            fin_travail: None,
            fin: None,
            created_at: 1000,
        }
    }

    #[test]
    fn le_travail_court_puis_passe_en_pause_puis_finit() {
        let s = seance(Some(1000), 0);
        // En route : rien ne change, le reste se déduit de l'horloge.
        assert_eq!(avancer(s.clone(), 1000 + 1499), s);
        assert_eq!(s.ecoulee(1000 + 600), 600);
        // Pile à la durée : pause, qui commence à l'instant de la fin du travail.
        let p = avancer(s.clone(), 1000 + 1500);
        assert_eq!((p.phase.as_str(), p.travail_s), ("pause", 1500));
        assert_eq!((p.debut, p.fin_travail), (Some(2500), Some(2500)));
        // Rangé en retard : mêmes valeurs, la pause part de la vraie fin.
        assert_eq!(avancer(s.clone(), 1000 + 1500 + 120), p);
        // Pause finie : `fini`, à l'instant où elle s'est finie.
        let f = avancer(s.clone(), 1000 + 1500 + 300);
        assert_eq!(
            (f.phase.as_str(), f.fin, f.debut),
            ("fini", Some(2800), None)
        );
    }

    #[test]
    fn l_horloge_qui_saute_ne_donne_jamais_plus_que_la_duree() {
        let s = seance(Some(1000), 0);
        // Saut de trois jours en avant : une séance de 25 min, finie, pas 72 h.
        let f = avancer(s.clone(), 1000 + 3 * 86_400);
        assert_eq!((f.phase.as_str(), f.travail_s), ("fini", 1500));
        assert_eq!(f.fin, Some(1000 + 1500 + 300));
        // Horloge qui recule : rien ne finit, rien de négatif.
        assert_eq!(avancer(s.clone(), 500), s);
        assert_eq!(s.ecoulee(500), 0);
        // Suspendue : l'horloge ne compte pas, quelle que soit l'heure.
        let suspendue = seance(None, 700);
        assert_eq!(avancer(suspendue.clone(), 1_000_000), suspendue);
        assert_eq!(suspendue.ecoulee(1_000_000), 700);
        // Cumul plus grand que la durée (écriture ancienne) : finie, pas de panique.
        assert_eq!(avancer(seance(Some(1000), 9999), 1000).phase, "pause");
    }

    #[test]
    fn le_reste_et_la_fin_dans_la_sortie() {
        let s = seance(Some(1000), 300);
        let o = sortie(&s, 1000 + 200);
        assert_eq!((o.phase, o.elapsed_s, o.remaining_s), ("work", 500, 1000));
        assert_eq!(o.ends_at, Some(iso(1000 + 1200)));
        let suspendue = sortie(&seance(None, 300), 99_999);
        assert_eq!((suspendue.phase, suspendue.remaining_s), ("paused", 1200));
        assert_eq!(suspendue.ends_at, None);
        let pause = avancer(seance(Some(1000), 0), 1000 + 1500 + 100);
        let o = sortie(&pause, 1000 + 1500 + 100);
        assert_eq!((o.phase, o.remaining_s, o.phase_s), ("break", 200, 300));
    }

    #[test]
    fn le_bilan_regroupe_par_tache_et_par_espace_sans_les_vides() {
        let lundi = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        let rangees: Vec<Rangee> = vec![
            (Some(1), "Réviser".into(), Some("École".into()), 1500),
            (
                Some(1),
                "Réviser le chapitre 3".into(),
                Some("École".into()),
                600,
            ),
            (None, String::new(), Some("Perso".into()), 900),
            (None, "Tâche supprimée".into(), None, 300),
            (Some(3), "Rien".into(), Some("Perso".into()), 0),
        ];
        let b = agreger(lundi, &rangees);
        assert_eq!((b.total_s, b.sessions), (3300, 4));
        // Du plus long au plus court ; le titre gardé fait foi ; ni classement ni série.
        let noms: Vec<&str> = b.by_task.iter().map(|l| l.nom.as_str()).collect();
        assert_eq!(
            noms,
            ["Réviser le chapitre 3", "Sans tâche", "Tâche supprimée"]
        );
        assert_eq!(b.by_task[0].secondes, 2100);
        let espaces: Vec<(&str, i64)> = b
            .by_space
            .iter()
            .map(|l| (l.nom.as_str(), l.secondes))
            .collect();
        assert_eq!(
            espaces,
            [("École", 2100), ("Perso", 900), ("Un autre espace", 300)]
        );
        assert_eq!(b.by_task[0].duree, "35 min");
    }

    #[test]
    fn durees_et_dates() {
        assert_eq!(mmss(1499), "24:59");
        assert_eq!(mmss(-5), "00:00");
        assert_eq!(mmss(7200), "120:00");
        assert_eq!(duree_fr(59), "0 min");
        assert_eq!(duree_fr(25 * 60), "25 min");
        assert_eq!(duree_fr(3900), "1 h 05");
        // Le lundi d'une date quelconque ; écriture exacte seulement.
        let lundi = lundi_de(Some("2026-12-24")).unwrap();
        assert_eq!(lundi, NaiveDate::from_ymd_opt(2026, 12, 21).unwrap());
        for faux in ["2026-12-4", "24/12/2026", "", "2019-12-31"] {
            assert!(lundi_de(Some(faux)).is_err(), "{faux}");
        }
        assert!(nombre("", 25, "Durée").unwrap() == 25);
        assert!(nombre(" 40 ", 25, "Durée").unwrap() == 40);
        assert!(nombre("1e3", 25, "Durée").is_err());
    }
}
