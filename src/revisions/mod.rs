//! Révisions : des paquets de fiches (une question, une réponse), une séance
//! du jour et, pour chaque compte, sa propre progression.
//!
//! C'est un module que chaque compte allume lui-même (Réglages › Modules,
//! `actif_par_defaut: false` dans le registre) : tant qu'il ne l'a pas fait,
//! le middleware répond 404 à toute adresse en `/revisions` (`module_of_path`)
//! et l'API de même (`ApiUser`), donc aucune page n'a de garde propre.
//!
//! Le **contenu** (paquets, fiches) appartient à un espace, comme une note : un
//! paquet créé dans un espace partagé est lu et modifié par tous ses membres,
//! sans table de partage (vue `space_access`). La **progression** est
//! personnelle : une ligne `rev_progres` par compte et par fiche, créée à la
//! première réponse, jamais lue par un autre compte. Chaque requête filtre sur
//! `space_access` pour le contenu et sur `user_id` pour la progression ; un
//! identifiant interdit répond comme un identifiant inconnu (404).
//!
//! Les intervalles sont fixes (1, 3, 7, 14, 30 jours), les deux réponses
//! possibles sont « À revoir » et « Je savais ». Aucune série de jours, aucun
//! classement, rien vers une IA : le texte est du texte brut, échappé à
//! l'affichage, et ne figure jamais dans les journaux.
//!
//! Ce fichier porte les règles et l'accès à la base, que partagent les pages
//! (`pages`) et l'API (`api/revisions.rs`). Les requêtes sont écrites sans
//! macro (pas de `.sqlx/` à régénérer) : raccourci, à passer en `query!` si le
//! module grossit.

use std::collections::HashSet;

use chrono::{Duration, NaiveDate};
use sqlx::SqlitePool;

use crate::time;
use crate::web::{AppError, AppResult};

pub mod csv;
pub mod pages;

/// Intervalles, en jours, des étapes 1 à 5.
pub const INTERVALLES: [i64; 5] = [1, 3, 7, 14, 30];
pub const NOM_MAX: usize = 60;
pub const QUESTION_MAX: usize = 500;
pub const REPONSE_MAX: usize = 2000;
pub const PAQUETS_PAR_ESPACE: i64 = 50;
pub const CARTES_PAR_PAQUET: i64 = 1000;
pub const CARTES_PAR_COMPTE: i64 = 5000;
/// Fiches jamais vues qu'une séance propose, par jour et par compte.
pub const NOUVELLES_PAR_JOUR: i64 = 20;
/// Fiches d'une séance, avant l'écran « Continuer ? ».
pub const PAR_SEANCE: usize = 50;

/// Après une réponse : la nouvelle étape et la prochaine échéance.
///
/// « Je savais » monte d'une étape (5 au plus) ; l'échéance est le jour de la
/// réponse plus l'intervalle de l'étape atteinte. « À revoir » revient à
/// l'étape 0 et la fiche reste due aujourd'hui. Les jours sont des jours de
/// calendrier : un changement d'heure ne déplace rien.
///
/// raccourci : intervalles fixes, sans facilité propre à chaque fiche ; à
/// améliorer si l'on veut un vrai algorithme de répétition (type Anki).
pub fn suivant(etape: u8, sait: bool, jour: NaiveDate) -> (u8, NaiveDate) {
    if !sait {
        return (0, jour);
    }
    let etape = etape.saturating_add(1).min(5);
    (
        etape,
        jour + Duration::days(INTERVALLES[usize::from(etape) - 1]),
    )
}

/// Le jour de Paris, jamais UTC : sans cela, une fiche « du jour » changerait
/// à 1 h du matin.
pub fn aujourdhui() -> NaiveDate {
    time::paris_date(time::now())
}

pub fn iso(jour: NaiveDate) -> String {
    jour.format("%Y-%m-%d").to_string()
}

// ---------------------------------------------------------------------
// Saisie
// ---------------------------------------------------------------------

