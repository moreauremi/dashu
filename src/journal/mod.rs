//! Journal d'alternance (SPEC, « Journal d'alternance ») : une page par jour,
//! trois champs (ce que j'ai fait, ce que j'ai appris, ce qui a coincé), une
//! vue de la semaine et une sortie en Markdown ou en PDF pour le rapport.
//!
//! C'est un module que chaque compte allume lui-même (Réglages › Modules,
//! `actif_par_defaut: false` dans le registre) : tant qu'il ne l'a pas fait,
//! le middleware répond 404 à toute adresse en `/journal` (`module_of_path`),
//! donc aucune page n'a de garde propre. Les données sont **personnelles** :
//! la clé d'une ligne est `(user_id de la session, jour)`, aucun identifiant de
//! ligne ne figure dans une adresse, et chaque requête filtre sur `user_id`.
//! Éteindre le module ne touche pas aux lignes ; elles partent avec le compte
//! (`ON DELETE CASCADE`) et figurent dans l'export du compte.
//!
//! Le texte est du texte brut, échappé par askama à l'affichage. Jamais de
//! contenu dans les journaux : seulement le compte et la taille.

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::Response;
use chrono::{Datelike, Duration, NaiveDate};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::registry;
use crate::time;
use crate::web::{self, AppError, AppResult, see_other};

pub mod export;

/// Longueur d'un champ, en caractères.
const CHAMP_MAX: usize = 2000;
/// Le plus ancien jour accepté.
const PREMIER_JOUR: (i32, u32, u32) = (2020, 1, 1);
/// Durée d'une sortie, en jours.
const PERIODE_MAX: i64 = 92;
/// Taille de l'aperçu d'un jour dans « Les 5 derniers jours ».
const APERCU_MAX: usize = 80;

/// Les lieux, dans l'ordre des puces : (valeur enregistrée, libellé).
const LIEUX: &[(&str, &str)] = &[
    ("entreprise", "Entreprise"),
    ("ecole", "École"),
    ("autre", "Autre"),
];

/// Un jour du journal, tel qu'il est enregistré.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Jour {
    pub jour: String,
    pub lieu: String,
    pub missions: String,
    pub appris: String,
    pub difficultes: String,
}

impl Jour {
    fn vide(jour: NaiveDate) -> Self {
        Self {
            jour: iso(jour),
            lieu: LIEUX[0].0.to_string(),
            missions: String::new(),
            appris: String::new(),
            difficultes: String::new(),
        }
    }

    /// Le libellé du lieu (« École »).
    pub fn lieu_libelle(&self) -> &'static str {
        LIEUX
            .iter()
            .find(|(v, _)| *v == self.lieu)
            .map_or("Autre", |(_, l)| l)
    }
}

