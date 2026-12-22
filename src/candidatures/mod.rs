//! Candidatures (SPEC, « Candidatures ») : suivre un stage, une alternance ou
//! une école, de « À envoyer » à « Réponse ». Un tableau (le composant des
//! Tâches : mêmes classes, même `tasks.js`), une fiche par candidature, et
//! « À relancer cette semaine » : une candidature envoyée sans réponse depuis
//! 10 jours remonte en haut, avec un bouton qui crée la tâche de relance.
//!
//! Module que chaque compte allume lui-même (Réglages › Modules, éteint par
//! défaut) : tant qu'il ne l'a pas fait, le middleware répond 404 à toute
//! adresse en `/candidatures` (`module_of_path`). Les données sont
//! **personnelles** : au compte, jamais à un espace, donc jamais lisibles par
//! les membres d'un espace partagé ; chaque requête filtre sur `user_id`. Le
//! nom et l'adresse d'un recruteur sont des données d'un tiers : facultatifs,
//! effacés avec la candidature et avec le compte (`ON DELETE CASCADE`).
//!
//! Rien ne part vers une IA ni vers le réseau : le lien de l'offre est
//! seulement gardé et affiché. La tâche de relance et l'événement
//! d'entretien, eux, sont des tâches et des événements ordinaires, dans
//! l'espace que l'utilisateur choisit : le titre dit l'organisme, et les
//! membres de cet espace le voient (l'écran le dit).

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::Response;
use chrono::{Datelike, NaiveDate, NaiveTime};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::registry;
use crate::spaces::Space;
use crate::time;
use crate::web::{self, AppError, AppResult, see_other};

/// Les étapes, dans l'ordre des colonnes : (valeur enregistrée, libellé).
pub const ETAPES: &[(&str, &str)] = &[
    ("a_envoyer", "À envoyer"),
    ("envoyee", "Envoyée"),
    ("entretien", "Entretien"),
    ("reponse", "Réponse"),
];
/// Une candidature envoyée sans réponse depuis ce nombre de jours est à relancer.
pub const RELANCE_JOURS: i64 = 10;
/// Candidatures au plus par compte (le tableau les charge toutes).
const PAR_COMPTE_MAX: i64 = 300;
/// Fichiers joints au plus par candidature.
const FICHIERS_MAX: i64 = 5;
const NOM_MAX: usize = 120;
const LIEN_MAX: usize = 500;
const EMAIL_MAX: usize = 200;
const NOTE_MAX: usize = 2000;

/// Une candidature, telle qu'elle est enregistrée.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Candidature {
    pub id: i64,
    pub organisme: String,
    pub poste: String,
    pub lien: String,
    pub etape: String,
    pub envoye_le: Option<String>,
    pub entretien_le: Option<String>,
    pub entretien_a: Option<String>,
    pub reponse_le: Option<String>,
    pub relance_le: Option<String>,
    pub contact_nom: String,
    pub contact_email: String,
    pub note: String,
    pub created_at: i64,
}

const COLONNES: &str = "id, organisme, poste, lien, etape, envoye_le, entretien_le, entretien_a, \
                        reponse_le, relance_le, contact_nom, contact_email, note, created_at";

fn aujourdhui() -> NaiveDate {
    time::paris_date(time::now())
}