/// Un texte vérifié : retours à la ligne unifiés, espaces de bord retirés,
/// ni vide, ni trop long, aucun caractère de contrôle (sauf, si `lignes`, le
/// retour à la ligne et la tabulation). L'erreur dit le champ et la limite.
pub(crate) fn champ(nom: &str, brut: &str, max: usize, lignes: bool) -> AppResult<String> {
    let texte = brut.replace("\r\n", "\n");
    let texte = texte.trim();
    if texte.is_empty() {
        return Err(AppError::BadRequest(format!("« {nom} » : à remplir.")));
    }
    if texte
        .chars()
        .any(|c| c.is_control() && !(lignes && (c == '\n' || c == '\t')))
    {
        return Err(AppError::BadRequest(format!(
            "« {nom} » : caractères de contrôle refusés."
        )));
    }
    if texte.chars().count() > max {
        return Err(AppError::BadRequest(format!(
            "« {nom} » : {max} caractères au plus."
        )));
    }
    Ok(texte.to_string())
}

fn nom_paquet(brut: &str) -> AppResult<String> {
    champ("Nom du paquet", brut, NOM_MAX, false)
}

fn question(brut: &str) -> AppResult<String> {
    champ("Question", brut, QUESTION_MAX, true)
}

fn reponse(brut: &str) -> AppResult<String> {
    champ("Réponse", brut, REPONSE_MAX, true)
}

/// Deux questions identiques pour l'import : casse et espaces ignorés.
fn normalisee(question: &str) -> String {
    question
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// L'erreur d'un nom de paquet déjà pris dans l'espace (index unique), sinon
/// l'erreur de la base telle quelle.
fn nom_pris(erreur: sqlx::Error) -> AppError {
    match &erreur {
        sqlx::Error::Database(e) if e.is_unique_violation() => {
            AppError::BadRequest("Un paquet porte déjà ce nom dans cet espace.".to_string())
        }
        _ => AppError::from(erreur),
    }
}

// ---------------------------------------------------------------------
// Accès
// ---------------------------------------------------------------------

/// Le compte lit cet espace (membre ou propriétaire) : sinon 404.
async fn acces_espace(db: &SqlitePool, user: i64, espace: i64) -> AppResult<()> {
    let ok: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM space_access WHERE user_id = ? AND space_id = ?")
            .bind(user)
            .bind(espace)
            .fetch_optional(db)
            .await?;
    ok.map(|_| ()).ok_or(AppError::NotFound)
}

/// Un paquet, sans ses fiches.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PaquetBase {
    pub id: i64,
    pub space_id: i64,
    pub nom: String,
    /// 1 : le compte peut supprimer ou déplacer le paquet (voir [`gerer`]).
    pub gerable: i64,
}

/// Le paquet si le compte lit son espace, sinon 404.
pub async fn paquet_de(db: &SqlitePool, user: i64, id: i64) -> AppResult<PaquetBase> {
    sqlx::query_as(
        "SELECT id, space_id, nom,
                (coalesce(created_by, 0) = ?1
                 OR space_id IN (SELECT id FROM spaces WHERE user_id = ?1)) AS gerable
           FROM rev_paquets
          WHERE id = ?2 AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)",
    )
    .bind(user)
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or(AppError::NotFound)
}

/// Le paquet, si le compte peut le supprimer ou le déplacer : son créateur ou
/// le propriétaire de son espace (403 pour un autre membre, 404 hors de
/// l'espace). Lire, ajouter et modifier des fiches, comme renommer le paquet,
/// restent à tous les membres. Un créateur qui a quitté l'espace n'y lit plus
/// rien : le propriétaire garde la main.
pub async fn gerer(db: &SqlitePool, user: i64, id: i64) -> AppResult<PaquetBase> {
    let paquet = paquet_de(db, user, id).await?;
    if paquet.gerable == 1 {
        Ok(paquet)
    } else {
        Err(AppError::Forbidden)
    }
}

/// Une fiche, avec la progression du compte (jamais celle d'un autre).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Carte {
    pub id: i64,
    pub paquet_id: i64,
    pub space_id: i64,
    pub question: String,
    pub reponse: String,
    /// `None` : fiche nouvelle pour ce compte.
    pub etape: Option<i64>,
    pub echeance: Option<String>,
}