fn iso(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

fn aujourdhui() -> NaiveDate {
    time::paris_date(time::now())
}

fn premier_jour() -> NaiveDate {
    NaiveDate::from_ymd_opt(PREMIER_JOUR.0, PREMIER_JOUR.1, PREMIER_JOUR.2).expect("date fixe")
}

/// Un jour « AAAA-MM-JJ » à l'écriture exacte (une seule adresse par jour),
/// pas avant le premier jour accepté.
fn lire_jour(brut: &str) -> Option<NaiveDate> {
    let jour = NaiveDate::parse_from_str(brut, "%Y-%m-%d").ok()?;
    (iso(jour) == brut && jour >= premier_jour()).then_some(jour)
}

/// Le jour d'une adresse : 404 s'il est invalide, refus clair s'il est futur.
fn jour_ecrivable(brut: &str) -> AppResult<NaiveDate> {
    let jour = lire_jour(brut).ok_or(AppError::NotFound)?;
    if jour > aujourdhui() {
        return Err(AppError::BadRequest("Pas de journal à l'avance.".into()));
    }
    Ok(jour)
}

// ---------------------------------------------------------------------
// Saisie
// ---------------------------------------------------------------------

#[derive(Deserialize)]
pub struct JourForm {
    #[serde(default)]
    lieu: String,
    #[serde(default)]
    missions: String,
    #[serde(default)]
    appris: String,
    #[serde(default)]
    difficultes: String,
}

/// Un champ vérifié : retours à la ligne unifiés, espaces de bord retirés,
/// aucun caractère de contrôle sauf le retour à la ligne, 2 000 caractères au
/// plus. L'erreur dit le champ et la limite.
fn champ(nom: &str, brut: &str) -> Result<String, String> {
    let texte = brut.replace("\r\n", "\n");
    let texte = texte.trim();
    if texte.chars().any(|c| c.is_control() && c != '\n') {
        return Err(format!("« {nom} » : caractères de contrôle refusés."));
    }
    if texte.chars().count() > CHAMP_MAX {
        return Err(format!("« {nom} » : {CHAMP_MAX} caractères au plus."));
    }
    Ok(texte.to_string())
}

/// La saisie d'un jour, vérifiée. `None` pour les trois champs vides : le
/// jour s'efface.
fn verifier(form: &JourForm) -> Result<Option<Jour>, String> {
    let lieu = LIEUX
        .iter()
        .find(|(v, _)| *v == form.lieu)
        .map(|(v, _)| *v)
        .ok_or_else(|| "Lieu inconnu : entreprise, école ou autre.".to_string())?;
    let missions = champ("Ce que j'ai fait", &form.missions)?;
    let appris = champ("Ce que j'ai appris", &form.appris)?;
    let difficultes = champ("Ce qui a coincé", &form.difficultes)?;
    if missions.is_empty() && appris.is_empty() && difficultes.is_empty() {
        return Ok(None);
    }
    Ok(Some(Jour {
        jour: String::new(),
        lieu: lieu.to_string(),
        missions,
        appris,
        difficultes,
    }))
}

// ---------------------------------------------------------------------
// Base
// ---------------------------------------------------------------------

// raccourci : sqlx::query_as sans macro, pas de vérification à la compilation ;
// à passer en query! (et régénérer .sqlx/) si le module grossit.
const COLONNES: &str = "jour, lieu, missions, appris, difficultes";

async fn lire(db: &SqlitePool, user: i64, jour: NaiveDate) -> Result<Option<Jour>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {COLONNES} FROM journal_jours WHERE user_id = ? AND jour = ?"
    ))
    .bind(user)
    .bind(iso(jour))
    .fetch_optional(db)
    .await
}

/// Les jours remplis de `du` à `au` inclus, du plus ancien au plus récent.
pub(crate) async fn periode(
    db: &SqlitePool,
    user: i64,
    du: NaiveDate,
    au: NaiveDate,
) -> Result<Vec<Jour>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {COLONNES} FROM journal_jours
         WHERE user_id = ? AND jour >= ? AND jour <= ? ORDER BY jour"
    ))
    .bind(user)
    .bind(iso(du))
    .bind(iso(au))
    .fetch_all(db)
    .await
}

/// Tous les jours du compte (export du compte), du plus ancien au plus récent.
pub(crate) async fn tous(db: &SqlitePool, user: i64) -> Result<Vec<Jour>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {COLONNES} FROM journal_jours WHERE user_id = ? ORDER BY jour"
    ))
    .bind(user)
    .fetch_all(db)
    .await
}

async fn enregistrer(
    db: &SqlitePool,
    user: i64,
    jour: NaiveDate,
    saisie: &Jour,
) -> Result<(), sqlx::Error> {
    let now = time::now();
    sqlx::query(
        "INSERT INTO journal_jours
           (user_id, jour, lieu, missions, appris, difficultes, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (user_id, jour) DO UPDATE SET
           lieu = excluded.lieu, missions = excluded.missions, appris = excluded.appris,
           difficultes = excluded.difficultes, updated_at = excluded.updated_at",
    )
    .bind(user)
    .bind(iso(jour))
    .bind(&saisie.lieu)
    .bind(&saisie.missions)
    .bind(&saisie.appris)
    .bind(&saisie.difficultes)
    .bind(now)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

async fn effacer(db: &SqlitePool, user: i64, jour: NaiveDate) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM journal_jours WHERE user_id = ? AND jour = ?")
        .bind(user)
        .bind(iso(jour))
        .execute(db)
        .await?;
    Ok(())
}

/// Le compte a déjà écrit au moins un jour : l'avertissement de confidentialité
/// n'est plus montré en entier, mais en une ligne qui le rouvre.
async fn a_deja_ecrit(db: &SqlitePool, user: i64) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM journal_jours WHERE user_id = ?)")
        .bind(user)
        .fetch_one(db)
        .await
}