fn iso(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

fn lire_date(brut: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(brut, "%Y-%m-%d").ok()
}

/// Depuis combien de jours une candidature envoyée attend sa réponse, si
/// c'est assez pour la relancer. Le décompte part de la dernière relance
/// prévue, sinon de l'envoi, sinon de la création de la fiche.
pub fn jours_sans_reponse(c: &Candidature, aujourdhui: NaiveDate) -> Option<i64> {
    if c.etape != "envoyee" {
        return None;
    }
    let depuis = c
        .relance_le
        .as_deref()
        .or(c.envoye_le.as_deref())
        .and_then(lire_date)
        .unwrap_or_else(|| time::paris_date(c.created_at));
    let jours = (aujourdhui - depuis).num_days();
    (jours >= RELANCE_JOURS).then_some(jours)
}

// ---------------------------------------------------------------------
// Saisie
// ---------------------------------------------------------------------

/// Ce que le formulaire (ou l'API) envoie, avant vérification.
#[derive(Deserialize, Default)]
pub struct Saisie {
    #[serde(default)]
    pub organisme: String,
    #[serde(default)]
    pub poste: String,
    #[serde(default)]
    pub lien: String,
    #[serde(default)]
    pub etape: String,
    #[serde(default)]
    pub envoye_le: String,
    #[serde(default)]
    pub entretien_le: String,
    #[serde(default)]
    pub entretien_a: String,
    #[serde(default)]
    pub reponse_le: String,
    #[serde(default)]
    pub contact_nom: String,
    #[serde(default)]
    pub contact_email: String,
    #[serde(default)]
    pub note: String,
}

impl Saisie {
    /// La saisie qui redonne cette candidature (l'API la fusionne avec un changement).
    pub fn de(c: &Candidature) -> Self {
        let ou_vide = |v: &Option<String>| v.clone().unwrap_or_default();
        Self {
            organisme: c.organisme.clone(),
            poste: c.poste.clone(),
            lien: c.lien.clone(),
            etape: c.etape.clone(),
            envoye_le: ou_vide(&c.envoye_le),
            entretien_le: ou_vide(&c.entretien_le),
            entretien_a: ou_vide(&c.entretien_a),
            reponse_le: ou_vide(&c.reponse_le),
            contact_nom: c.contact_nom.clone(),
            contact_email: c.contact_email.clone(),
            note: c.note.clone(),
        }
    }
}

/// Une saisie vérifiée.
#[derive(Debug, PartialEq)]
pub struct Valide {
    pub organisme: String,
    pub poste: String,
    pub lien: String,
    pub etape: &'static str,
    pub envoye_le: Option<String>,
    pub entretien_le: Option<String>,
    pub entretien_a: Option<String>,
    pub reponse_le: Option<String>,
    pub contact_nom: String,
    pub contact_email: String,
    pub note: String,
}

/// Un texte vérifié : retours à la ligne unifiés, espaces de bord retirés,
/// aucun caractère de contrôle (sauf le retour à la ligne d'une note).
fn texte(nom: &str, brut: &str, max: usize, lignes: bool) -> Result<String, String> {
    let t = brut.replace("\r\n", "\n");
    let t = t.trim();
    if t.chars().any(|c| c.is_control() && !(lignes && c == '\n')) {
        return Err(format!("« {nom} » : caractères de contrôle refusés."));
    }
    if t.chars().count() > max {
        return Err(format!("« {nom} » : {max} caractères au plus."));
    }
    Ok(t.to_string())
}

/// Une adresse web : http ou https, sans espace (jamais `javascript:`).
fn lien(brut: &str) -> Result<String, String> {
    let l = texte("Lien de l'offre", brut, LIEN_MAX, false)?;
    if l.is_empty() {
        return Ok(l);
    }
    let bas = l.to_lowercase();
    let reste = bas
        .strip_prefix("https://")
        .or_else(|| bas.strip_prefix("http://"));
    if reste.is_none_or(str::is_empty) || l.chars().any(char::is_whitespace) {
        return Err(
            "« Lien de l'offre » : une adresse en http:// ou https://, sans espace.".into(),
        );
    }
    Ok(l)
}

/// Une adresse e-mail plausible (pas une vérification d'existence).
fn email(brut: &str) -> Result<String, String> {
    let e = texte("E-mail du contact", brut, EMAIL_MAX, false)?;
    if e.is_empty() {
        return Ok(e);
    }
    let ok = !e.chars().any(char::is_whitespace)
        && e.split_once('@').is_some_and(|(local, domaine)| {
            !local.is_empty()
                && !domaine.contains('@')
                && domaine.contains('.')
                && !domaine.starts_with('.')
                && !domaine.ends_with('.')
        });
    if ok {
        Ok(e)
    } else {
        Err("« E-mail du contact » : adresse invalide.".into())
    }
}

/// Un jour « AAAA-MM-JJ » à l'écriture exacte, entre 2020 et 2100, ou rien.
fn jour(nom: &str, brut: &str) -> Result<Option<String>, String> {
    let b = brut.trim();
    if b.is_empty() {
        return Ok(None);
    }
    match lire_date(b) {
        Some(d) if iso(d) == b && (2020..=2100).contains(&d.year()) => Ok(Some(b.to_string())),
        _ => Err(format!("« {nom} » : date invalide (AAAA-MM-JJ).")),
    }
}

/// Une heure « HH:MM » à l'écriture exacte, ou rien.
fn heure(brut: &str) -> Result<Option<String>, String> {
    let b = brut.trim();
    if b.is_empty() {
        return Ok(None);
    }
    match NaiveTime::parse_from_str(b, "%H:%M") {
        Ok(t) if t.format("%H:%M").to_string() == b => Ok(Some(b.to_string())),
        _ => Err("« Heure de l'entretien » : HH:MM.".into()),
    }
}

/// La saisie vérifiée. L'organisme est obligatoire ; l'heure d'entretien
/// demande un jour.
pub fn verifier(s: &Saisie) -> Result<Valide, String> {
    let organisme = texte("Organisme", &s.organisme, NOM_MAX, false)?;
    if organisme.is_empty() {
        return Err("Donne le nom de l'entreprise ou de l'école.".into());
    }
    let etape = if s.etape.is_empty() {
        ETAPES[0].0
    } else {
        ETAPES
            .iter()
            .find(|(v, _)| *v == s.etape)
            .map(|(v, _)| *v)
            .ok_or("Étape inconnue : à envoyer, envoyée, entretien ou réponse.")?
    };
    let entretien_le = jour("Jour de l'entretien", &s.entretien_le)?;
    let entretien_a = heure(&s.entretien_a)?;
    if entretien_a.is_some() && entretien_le.is_none() {
        return Err("Donne le jour de l'entretien avec son heure.".into());
    }
    Ok(Valide {
        organisme,
        poste: texte("Poste ou formation", &s.poste, NOM_MAX, false)?,
        lien: lien(&s.lien)?,
        etape,
        envoye_le: jour("Envoyée le", &s.envoye_le)?,
        entretien_le,
        entretien_a,
        reponse_le: jour("Réponse le", &s.reponse_le)?,
        contact_nom: texte("Nom du contact", &s.contact_nom, NOM_MAX, false)?,
        contact_email: email(&s.contact_email)?,
        note: texte("Note", &s.note, NOTE_MAX, true)?,
    })
}

/// Une étape avancée porte sa date : envoyée, elle a un jour d'envoi ;
/// répondue, un jour de réponse. Les dates saisies restent.
pub fn completer(v: &mut Valide, aujourdhui: &str) {
    if v.etape != "a_envoyer" && v.envoye_le.is_none() {
        v.envoye_le = Some(aujourdhui.to_string());
    }
    if v.etape == "reponse" && v.reponse_le.is_none() {
        v.reponse_le = Some(aujourdhui.to_string());
    }
}

// ---------------------------------------------------------------------
// Base
// ---------------------------------------------------------------------

// raccourci : sqlx::query sans macro, pas de vérification à la compilation
// (comme le Journal) ; à passer en query! et régénérer .sqlx/ si le module grossit.

/// Toutes les candidatures du compte.
pub(crate) async fn toutes(db: &SqlitePool, user: i64) -> Result<Vec<Candidature>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {COLONNES} FROM cand_candidatures WHERE user_id = ? ORDER BY created_at DESC, id DESC"
    ))
    .bind(user)
    .fetch_all(db)
    .await
}