const CARTES: &str =
    "SELECT c.id, c.paquet_id, p.space_id, c.question, c.reponse, g.etape, g.echeance
    FROM rev_cartes c
    JOIN rev_paquets p ON p.id = c.paquet_id
    LEFT JOIN rev_progres g ON g.carte_id = c.id AND g.user_id = ?1
    WHERE p.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)";

/// La fiche si le compte lit son espace, sinon 404.
pub async fn carte_de(db: &SqlitePool, user: i64, id: i64) -> AppResult<Carte> {
    sqlx::query_as(&format!("{CARTES} AND c.id = ?2"))
        .bind(user)
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or(AppError::NotFound)
}

/// Les fiches d'un paquet (l'accès est vérifié par l'appelant, `paquet_de`).
pub async fn cartes_du_paquet(db: &SqlitePool, user: i64, paquet: i64) -> AppResult<Vec<Carte>> {
    Ok(
        sqlx::query_as(&format!("{CARTES} AND c.paquet_id = ?2 ORDER BY c.id"))
            .bind(user)
            .bind(paquet)
            .fetch_all(db)
            .await?,
    )
}

// ---------------------------------------------------------------------
// Paquets
// ---------------------------------------------------------------------

/// Un paquet de la liste, avec ce qu'il y a à revoir pour le compte.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Paquet {
    pub id: i64,
    pub space_id: i64,
    pub nom: String,
    pub total: i64,
    /// Fiches échues.
    pub dues: i64,
    /// Fiches jamais vues par ce compte.
    pub nouvelles: i64,
    /// 1 : le compte peut supprimer ou déplacer le paquet (voir [`gerer`]).
    pub gerable: i64,
}

/// Les paquets de l'espace `scope`, ou de tous les espaces visibles (hors
/// archivés, et hors ceux où le compte a masqué Révisions) si `scope` est `None`, avec le compte à revoir de ce compte.
pub async fn paquets(
    db: &SqlitePool,
    user: i64,
    scope: Option<i64>,
    jour: NaiveDate,
) -> AppResult<Vec<Paquet>> {
    Ok(sqlx::query_as(
        "SELECT p.id, p.space_id, p.nom,
                (SELECT count(*) FROM rev_cartes c WHERE c.paquet_id = p.id) AS total,
                (SELECT count(*) FROM rev_cartes c
                   JOIN rev_progres g ON g.carte_id = c.id AND g.user_id = ?1
                  WHERE c.paquet_id = p.id AND g.echeance <= ?3) AS dues,
                (SELECT count(*) FROM rev_cartes c
                  WHERE c.paquet_id = p.id
                    AND NOT EXISTS (SELECT 1 FROM rev_progres g
                                     WHERE g.carte_id = c.id AND g.user_id = ?1)) AS nouvelles,
                (coalesce(p.created_by, 0) = ?1
                 OR p.space_id IN (SELECT id FROM spaces WHERE user_id = ?1)) AS gerable
           FROM rev_paquets p
          WHERE p.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
            AND (?2 IS NULL AND p.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL)
                            AND p.space_id NOT IN (SELECT space_id FROM space_tools
                                                    WHERE user_id = ?1 AND tool = 'revisions' AND NOT shown)
                 OR p.space_id = ?2)
          ORDER BY p.nom COLLATE NOCASE, p.id",
    )
    .bind(user)
    .bind(scope)
    .bind(iso(jour))
    .fetch_all(db)
    .await?)
}