// ---------------------------------------------------------------------
// Page du jour
// ---------------------------------------------------------------------

/// Un jour dans « Les 5 derniers jours ».
struct Recent {
    href: String,
    date: String,
    apercu: String,
}

#[derive(Template)]
#[template(path = "journal/jour.html")]
struct JourPage {
    shell: Shell,
    entree: Jour,
    titre: String,
    /// Le même, pour la place étroite de l'en-tête du téléphone.
    titre_court: String,
    /// Page d'accueil du module (aujourd'hui) ou jour passé.
    aujourdhui: bool,
    existe: bool,
    precedent: Option<String>,
    suivant: Option<String>,
    semaine: String,
    lieux: &'static [(&'static str, &'static str)],
    recents: Vec<Recent>,
    deja_ecrit: bool,
}

/// Première ligne d'un texte, coupée à `APERCU_MAX` caractères.
fn apercu(texte: &str) -> String {
    let ligne = texte.lines().next().unwrap_or_default();
    if ligne.chars().count() > APERCU_MAX {
        let court: String = ligne.chars().take(APERCU_MAX).collect();
        format!("{court}…")
    } else {
        ligne.to_string()
    }
}

async fn page_jour(ctx: Ctx, state: &AppState, jour: NaiveDate) -> AppResult<Response> {
    if let Some(back) = registry::guard(&ctx, "journal").await? {
        return Ok(back);
    }
    let today = aujourdhui();
    let existant = lire(&state.db, ctx.user.id, jour).await?;
    let existe = existant.is_some();
    let recents = if jour == today {
        let rows: Vec<Jour> = sqlx::query_as(&format!(
            "SELECT {COLONNES} FROM journal_jours
             WHERE user_id = ? AND jour < ? ORDER BY jour DESC LIMIT 5"
        ))
        .bind(ctx.user.id)
        .bind(iso(today))
        .fetch_all(&state.db)
        .await?;
        rows.into_iter()
            .filter_map(|r| {
                let date = lire_jour(&r.jour)?;
                Some(Recent {
                    href: format!("/journal/{}", r.jour),
                    date: time::date_short(date),
                    apercu: apercu(&r.missions),
                })
            })
            .collect()
    } else {
        Vec::new()
    };
    let lien = |d: NaiveDate| format!("/journal/{}", iso(d));
    let precedent = (jour > premier_jour()).then(|| lien(jour - Duration::days(1)));
    let suivant = (jour < today).then(|| lien(jour + Duration::days(1)));
    Ok(web::html(JourPage {
        shell: ctx.shell("journal").await?,
        entree: existant.unwrap_or_else(|| Jour::vide(jour)),
        titre: time::date_long(jour),
        titre_court: jour_court(jour, today),
        aujourdhui: jour == today,
        existe,
        precedent,
        suivant,
        semaine: format!("/journal/semaine?date={}", iso(jour)),
        lieux: LIEUX,
        recents,
        deja_ecrit: a_deja_ecrit(&state.db, ctx.user.id).await?,
    }))
}

/// `GET /journal` : aujourd'hui et les 5 derniers jours.
pub async fn home(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    page_jour(ctx, &state, aujourdhui()).await
}

/// `GET /journal/{jour}` : un jour passé, avec le même formulaire.
pub async fn day(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(jour): Path<String>,
) -> AppResult<Response> {
    page_jour(ctx, &state, jour_ecrivable(&jour)?).await
}