pub(crate) async fn une(
    db: &SqlitePool,
    user: i64,
    id: i64,
) -> Result<Option<Candidature>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {COLONNES} FROM cand_candidatures WHERE id = ? AND user_id = ?"
    ))
    .bind(id)
    .bind(user)
    .fetch_optional(db)
    .await
}

/// La candidature du compte, ou 404 (même réponse pour celle d'un autre).
async fn possedee(db: &SqlitePool, user: i64, id: i64) -> AppResult<Candidature> {
    une(db, user, id).await?.ok_or(AppError::NotFound)
}

/// Crée la candidature ; refuse au-delà de `PAR_COMPTE_MAX`.
pub(crate) async fn creer(db: &SqlitePool, user: i64, v: &Valide) -> AppResult<i64> {
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM cand_candidatures WHERE user_id = ?")
        .bind(user)
        .fetch_one(db)
        .await?;
    if n >= PAR_COMPTE_MAX {
        return Err(AppError::BadRequest(format!(
            "{PAR_COMPTE_MAX} candidatures au plus : efface les plus anciennes."
        )));
    }
    let now = time::now();
    let id = sqlx::query(
        "INSERT INTO cand_candidatures
           (user_id, organisme, poste, lien, etape, envoye_le, entretien_le, entretien_a,
            reponse_le, contact_nom, contact_email, note, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(user)
    .bind(&v.organisme)
    .bind(&v.poste)
    .bind(&v.lien)
    .bind(v.etape)
    .bind(&v.envoye_le)
    .bind(&v.entretien_le)
    .bind(&v.entretien_a)
    .bind(&v.reponse_le)
    .bind(&v.contact_nom)
    .bind(&v.contact_email)
    .bind(&v.note)
    .bind(now)
    .bind(now)
    .execute(db)
    .await?
    .last_insert_rowid();
    Ok(id)
}

/// Remplace les champs d'une candidature du compte. Faux : elle n'existe pas.
pub(crate) async fn remplacer(
    db: &SqlitePool,
    user: i64,
    id: i64,
    v: &Valide,
) -> Result<bool, sqlx::Error> {
    let fait = sqlx::query(
        "UPDATE cand_candidatures SET
           organisme = ?, poste = ?, lien = ?, etape = ?, envoye_le = ?, entretien_le = ?,
           entretien_a = ?, reponse_le = ?, contact_nom = ?, contact_email = ?, note = ?,
           updated_at = ?
         WHERE id = ? AND user_id = ?",
    )
    .bind(&v.organisme)
    .bind(&v.poste)
    .bind(&v.lien)
    .bind(v.etape)
    .bind(&v.envoye_le)
    .bind(&v.entretien_le)
    .bind(&v.entretien_a)
    .bind(&v.reponse_le)
    .bind(&v.contact_nom)
    .bind(&v.contact_email)
    .bind(&v.note)
    .bind(time::now())
    .bind(id)
    .bind(user)
    .execute(db)
    .await?;
    Ok(fait.rows_affected() > 0)
}

/// Change l'étape (le glisser, le menu « Déplacer vers… »). Faux : introuvable.
pub(crate) async fn deplacer(db: &SqlitePool, user: i64, id: i64, etape: &str) -> AppResult<bool> {
    let etape = ETAPES
        .iter()
        .find(|(v, _)| *v == etape)
        .map(|(v, _)| *v)
        .ok_or_else(|| AppError::BadRequest("Étape inconnue.".into()))?;
    let jour = iso(aujourdhui());
    let fait = sqlx::query(
        "UPDATE cand_candidatures SET
           etape = ?1,
           envoye_le = CASE WHEN ?1 <> 'a_envoyer' THEN COALESCE(envoye_le, ?2) ELSE envoye_le END,
           reponse_le = CASE WHEN ?1 = 'reponse' THEN COALESCE(reponse_le, ?2) ELSE reponse_le END,
           updated_at = ?3
         WHERE id = ?4 AND user_id = ?5",
    )
    .bind(etape)
    .bind(jour)
    .bind(time::now())
    .bind(id)
    .bind(user)
    .execute(db)
    .await?;
    Ok(fait.rows_affected() > 0)
}

/// Efface la candidature (ses fichiers joints ne sont que des liens). Faux : introuvable.
pub(crate) async fn effacer(db: &SqlitePool, user: i64, id: i64) -> Result<bool, sqlx::Error> {
    let fait = sqlx::query("DELETE FROM cand_candidatures WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(user)
        .execute(db)
        .await?;
    Ok(fait.rows_affected() > 0)
}

/// Note que la relance est prévue aujourd'hui : elle quitte « À relancer »
/// pour 10 jours.
async fn relance_prevue(db: &SqlitePool, user: i64, id: i64) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE cand_candidatures SET relance_le = ?, updated_at = ? WHERE id = ? AND user_id = ?",
    )
    .bind(iso(aujourdhui()))
    .bind(time::now())
    .bind(id)
    .bind(user)
    .execute(db)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------
// Tableau
// ---------------------------------------------------------------------

struct Carte {
    id: i64,
    organisme: String,
    poste: String,
    /// La date qui compte dans la colonne : « Envoyée le 12 déc. ».
    date: String,
    /// « Sans réponse depuis 12 jours », pour une candidature à relancer.
    relance: Option<String>,
}

struct Colonne {
    key: &'static str,
    label: &'static str,
    cartes: Vec<Carte>,
}

struct Onglet {
    key: &'static str,
    label: &'static str,
    count: usize,
    href: String,
    active: bool,
}

fn jour_court(brut: Option<&str>) -> Option<String> {
    brut.and_then(lire_date).map(time::day_month_short)
}

/// La date qui compte dans la colonne de la carte.
fn date_de_carte(c: &Candidature) -> String {
    match c.etape.as_str() {
        "envoyee" => jour_court(c.envoye_le.as_deref()).map(|d| format!("Envoyée le {d}")),
        "entretien" => jour_court(c.entretien_le.as_deref()).map(|d| match &c.entretien_a {
            Some(h) => format!("Entretien le {d} à {h}"),
            None => format!("Entretien le {d}"),
        }),
        "reponse" => jour_court(c.reponse_le.as_deref()).map(|d| format!("Réponse le {d}")),
        _ => None,
    }
    .unwrap_or_default()
}

fn carte(c: &Candidature, aujourdhui: NaiveDate) -> Carte {
    Carte {
        id: c.id,
        organisme: c.organisme.clone(),
        poste: c.poste.clone(),
        date: date_de_carte(c),
        relance: jours_sans_reponse(c, aujourdhui)
            .map(|n| format!("Sans réponse depuis {n} jours")),
    }
}

/// L'ordre d'une colonne : les entretiens par date, les envois du plus
/// ancien (le premier à relancer), les réponses du plus récent ; les fiches
/// sans date après.
fn trier(etape: &str, cartes: &mut [&Candidature]) {
    match etape {
        "envoyee" => cartes.sort_by_key(|c| (c.envoye_le.is_none(), c.envoye_le.clone())),
        "entretien" => cartes.sort_by_key(|c| {
            (
                c.entretien_le.is_none(),
                c.entretien_le.clone(),
                c.entretien_a.clone(),
            )
        }),
        "reponse" => cartes.sort_by_key(|c| std::cmp::Reverse(c.reponse_le.clone())),
        _ => {}
    }
}

#[derive(Template)]
#[template(path = "candidatures/tableau.html")]
struct TableauPage {
    shell: Shell,
    colonnes: Vec<Colonne>,
    onglets: Vec<Onglet>,
    colonne: &'static str,
    relances: Vec<Carte>,
    /// L'espace de la tâche de relance du tableau : Perso.
    espace_relance: i64,
    espace_relance_nom: String,
    taches: bool,
}

#[derive(Deserialize)]
pub struct TableauQuery {
    colonne: Option<String>,
}

/// L'espace Perso du compte (sinon son premier espace).
fn espace_perso(spaces: &[Space]) -> Option<&Space> {
    spaces
        .iter()
        .find(|s| s.slug == "perso")
        .or_else(|| spaces.first())
}

/// `GET /candidatures`
pub async fn tableau(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(query): Query<TableauQuery>,
) -> AppResult<Response> {
    if let Some(back) = registry::guard(&ctx, "candidatures").await? {
        return Ok(back);
    }
    let aujourdhui = aujourdhui();
    let toutes = toutes(&state.db, ctx.user.id).await?;
    let colonne = ETAPES
        .iter()
        .map(|(k, _)| *k)
        .find(|k| query.colonne.as_deref() == Some(*k))
        .unwrap_or(ETAPES[0].0);
    let colonnes: Vec<Colonne> = ETAPES
        .iter()
        .map(|(key, label)| {
            let mut choisies: Vec<&Candidature> =
                toutes.iter().filter(|c| c.etape == *key).collect();
            trier(key, &mut choisies);
            Colonne {
                key,
                label,
                cartes: choisies.into_iter().map(|c| carte(c, aujourdhui)).collect(),
            }
        })
        .collect();
    let onglets = colonnes
        .iter()
        .map(|c| Onglet {
            key: c.key,
            label: c.label,
            count: c.cartes.len(),
            href: format!("/candidatures?colonne={}", c.key),
            active: c.key == colonne,
        })
        .collect();
    let mut relances: Vec<(i64, Carte)> = toutes
        .iter()
        .filter_map(|c| Some((jours_sans_reponse(c, aujourdhui)?, carte(c, aujourdhui))))
        .collect();
    relances.sort_by_key(|(jours, _)| std::cmp::Reverse(*jours));
    let perso = espace_perso(&ctx.spaces);
    let cut = registry::cut(&state.db, ctx.user.id).await?;
    Ok(web::html(TableauPage {
        shell: ctx.shell("candidatures").await?,
        colonnes,
        onglets,
        colonne,
        relances: relances.into_iter().map(|(_, c)| c).collect(),
        espace_relance: perso.map_or(0, |s| s.id),
        espace_relance_nom: perso.map(|s| s.name.clone()).unwrap_or_default(),
        taches: !cut.contains(&"tasks"),
    }))
}

#[derive(Deserialize)]
pub struct AjoutForm {
    #[serde(default)]
    organisme: String,
    #[serde(default)]
    poste: String,
}

/// `POST /candidatures` : ajout rapide (organisme, poste), puis la fiche
/// pour le reste.
pub async fn ajouter(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<AjoutForm>,
) -> AppResult<Response> {
    let saisie = Saisie {
        organisme: form.organisme,
        poste: form.poste,
        ..Saisie::default()
    };
    let valide = verifier(&saisie).map_err(AppError::BadRequest)?;
    let id = creer(&state.db, ctx.user.id, &valide).await?;
    tracing::info!("candidatures : candidature ajoutée");
    Ok(see_other(&format!("/candidatures/{id}")))
}

#[derive(Deserialize)]
pub struct EtapeForm {
    status: String,
}

/// `POST /candidatures/{id}/etape` : la colonne (le glisser, le menu
/// « Déplacer vers… »). Le champ s'appelle `status` comme pour une tâche :
/// `tasks.js` envoie le même corps.
pub async fn changer_etape(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<EtapeForm>,
) -> AppResult<Response> {
    if !deplacer(&state.db, ctx.user.id, id, &form.status).await? {
        return Err(AppError::NotFound);
    }
    Ok(see_other("/candidatures"))
}

// ---------------------------------------------------------------------
// Fiche
// ---------------------------------------------------------------------

struct Joint {
    id: i64,
    nom: String,
}

#[derive(Template)]
#[template(path = "candidatures/fiche.html")]
struct FichePage {
    shell: Shell,
    c: Candidature,
    etapes: &'static [(&'static str, &'static str)],
    relance: Option<String>,
    joints: Vec<Joint>,
    /// Fichiers qu'on peut encore joindre.
    proposes: Vec<Joint>,
    spaces: Vec<Space>,
    espace_defaut: i64,
    taches: bool,
    agenda: bool,
    fichiers: bool,
}

/// Les fichiers du compte qu'on peut joindre (récents d'abord, hors corbeille).
async fn proposables(db: &SqlitePool, user: i64) -> Result<Vec<Joint>, sqlx::Error> {
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT f.id, f.name FROM files f
         WHERE f.deleted_at IS NULL
           AND f.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)
         ORDER BY f.updated_at DESC LIMIT 100",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, nom)| Joint { id, nom })
        .collect())
}