pub async fn creer_paquet(db: &SqlitePool, user: i64, espace: i64, nom: &str) -> AppResult<i64> {
    acces_espace(db, user, espace).await?;
    let nom = nom_paquet(nom)?;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM rev_paquets WHERE space_id = ?")
        .bind(espace)
        .fetch_one(db)
        .await?;
    if n >= PAQUETS_PAR_ESPACE {
        return Err(AppError::BadRequest(format!(
            "{PAQUETS_PAR_ESPACE} paquets au plus par espace."
        )));
    }
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO rev_paquets (space_id, created_by, nom, created_at)
         VALUES (?, ?, ?, ?) RETURNING id",
    )
    .bind(espace)
    .bind(user)
    .bind(&nom)
    .bind(time::now())
    .fetch_one(db)
    .await
    .map_err(nom_pris)?;
    tracing::info!("révisions : paquet créé");
    Ok(id)
}

pub async fn renommer_paquet(db: &SqlitePool, user: i64, id: i64, nom: &str) -> AppResult<()> {
    paquet_de(db, user, id).await?;
    let nom = nom_paquet(nom)?;
    sqlx::query("UPDATE rev_paquets SET nom = ? WHERE id = ?")
        .bind(&nom)
        .bind(id)
        .execute(db)
        .await
        .map_err(nom_pris)?;
    Ok(())
}

/// Supprime le paquet, ses fiches et la progression de tous ses membres
/// (cascade). Réservé à son créateur et au propriétaire de l'espace (`gerer`).
/// Définitif : la corbeille ne couvre pas les fiches.
pub async fn supprimer_paquet(db: &SqlitePool, user: i64, id: i64) -> AppResult<()> {
    gerer(db, user, id).await?;
    sqlx::query("DELETE FROM rev_paquets WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    tracing::info!("révisions : paquet supprimé");
    Ok(())
}

/// Range le paquet dans un autre espace du compte : c'est ainsi qu'on le
/// partage (ou qu'on cesse de le partager). Réservé à son créateur et au
/// propriétaire de l'espace (`gerer`). Les membres de l'ancien espace qui
/// n'ont pas accès au nouveau ne le voient plus.
pub async fn deplacer_paquet(db: &SqlitePool, user: i64, id: i64, espace: i64) -> AppResult<()> {
    let paquet = gerer(db, user, id).await?;
    acces_espace(db, user, espace).await?;
    if paquet.space_id == espace {
        return Ok(());
    }
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM rev_paquets WHERE space_id = ?")
        .bind(espace)
        .fetch_one(db)
        .await?;
    if n >= PAQUETS_PAR_ESPACE {
        return Err(AppError::BadRequest(format!(
            "{PAQUETS_PAR_ESPACE} paquets au plus par espace."
        )));
    }
    sqlx::query("UPDATE rev_paquets SET space_id = ? WHERE id = ?")
        .bind(espace)
        .bind(id)
        .execute(db)
        .await
        .map_err(nom_pris)?;
    Ok(())
}

// ---------------------------------------------------------------------
// Fiches
// ---------------------------------------------------------------------

/// Le paquet et le compte peuvent encore recevoir `en_plus` fiches. La limite
/// du compte ne compte que les fiches qu'il a créées (`created_by`, déjà gardé
/// en base) et qu'il peut encore lire : les fiches des autres membres d'un
/// espace partagé n'usent pas sa place.
async fn place_pour(db: &SqlitePool, user: i64, paquet: i64, en_plus: usize) -> AppResult<()> {
    let dans_paquet: i64 =
        sqlx::query_scalar("SELECT count(*) FROM rev_cartes WHERE paquet_id = ?")
            .bind(paquet)
            .fetch_one(db)
            .await?;
    let en_plus = i64::try_from(en_plus).unwrap_or(i64::MAX);
    if dans_paquet.saturating_add(en_plus) > CARTES_PAR_PAQUET {
        return Err(AppError::BadRequest(format!(
            "{CARTES_PAR_PAQUET} fiches au plus par paquet."
        )));
    }
    let du_compte: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM rev_cartes c JOIN rev_paquets p ON p.id = c.paquet_id
          WHERE c.created_by = ?1
            AND p.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)",
    )
    .bind(user)
    .fetch_one(db)
    .await?;
    if du_compte.saturating_add(en_plus) > CARTES_PAR_COMPTE {
        return Err(AppError::BadRequest(format!(
            "{CARTES_PAR_COMPTE} fiches au plus par compte."
        )));
    }
    Ok(())
}