/// `POST /journal/{jour}` : enregistre (ou efface, si les trois champs sont
/// vides). Deux envois du même jour font une seule ligne.
pub async fn save(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(jour): Path<String>,
    axum::Form(form): axum::Form<JourForm>,
) -> AppResult<Response> {
    let jour = jour_ecrivable(&jour)?;
    let saisie = verifier(&form).map_err(AppError::BadRequest)?;
    match saisie {
        Some(saisie) => {
            enregistrer(&state.db, ctx.user.id, jour, &saisie).await?;
            let taille = saisie.missions.chars().count()
                + saisie.appris.chars().count()
                + saisie.difficultes.chars().count();
            tracing::info!(caracteres = taille, "journal : jour enregistré");
            ctx.flash_ok("Enregistré").await?;
        }
        None => {
            effacer(&state.db, ctx.user.id, jour).await?;
            ctx.flash_ok("Jour vide : rien n'est gardé").await?;
        }
    }
    Ok(see_other(&format!("/journal/{}", iso(jour))))
}

/// `POST /journal/{jour}/supprimer`
pub async fn delete(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(jour): Path<String>,
) -> AppResult<Response> {
    let jour = lire_jour(&jour).ok_or(AppError::NotFound)?;
    effacer(&state.db, ctx.user.id, jour).await?;
    tracing::info!("journal : jour effacé");
    ctx.flash_ok("Jour effacé").await?;
    Ok(see_other("/journal"))
}

// ---------------------------------------------------------------------
// Vue semaine
// ---------------------------------------------------------------------

struct Carte {
    nom: String,
    href: String,
    jour: Option<Jour>,
    week_end: bool,
    /// On peut écrire ce jour (pas dans le futur).
    ecrivable: bool,
}

#[derive(Template)]
#[template(path = "journal/semaine.html")]
struct SemainePage {
    shell: Shell,
    titre: String,
    titre_court: String,
    remplis: usize,
    cartes: Vec<Carte>,
    precedente: String,
    suivante: String,
    du: String,
    au: String,
    mois_du: String,
    mois_au: String,
    pdf: bool,
    deja_ecrit: bool,
}

#[derive(Deserialize)]
pub struct DateQuery {
    date: Option<String>,
}

/// « mercredi 23 décembre », ou « 23 décembre 2025 » une autre année.
fn jour_court(jour: NaiveDate, today: NaiveDate) -> String {
    if jour.year() == today.year() {
        time::weekday_day_month(jour)
    } else {
        format!("{} {}", time::day_month(jour), jour.year())
    }
}

/// « du 21 au 27 décembre », ou « du 28 déc. au 3 janv. » sur deux mois.
fn semaine_courte(lundi: NaiveDate, dimanche: NaiveDate) -> String {
    if lundi.month() == dimanche.month() {
        titre_semaine(lundi, dimanche).replacen("Semaine ", "", 1)
    } else {
        format!(
            "du {} au {}",
            time::day_month_short(lundi),
            time::day_month_short(dimanche)
        )
    }
}

/// « 15 au 21 décembre » ; « 28 décembre au 3 janvier » à cheval sur deux mois.
fn titre_semaine(lundi: NaiveDate, dimanche: NaiveDate) -> String {
    if lundi.month() == dimanche.month() {
        let debut = time::day_month(lundi);
        let jour = debut.split(' ').next().unwrap_or_default();
        format!("Semaine du {jour} au {}", time::day_month(dimanche))
    } else {
        format!(
            "Semaine du {} au {}",
            time::day_month(lundi),
            time::day_month(dimanche)
        )
    }
}