async fn joints(db: &SqlitePool, user: i64, id: i64) -> Result<Vec<Joint>, sqlx::Error> {
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT f.id, f.name FROM cand_fichiers cf JOIN files f ON f.id = cf.file_id
         WHERE cf.candidature_id = ? AND f.deleted_at IS NULL
           AND f.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)
         ORDER BY f.name",
    )
    .bind(id)
    .bind(user)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, nom)| Joint { id, nom })
        .collect())
}

/// `GET /candidatures/{id}`
pub async fn fiche(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    if let Some(back) = registry::guard(&ctx, "candidatures").await? {
        return Ok(back);
    }
    let c = possedee(&state.db, ctx.user.id, id).await?;
    let cut = registry::cut(&state.db, ctx.user.id).await?;
    let fichiers = !cut.contains(&"files") && state.config.files.is_some();
    let joints_deja = if fichiers {
        joints(&state.db, ctx.user.id, id).await?
    } else {
        Vec::new()
    };
    let proposes = if fichiers && (joints_deja.len() as i64) < FICHIERS_MAX {
        let mut tous = proposables(&state.db, ctx.user.id).await?;
        tous.retain(|f| joints_deja.iter().all(|j| j.id != f.id));
        tous
    } else {
        Vec::new()
    };
    let relance =
        jours_sans_reponse(&c, aujourdhui()).map(|n| format!("Sans réponse depuis {n} jours"));
    Ok(web::html(FichePage {
        shell: ctx.shell("candidatures").await?,
        c,
        etapes: ETAPES,
        relance,
        joints: joints_deja,
        proposes,
        espace_defaut: espace_perso(&ctx.spaces).map_or(0, |s| s.id),
        spaces: ctx.spaces.clone(),
        taches: !cut.contains(&"tasks"),
        agenda: !cut.contains(&"calendar"),
        fichiers,
    }))
}