pub async fn ajouter_carte(
    db: &SqlitePool,
    user: i64,
    paquet: i64,
    q: &str,
    r: &str,
) -> AppResult<i64> {
    paquet_de(db, user, paquet).await?;
    let (q, r) = (question(q)?, reponse(r)?);
    place_pour(db, user, paquet, 1).await?;
    let now = time::now();
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO rev_cartes (paquet_id, question, reponse, created_by, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(paquet)
    .bind(&q)
    .bind(&r)
    .bind(user)
    .bind(now)
    .bind(now)
    .fetch_one(db)
    .await?;
    tracing::info!(
        caracteres = q.chars().count() + r.chars().count(),
        "révisions : fiche créée"
    );
    Ok(id)
}

pub async fn modifier_carte(
    db: &SqlitePool,
    user: i64,
    id: i64,
    q: &str,
    r: &str,
) -> AppResult<()> {
    carte_de(db, user, id).await?;
    let (q, r) = (question(q)?, reponse(r)?);
    sqlx::query("UPDATE rev_cartes SET question = ?, reponse = ?, updated_at = ? WHERE id = ?")
        .bind(&q)
        .bind(&r)
        .bind(time::now())
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn supprimer_carte(db: &SqlitePool, user: i64, id: i64) -> AppResult<()> {
    carte_de(db, user, id).await?;
    sqlx::query("DELETE FROM rev_cartes WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

// ---------------------------------------------------------------------
// Import et export
// ---------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
pub struct Importe {
    pub creees: usize,
    pub doublons: usize,
}

/// Importe un texte `question;réponse` (voir `csv`) : tout ou rien. Une ligne
/// refusée n'écrit rien et l'erreur les nomme ; une question déjà dans le
/// paquet (casse et espaces ignorés) est ignorée et comptée.
pub async fn importer(db: &SqlitePool, user: i64, paquet: i64, texte: &str) -> AppResult<Importe> {
    paquet_de(db, user, paquet).await?;
    let lignes = csv::analyser(texte).map_err(AppError::BadRequest)?;
    let mut connues: HashSet<String> =
        sqlx::query_scalar::<_, String>("SELECT question FROM rev_cartes WHERE paquet_id = ?")
            .bind(paquet)
            .fetch_all(db)
            .await?
            .iter()
            .map(|q| normalisee(q))
            .collect();
    let mut nouvelles = Vec::new();
    let mut doublons = 0;
    for (q, r) in lignes {
        if connues.insert(normalisee(&q)) {
            nouvelles.push((q, r));
        } else {
            doublons += 1;
        }
    }
    place_pour(db, user, paquet, nouvelles.len()).await?;
    let now = time::now();
    let mut tx = db.begin().await?;
    for (q, r) in &nouvelles {
        sqlx::query(
            "INSERT INTO rev_cartes (paquet_id, question, reponse, created_by, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(paquet)
        .bind(q)
        .bind(r)
        .bind(user)
        .bind(now)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    tracing::info!(creees = nouvelles.len(), doublons, "révisions : import");
    Ok(Importe {
        creees: nouvelles.len(),
        doublons,
    })
}

/// Le paquet en CSV (`question;réponse`), que l'import relit à l'identique.
pub async fn exporter(db: &SqlitePool, user: i64, paquet: i64) -> AppResult<(String, String)> {
    let base = paquet_de(db, user, paquet).await?;
    let cartes = cartes_du_paquet(db, user, paquet).await?;
    Ok((base.nom, csv::ecrire(&cartes)))
}

/// Une ligne de `revisions.csv` dans l'export du compte.
#[derive(Debug, sqlx::FromRow)]
pub struct LigneExport {
    pub espace: String,
    pub paquet: String,
    pub question: String,
    pub reponse: String,
    pub etape: Option<i64>,
    pub echeance: Option<String>,
}

/// Les fiches des espaces dont le compte est propriétaire (comme les notes et
/// les tâches de l'export : pas les espaces rejoints), avec sa progression.
pub async fn export_compte(db: &SqlitePool, user: i64) -> Result<Vec<LigneExport>, sqlx::Error> {
    sqlx::query_as(
        "SELECT s.name AS espace, p.nom AS paquet, c.question, c.reponse, g.etape, g.echeance
           FROM rev_cartes c
           JOIN rev_paquets p ON p.id = c.paquet_id
           JOIN spaces s ON s.id = p.space_id
           LEFT JOIN rev_progres g ON g.carte_id = c.id AND g.user_id = ?1
          WHERE s.user_id = ?1 AND s.trash_of IS NULL AND s.deleted_at IS NULL
          ORDER BY s.id, p.nom COLLATE NOCASE, c.id",
    )
    .bind(user)
    .fetch_all(db)
    .await
}

// ---------------------------------------------------------------------
// Séance
// ---------------------------------------------------------------------

/// Une fiche de la séance.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct CarteSeance {
    pub id: i64,
    pub paquet: String,
    pub question: String,
    pub reponse: String,
    /// `derniere_reponse_a` tel qu'il est affiché (0 : jamais répondue) : le
    /// formulaire le renvoie, et deux envois identiques n'avancent qu'une fois.
    pub vu: i64,
    /// 1 : ratée aujourd'hui, elle repasse après toutes les autres.
    pub ratee: i64,
}

#[derive(Debug)]
pub struct Seance {
    /// Fiches échues.
    pub dues: i64,
    /// Fiches nouvelles qu'on proposera aujourd'hui (plafond de 20 par jour).
    pub nouvelles: i64,
    /// Les prochaines fiches, dans l'ordre, `PAR_SEANCE` au plus.
    pub file: Vec<CarteSeance>,
}

impl Seance {
    pub fn a_revoir(&self) -> i64 {
        self.dues + self.nouvelles
    }
}

/// Les fiches visibles du compte avec sa progression (`g`, vide pour une
/// nouvelle). `?2` : l'espace, ou `NULL` pour tous les espaces non archivés
/// où Révisions n'est pas masqué.
const VISIBLES: &str = "FROM rev_cartes c
    JOIN rev_paquets p ON p.id = c.paquet_id
    LEFT JOIN rev_progres g ON g.carte_id = c.id AND g.user_id = ?1
    WHERE p.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
      AND (?2 IS NULL AND p.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL)
                      AND p.space_id NOT IN (SELECT space_id FROM space_tools
                                              WHERE user_id = ?1 AND tool = 'revisions' AND NOT shown)
           OR p.space_id = ?2)";

/// Combien de fiches nouvelles la séance peut encore proposer aujourd'hui.
pub async fn place_du_jour(db: &SqlitePool, user: i64, jour: NaiveDate) -> AppResult<i64> {
    let vues: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM rev_progres WHERE user_id = ? AND premiere_vue_le = ?",
    )
    .bind(user)
    .bind(iso(jour))
    .fetch_one(db)
    .await?;
    Ok((NOUVELLES_PAR_JOUR - vues).max(0))
}

/// La séance du jour : les fiches échues (les plus anciennes d'abord), puis
/// les nouvelles dans la limite du jour, puis celles qu'on vient de rater.
pub async fn seance(
    db: &SqlitePool,
    user: i64,
    scope: Option<i64>,
    jour: NaiveDate,
) -> AppResult<Seance> {
    let limite = i64::try_from(PAR_SEANCE).unwrap_or(i64::MAX);
    let place = place_du_jour(db, user, jour).await?;
    let jour = iso(jour);

    let dues: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*) {VISIBLES} AND g.carte_id IS NOT NULL AND g.echeance <= ?3"
    ))
    .bind(user)
    .bind(scope)
    .bind(&jour)
    .fetch_one(db)
    .await?;
    let neuves: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*) {VISIBLES} AND g.carte_id IS NULL"
    ))
    .bind(user)
    .bind(scope)
    .fetch_one(db)
    .await?;

    let echues: Vec<CarteSeance> = sqlx::query_as(&format!(
        "SELECT c.id, p.nom AS paquet, c.question, c.reponse, g.derniere_reponse_a AS vu,
                CASE WHEN g.etape = 0 AND g.echeance = ?3 THEN 1 ELSE 0 END AS ratee
         {VISIBLES} AND g.carte_id IS NOT NULL AND g.echeance <= ?3
         ORDER BY ratee, g.echeance, g.etape, g.derniere_reponse_a, c.id
         LIMIT ?4"
    ))
    .bind(user)
    .bind(scope)
    .bind(&jour)
    .bind(limite)
    .fetch_all(db)
    .await?;
    let nouvelles: Vec<CarteSeance> = sqlx::query_as(&format!(
        "SELECT c.id, p.nom AS paquet, c.question, c.reponse, 0 AS vu, 0 AS ratee
         {VISIBLES} AND g.carte_id IS NULL
         ORDER BY c.id
         LIMIT ?3"
    ))
    .bind(user)
    .bind(scope)
    .bind(place.min(limite))
    .fetch_all(db)
    .await?;

    let (ratees, mut file): (Vec<_>, Vec<_>) = echues.into_iter().partition(|c| c.ratee == 1);
    file.extend(nouvelles);
    file.extend(ratees);
    file.truncate(PAR_SEANCE);
    Ok(Seance {
        dues,
        nouvelles: neuves.min(place),
        file,
    })
}