/// `GET /journal/semaine?date=AAAA-MM-JJ` : lundi à dimanche, en lecture seule.
pub async fn week(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(query): Query<DateQuery>,
) -> AppResult<Response> {
    if let Some(back) = registry::guard(&ctx, "journal").await? {
        return Ok(back);
    }
    let today = aujourdhui();
    let date = match query.date.as_deref() {
        Some(brut) => lire_jour(brut).ok_or(AppError::NotFound)?,
        None => today,
    };
    let lundi = time::monday_of(date);
    let dimanche = lundi + Duration::days(6);
    let remplis = periode(&state.db, ctx.user.id, lundi, dimanche).await?;
    let cartes: Vec<Carte> = (0..7)
        .map(|i| {
            let d = lundi + Duration::days(i);
            Carte {
                nom: time::weekday_day_month(d),
                href: format!("/journal/{}", iso(d)),
                jour: remplis.iter().find(|r| r.jour == iso(d)).cloned(),
                week_end: i >= 5,
                ecrivable: d <= today,
            }
        })
        .collect();
    let lien = |d: NaiveDate| format!("/journal/semaine?date={}", iso(d));
    let debut_mois = today.with_day(1).unwrap_or(today);
    Ok(web::html(SemainePage {
        shell: ctx.shell("journal").await?,
        titre: titre_semaine(lundi, dimanche),
        titre_court: semaine_courte(lundi, dimanche),
        remplis: remplis.len(),
        cartes,
        precedente: lien(lundi - Duration::days(7)),
        suivante: lien(lundi + Duration::days(7)),
        du: iso(lundi),
        au: iso(dimanche),
        mois_du: iso(debut_mois),
        mois_au: iso(today),
        pdf: state.config.work_dir.is_some(),
        deja_ecrit: a_deja_ecrit(&state.db, ctx.user.id).await?,
    }))
}

// ---------------------------------------------------------------------
// Sortie : Markdown et PDF
// ---------------------------------------------------------------------

#[derive(Deserialize)]
pub struct PeriodeQuery {
    du: String,
    au: String,
}

/// La période demandée : deux jours valides, `du` avant `au`, 92 jours au plus.
fn lire_periode(query: &PeriodeQuery) -> AppResult<(NaiveDate, NaiveDate)> {
    let (du, au) = lire_jour(&query.du)
        .zip(lire_jour(&query.au))
        .ok_or_else(|| AppError::BadRequest("Dates invalides (AAAA-MM-JJ).".into()))?;
    if du > au {
        return Err(AppError::BadRequest("Le début vient après la fin.".into()));
    }
    if (au - du).num_days() + 1 > PERIODE_MAX {
        return Err(AppError::BadRequest(format!(
            "Période trop longue : {PERIODE_MAX} jours au plus."
        )));
    }
    Ok((du, au))
}

/// `GET /journal/export.md?du=&au=`
pub async fn export_md(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(query): Query<PeriodeQuery>,
) -> AppResult<Response> {
    let (du, au) = lire_periode(&query)?;
    let jours = periode(&state.db, ctx.user.id, du, au).await?;
    Ok(crate::notes::export::download(
        export::markdown(&jours, du, au).into_bytes(),
        "text/markdown; charset=utf-8",
        &crate::notes::export::file_name(&nom_export(du, au), "md"),
    ))
}

/// `GET /journal/export.pdf?du=&au=` : 404 sans service de conversion.
pub async fn export_pdf(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(query): Query<PeriodeQuery>,
) -> AppResult<Response> {
    if state.config.work_dir.is_none() {
        return Err(AppError::NotFound);
    }
    let (du, au) = lire_periode(&query)?;
    let jours = periode(&state.db, ctx.user.id, du, au).await?;
    let titre = nom_export(du, au);
    let source = crate::notes::export::pdf_source(
        &titre,
        &export::corps(&jours),
        &format!("{} {}", time::day_month(aujourdhui()), aujourdhui().year()),
        crate::notes::export::PdfOptions::default(),
    );
    let bytes = crate::tools::export_pdf(&state, source).await?;
    Ok(crate::notes::export::download(
        bytes,
        "application/pdf",
        &crate::notes::export::file_name(&titre, "pdf"),
    ))
}