/// `POST /candidatures/{id}` : enregistre la fiche.
pub async fn enregistrer(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(saisie): axum::Form<Saisie>,
) -> AppResult<Response> {
    let mut valide = verifier(&saisie).map_err(AppError::BadRequest)?;
    completer(&mut valide, &iso(aujourdhui()));
    if !remplacer(&state.db, ctx.user.id, id, &valide).await? {
        return Err(AppError::NotFound);
    }
    tracing::info!("candidatures : fiche enregistrée");
    ctx.flash_ok("Enregistré").await?;
    Ok(see_other(&format!("/candidatures/{id}")))
}

/// `POST /candidatures/{id}/supprimer`
pub async fn supprimer(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    if !effacer(&state.db, ctx.user.id, id).await? {
        return Err(AppError::NotFound);
    }
    tracing::info!("candidatures : candidature effacée");
    ctx.flash_ok("Candidature effacée").await?;
    Ok(see_other("/candidatures"))
}

#[derive(Deserialize)]
pub struct EspaceForm {
    space_id: i64,
}

/// Un module coupé par le compte ne sert pas ici : 404.
async fn ouvert(db: &SqlitePool, user: i64, module: &'static str) -> AppResult<()> {
    if registry::cut(db, user).await?.contains(&module) {
        return Err(AppError::NotFound);
    }
    Ok(())
}