/// Le jour de la plus proche échéance après aujourd'hui, et combien de fiches
/// y tombent : « demain : 7 fiches ».
pub async fn prochaine_echeance(
    db: &SqlitePool,
    user: i64,
    scope: Option<i64>,
    jour: NaiveDate,
) -> AppResult<Option<(NaiveDate, i64)>> {
    let ligne: Option<(String, i64)> = sqlx::query_as(&format!(
        "SELECT g.echeance, count(*) {VISIBLES} AND g.echeance > ?3
         GROUP BY g.echeance ORDER BY g.echeance LIMIT 1"
    ))
    .bind(user)
    .bind(scope)
    .bind(iso(jour))
    .fetch_optional(db)
    .await?;
    Ok(ligne.and_then(|(jour, n)| {
        NaiveDate::parse_from_str(&jour, "%Y-%m-%d")
            .ok()
            .map(|jour| (jour, n))
    }))
}

/// Enregistre une réponse. Vrai si elle compte ; faux si la fiche avait déjà
/// été répondue depuis ce que l'écran affichait (`vu`) : un double appui, ou
/// la même réponse envoyée de deux onglets, n'avance la fiche qu'une fois.
pub async fn repondre(
    db: &SqlitePool,
    user: i64,
    carte: i64,
    sait: bool,
    vu: i64,
    jour: NaiveDate,
    maintenant: i64,
) -> AppResult<bool> {
    carte_de(db, user, carte).await?;
    let actuelle: Option<i64> =
        sqlx::query_scalar("SELECT etape FROM rev_progres WHERE user_id = ? AND carte_id = ?")
            .bind(user)
            .bind(carte)
            .fetch_optional(db)
            .await?;
    let avant = u8::try_from(actuelle.unwrap_or(0)).unwrap_or(0);
    let (etape, echeance) = suivant(avant, sait, jour);
    let (bonnes, ratees) = (i64::from(sait), i64::from(!sait));
    let touchees = if actuelle.is_none() {
        sqlx::query(
            "INSERT OR IGNORE INTO rev_progres
               (user_id, carte_id, etape, echeance, premiere_vue_le, derniere_reponse_a, bonnes, ratees)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(user)
        .bind(carte)
        .bind(i64::from(etape))
        .bind(iso(echeance))
        .bind(iso(jour))
        .bind(maintenant)
        .bind(bonnes)
        .bind(ratees)
        .execute(db)
        .await?
        .rows_affected()
    } else {
        sqlx::query(
            "UPDATE rev_progres
                SET etape = ?, echeance = ?, derniere_reponse_a = ?,
                    bonnes = bonnes + ?, ratees = ratees + ?
              WHERE user_id = ? AND carte_id = ? AND derniere_reponse_a = ?",
        )
        .bind(i64::from(etape))
        .bind(iso(echeance))
        .bind(maintenant)
        .bind(bonnes)
        .bind(ratees)
        .bind(user)
        .bind(carte)
        .bind(vu)
        .execute(db)
        .await?
        .rows_affected()
    };
    Ok(touchees == 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn jour(a: i32, m: u32, j: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(a, m, j).unwrap()
    }

    #[test]
    fn les_cinq_intervalles() {
        let j = jour(2026, 12, 22);
        assert_eq!(suivant(0, true, j), (1, jour(2026, 12, 23)));
        assert_eq!(suivant(1, true, j), (2, jour(2026, 12, 25)));
        assert_eq!(suivant(2, true, j), (3, jour(2026, 12, 29)));
        assert_eq!(suivant(3, true, j), (4, jour(2027, 1, 5)));
        assert_eq!(suivant(4, true, j), (5, jour(2027, 1, 21)));
        // Après l'étape 5, la fiche reste à 30 jours.
        assert_eq!(suivant(5, true, j), (5, jour(2027, 1, 21)));
    }

    #[test]
    fn rater_revient_a_zero_et_reste_due_aujourd_hui() {
        let j = jour(2026, 12, 22);
        for etape in 0..=5 {
            assert_eq!(suivant(etape, false, j), (0, j));
        }
    }

    #[test]
    fn fins_de_mois_et_d_annee() {
        assert_eq!(suivant(0, true, jour(2026, 12, 31)).1, jour(2027, 1, 1));
        assert_eq!(suivant(4, true, jour(2026, 12, 15)).1, jour(2027, 1, 14));
        // 2028 est bissextile.
        assert_eq!(suivant(2, true, jour(2028, 2, 23)).1, jour(2028, 3, 1));
    }

    #[test]
    fn un_changement_d_heure_ne_decale_rien() {
        // Nuit du 28 au 29 mars 2026 (heure d'été) : un jour reste un jour.
        assert_eq!(suivant(0, true, jour(2026, 3, 28)).1, jour(2026, 3, 29));
        assert_eq!(suivant(1, true, jour(2026, 3, 27)).1, jour(2026, 3, 30));
        // Nuit du 24 au 25 octobre 2026 (retour à l'heure d'hiver).
        assert_eq!(suivant(0, true, jour(2026, 10, 24)).1, jour(2026, 10, 25));
        assert_eq!(suivant(1, true, jour(2026, 10, 23)).1, jour(2026, 10, 26));
    }

    #[test]
    fn le_jour_est_celui_de_paris() {
        // 23 h 30 UTC le 22 décembre : il est 0 h 30 le 23 à Paris.
        let tard = chrono::Utc
            .with_ymd_and_hms(2026, 12, 22, 23, 30, 0)
            .unwrap()
            .timestamp();
        assert_eq!(time::paris_date(tard), jour(2026, 12, 23));
        // 22 h 30 UTC le 27 juin : 0 h 30 le 28 (heure d'été).
        let ete = chrono::Utc
            .with_ymd_and_hms(2026, 6, 27, 22, 30, 0)
            .unwrap()
            .timestamp();
        assert_eq!(time::paris_date(ete), jour(2026, 6, 28));
    }

    #[test]
    fn un_champ_dit_son_nom_et_sa_limite() {
        let trop = "x".repeat(QUESTION_MAX + 1);
        let e = question(&trop).unwrap_err();
        assert!(
            matches!(&e, AppError::BadRequest(m) if m.contains("Question") && m.contains("500"))
        );
        assert!(matches!(reponse("  "), Err(AppError::BadRequest(m)) if m.contains("Réponse")));
        assert!(nom_paquet("Réseaux\nSQL").is_err());
        assert_eq!(question("  a\r\nb ").unwrap(), "a\nb");
    }

    #[test]
    fn les_doublons_ignorent_casse_et_espaces() {
        assert_eq!(
            normalisee("  Le  VLAN\tisole ?"),
            normalisee("le vlan isole ?")
        );
    }
}