/// « Journal d'alternance du 2026-12-15 au 2026-12-21 », nom du fichier compris.
fn nom_export(du: NaiveDate, au: NaiveDate) -> String {
    format!("Journal d'alternance {} au {}", iso(du), iso(au))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(lieu: &str, m: &str, a: &str, d: &str) -> JourForm {
        JourForm {
            lieu: lieu.into(),
            missions: m.into(),
            appris: a.into(),
            difficultes: d.into(),
        }
    }

    #[test]
    fn titres_courts_du_telephone() {
        let j = |s: &str| lire_jour(s).unwrap();
        let today = j("2026-12-23");
        assert_eq!(jour_court(today, today), "mercredi 23 décembre");
        assert_eq!(jour_court(j("2025-12-23"), today), "23 décembre 2025");
        let semaine = |s: &str| semaine_courte(j(s), j(s) + Duration::days(6));
        assert_eq!(semaine("2026-12-21"), "du 21 au 27 décembre");
        assert_eq!(semaine("2026-12-28"), "du 28 déc. au 3 janv.");
    }

    #[test]
    fn jours_valides() {
        assert!(lire_jour("2026-12-15").is_some());
        // Une seule écriture par jour, et pas avant 2020.
        for faux in [
            "2026-1-5",
            "2026-12-32",
            "15/12/2026",
            "2019-12-31",
            "",
            "semaine",
        ] {
            assert!(lire_jour(faux).is_none(), "{faux}");
        }
    }

    #[test]
    fn saisie_verifiee() {
        let ok = verifier(&form("ecole", " Un\r\ndeux ", "", ""))
            .unwrap()
            .unwrap();
        assert_eq!(
            (ok.lieu.as_str(), ok.missions.as_str()),
            ("ecole", "Un\ndeux")
        );
        // Trois champs vides : le jour s'efface.
        assert!(
            verifier(&form("entreprise", " ", "", "\n"))
                .unwrap()
                .is_none()
        );
        // Lieu : liste fermée.
        assert!(verifier(&form("lune", "x", "", "")).is_err());
        // 2 000 caractères (et non octets) passent, 2 001 sont refusés avec le nom du champ.
        assert!(verifier(&form("autre", &"é".repeat(2000), "", "")).is_ok());
        let err = verifier(&form("autre", "", &"a".repeat(2001), "")).unwrap_err();
        assert!(
            err.contains("Ce que j'ai appris") && err.contains("2000"),
            "{err}"
        );
        // Caractères de contrôle refusés, sauf le retour à la ligne.
        assert!(verifier(&form("autre", "a\u{0}b", "", "")).is_err());
        assert!(verifier(&form("autre", "a\tb", "", "")).is_err());
        assert!(verifier(&form("autre", "a\nb", "", "")).is_ok());
    }

    #[test]
    fn periode_limitee() {
        let q = |du: &str, au: &str| PeriodeQuery {
            du: du.into(),
            au: au.into(),
        };
        assert!(lire_periode(&q("2026-12-15", "2026-12-21")).is_ok());
        assert!(lire_periode(&q("2026-12-21", "2026-12-15")).is_err());
        assert!(lire_periode(&q("2026-01-01", "2026-04-03")).is_err()); // 93 jours
        assert!(lire_periode(&q("2026-01-01", "2026-04-02")).is_ok()); // 92 jours
        assert!(lire_periode(&q("2026-01-01", "n'importe quoi")).is_err());
    }

    #[test]
    fn apercu_et_semaine() {
        assert_eq!(apercu("Première\nSeconde"), "Première");
        assert_eq!(apercu(&"a".repeat(100)).chars().count(), APERCU_MAX + 1);
        let d = |j| NaiveDate::from_ymd_opt(2026, 12, j).unwrap();
        assert_eq!(titre_semaine(d(14), d(20)), "Semaine du 14 au 20 décembre");
        assert_eq!(
            titre_semaine(d(28), NaiveDate::from_ymd_opt(2027, 1, 3).unwrap()),
            "Semaine du 28 décembre au 3 janvier"
        );
    }
}