/// `POST /candidatures/{id}/relance` : crée la tâche « Relancer … » pour
/// aujourd'hui dans l'espace choisi, et sort la candidature de « À relancer »
/// pour 10 jours.
pub async fn relancer(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<EspaceForm>,
) -> AppResult<Response> {
    ouvert(&state.db, ctx.user.id, "tasks").await?;
    let c = possedee(&state.db, ctx.user.id, id).await?;
    let espace = ctx
        .spaces
        .iter()
        .find(|s| s.id == form.space_id)
        .ok_or(AppError::NotFound)?;
    let titre: String = format!("Relancer {}", c.organisme)
        .chars()
        .take(200)
        .collect();
    sqlx::query(
        "INSERT INTO tasks (user_id, space_id, title, due_date, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(ctx.user.id)
    .bind(espace.id)
    .bind(&titre)
    .bind(iso(aujourdhui()))
    .bind(time::now())
    .execute(&state.db)
    .await?;
    relance_prevue(&state.db, ctx.user.id, id).await?;
    ctx.flash_ok(format!("Tâche créée dans {}", espace.name))
        .await?;
    Ok(see_other("/candidatures"))
}

/// L'heure de fin d'un entretien : une heure après le début, au plus 23:59.
fn fin_entretien(debut: &str) -> String {
    match NaiveTime::parse_from_str(debut, "%H:%M") {
        Ok(t) if t < NaiveTime::from_hms_opt(23, 0, 0).expect("heure fixe") => {
            (t + chrono::Duration::hours(1)).format("%H:%M").to_string()
        }
        _ => "23:59".to_string(),
    }
}

/// `POST /candidatures/{id}/entretien` : crée l'événement d'agenda de
/// l'entretien (le jour de la fiche, avec son heure ; sans heure, toute la
/// journée) dans l'espace choisi.
pub async fn creer_evenement(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<EspaceForm>,
) -> AppResult<Response> {
    use crate::calendar::events;
    ouvert(&state.db, ctx.user.id, "calendar").await?;
    let c = possedee(&state.db, ctx.user.id, id).await?;
    let Some(le) = c.entretien_le.clone() else {
        return Err(AppError::BadRequest(
            "Donne d'abord le jour de l'entretien dans la fiche.".into(),
        ));
    };
    let evenement = events::EventForm {
        title: format!("Entretien : {}", c.organisme),
        date: le,
        start: c.entretien_a.clone().unwrap_or_default(),
        end: c
            .entretien_a
            .as_deref()
            .map(fin_entretien)
            .unwrap_or_default(),
        all_day: c.entretien_a.is_none().then(|| "1".to_string()),
        location: String::new(),
        space_id: form.space_id.to_string(),
        google: None,
    };
    let valide = events::validate_in(&ctx.spaces, &evenement).map_err(AppError::BadRequest)?;
    events::insert(&state, ctx.user.id, &valide, false).await?;
    ctx.flash_ok("Événement ajouté à l'agenda").await?;
    Ok(see_other(&format!("/candidatures/{id}")))
}

#[derive(Deserialize)]
pub struct FichierForm {
    file_id: i64,
}

/// `POST /candidatures/{id}/fichiers` : joint un fichier de Fichiers (CV,
/// lettre). Seulement un fichier d'un espace que le compte voit.
pub async fn joindre(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<FichierForm>,
) -> AppResult<Response> {
    ouvert(&state.db, ctx.user.id, "files").await?;
    possedee(&state.db, ctx.user.id, id).await?;
    let visible: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM files WHERE id = ? AND deleted_at IS NULL
           AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
    )
    .bind(form.file_id)
    .bind(ctx.user.id)
    .fetch_one(&state.db)
    .await?;
    if visible == 0 {
        return Err(AppError::NotFound);
    }
    let deja: i64 =
        sqlx::query_scalar("SELECT count(*) FROM cand_fichiers WHERE candidature_id = ?")
            .bind(id)
            .fetch_one(&state.db)
            .await?;
    if deja >= FICHIERS_MAX {
        return Err(AppError::BadRequest(format!(
            "{FICHIERS_MAX} fichiers au plus par candidature."
        )));
    }
    sqlx::query("INSERT OR IGNORE INTO cand_fichiers (candidature_id, file_id) VALUES (?, ?)")
        .bind(id)
        .bind(form.file_id)
        .execute(&state.db)
        .await?;
    Ok(see_other(&format!("/candidatures/{id}")))
}

/// `POST /candidatures/{id}/fichiers/{fichier}/retirer` : retire le lien,
/// jamais le fichier.
pub async fn retirer(
    ctx: Ctx,
    State(state): State<AppState>,
    Path((id, fichier)): Path<(i64, i64)>,
) -> AppResult<Response> {
    possedee(&state.db, ctx.user.id, id).await?;
    sqlx::query("DELETE FROM cand_fichiers WHERE candidature_id = ? AND file_id = ?")
        .bind(id)
        .bind(fichier)
        .execute(&state.db)
        .await?;
    Ok(see_other(&format!("/candidatures/{id}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saisie(organisme: &str) -> Saisie {
        Saisie {
            organisme: organisme.into(),
            ..Saisie::default()
        }
    }

    fn candidature(etape: &str, envoye: Option<&str>, relance: Option<&str>) -> Candidature {
        Candidature {
            id: 1,
            organisme: "Acme".into(),
            poste: String::new(),
            lien: String::new(),
            etape: etape.into(),
            envoye_le: envoye.map(String::from),
            entretien_le: None,
            entretien_a: None,
            reponse_le: None,
            relance_le: relance.map(String::from),
            contact_nom: String::new(),
            contact_email: String::new(),
            note: String::new(),
            created_at: 0,
        }
    }

    fn d(j: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, j).unwrap()
    }

    #[test]
    fn a_relancer_apres_dix_jours_sans_reponse() {
        let c = candidature("envoyee", Some("2026-12-01"), None);
        assert_eq!(jours_sans_reponse(&c, d(10)), None); // 9 jours
        assert_eq!(jours_sans_reponse(&c, d(11)), Some(10)); // 10 jours : à relancer
        assert_eq!(jours_sans_reponse(&c, d(21)), Some(20));
        // Une autre étape n'est jamais à relancer.
        for etape in ["a_envoyer", "entretien", "reponse"] {
            let c = candidature(etape, Some("2026-12-01"), None);
            assert_eq!(jours_sans_reponse(&c, d(21)), None, "{etape}");
        }
        // Une relance prévue repart de zéro : le décompte part d'elle.
        let c = candidature("envoyee", Some("2026-12-01"), Some("2026-12-15"));
        assert_eq!(jours_sans_reponse(&c, d(21)), None);
        assert_eq!(jours_sans_reponse(&c, d(25)), Some(10));
    }

    #[test]
    fn saisie_verifiee() {
        let v = verifier(&saisie("  Acme \r\n")).unwrap();
        assert_eq!((v.organisme.as_str(), v.etape), ("Acme", "a_envoyer"));
        // L'organisme est obligatoire ; l'étape, une liste fermée.
        assert!(verifier(&saisie("  ")).is_err());
        let mut s = saisie("Acme");
        s.etape = "perdue".into();
        assert!(verifier(&s).is_err());
        // Longueurs en caractères (et non en octets), avec le nom du champ.
        assert!(verifier(&saisie(&"é".repeat(120))).is_ok());
        let err = verifier(&saisie(&"a".repeat(121))).unwrap_err();
        assert!(err.contains("Organisme") && err.contains("120"), "{err}");
        let mut s = saisie("Acme");
        s.note = "a".repeat(2001);
        assert!(verifier(&s).unwrap_err().contains("Note"));
        // Caractères de contrôle refusés, sauf le retour à la ligne d'une note.
        let mut s = saisie("Acme");
        s.note = "a\nb".into();
        assert!(verifier(&s).is_ok());
        s.poste = "a\nb".into();
        assert!(verifier(&s).is_err());
        assert!(verifier(&saisie("Ac\u{0}me")).is_err());
    }

    #[test]
    fn lien_et_contact() {
        let avec = |lien: &str, mail: &str| {
            let mut s = saisie("Acme");
            s.lien = lien.into();
            s.contact_email = mail.into();
            verifier(&s)
        };
        assert!(avec("https://exemple.test/offre?id=3", "rh@exemple.test").is_ok());
        assert!(avec("HTTP://exemple.test", "").is_ok());
        for faux in [
            "javascript:alert(1)",
            "https://",
            "ftp://x.test",
            "https://a b.test",
            "exemple.test",
        ] {
            assert!(avec(faux, "").is_err(), "{faux}");
        }
        for faux in [
            "rh",
            "rh@",
            "@exemple.test",
            "rh@exemple",
            "rh@@exemple.test",
            "r h@exemple.test",
        ] {
            assert!(avec("", faux).is_err(), "{faux}");
        }
    }

    #[test]
    fn dates_et_heure() {
        let avec = |jour: &str, heure: &str| {
            let mut s = saisie("Acme");
            s.entretien_le = jour.into();
            s.entretien_a = heure.into();
            verifier(&s)
        };
        assert!(avec("2026-12-15", "14:30").is_ok());
        assert!(avec("2026-12-15", "").is_ok());
        assert!(avec("", "").is_ok());
        for faux in [
            "2026-1-5",
            "15/12/2026",
            "2019-12-31",
            "2101-01-01",
            "2026-02-30",
        ] {
            assert!(avec(faux, "").is_err(), "{faux}");
        }
        assert!(avec("2026-12-15", "25:00").is_err());
        assert!(avec("2026-12-15", "9:5").is_err());
        // Une heure sans jour n'a pas de sens.
        assert!(avec("", "14:30").is_err());
    }

    #[test]
    fn une_etape_avancee_porte_sa_date() {
        let mut v = verifier(&saisie("Acme")).unwrap();
        completer(&mut v, "2026-12-20");
        assert_eq!((v.envoye_le, v.reponse_le), (None, None));
        let mut v = verifier(&Saisie {
            etape: "reponse".into(),
            envoye_le: "2026-12-01".into(),
            ..saisie("Acme")
        })
        .unwrap();
        completer(&mut v, "2026-12-20");
        // La date saisie reste ; celle qui manque est celle du jour.
        assert_eq!(v.envoye_le.as_deref(), Some("2026-12-01"));
        assert_eq!(v.reponse_le.as_deref(), Some("2026-12-20"));
    }

    #[test]
    fn fin_d_entretien() {
        assert_eq!(fin_entretien("14:30"), "15:30");
        assert_eq!(fin_entretien("22:59"), "23:59");
        assert_eq!(fin_entretien("23:30"), "23:59");
    }

    #[test]
    fn ordre_des_colonnes() {
        let a = candidature("envoyee", Some("2026-12-05"), None);
        let b = candidature("envoyee", Some("2026-12-01"), None);
        let c = candidature("envoyee", None, None);
        let mut v = vec![&a, &c, &b];
        trier("envoyee", &mut v);
        let jours: Vec<_> = v.iter().map(|x| x.envoye_le.clone()).collect();
        // Le plus ancien d'abord, la fiche sans date en dernier.
        assert_eq!(jours, [b.envoye_le.clone(), a.envoye_le.clone(), None]);
    }
}
