//! Annonces de l'administrateur à tous les comptes (SPEC, « Annonces ») : le
//! préavis que promettent les CGU.
//!
//!   * une annonce s'adresse aux comptes **qui existent quand elle est
//!     publiée** ; un compte créé ensuite ne la voit jamais (il a accepté les
//!     textes affichés à son inscription) ;
//!   * elle s'affiche en haut de l'Accueil jusqu'à « J'ai compris » ou jusqu'à
//!     sa date de fin ; acquittée, elle se réduit à une ligne jusqu'à sa date
//!     d'effet ; elle reste toujours lisible sur `/annonces`. Un compte en
//!     lecture seule ou suspendu la lit et l'acquitte aussi ;
//!   * à l'ouverture de l'Accueil, elle s'ouvre aussi en fenêtre, avec une
//!     animation au choix, tant que « J'ai compris » n'est pas touché ;
//!   * Claude peut déposer un brouillon ([`preparer`], connecteur) ; seul le
//!     formulaire de l'administrateur publie ;
//!   * la preuve du préavis : pour chaque compte, la date du premier affichage
//!     et celle de « J'ai compris » ; pour l'annonce, le nombre de comptes
//!     prévenus par affichage et par courriel, qui survit à leur suppression
//!     (déclencheurs de 0072) ;
//!   * ces dates par compte s'effacent 12 mois après la date d'effet (à défaut,
//!     la fin de l'affichage) ; les nombres restent. Passé ce délai, plus rien
//!     ne s'inscrit ni ne s'envoie ([`Annonce::perimee`]) ;
//!   * le courriel ne part que sur un geste de l'administrateur. Une ligne
//!     d'`annonce_envois` est prise **avant** chaque message : l'envoi reprend
//!     là où il s'est arrêté, sans écrire deux fois à la même personne.

use std::time::Duration;

use askama::Template;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use chrono::{Days, NaiveDate};
use serde::Deserialize;
use serde_json::json;
use sqlx::SqlitePool;

use crate::AppState;
use crate::api::{ApiError, ApiResult, ApiUser, iso};
use crate::auth::session::{Ctx, Shell};
use crate::courrier::{Echec, Plafond, Rang, gabarits};
use crate::push;
use crate::settings::instance::{is_admin, require_admin};
use crate::time;
use crate::web::{self, AppError, AppResult, see_other};

pub const PAGE: &str = "/annonces";
const ADMIN: &str = "/settings/instance/annonces";
const TITRE_MAX: usize = 100;
const TEXTE_MAX: usize = 3000;
const LIEN_MAX: usize = 200;
/// Les animations de la fenêtre (frontend/js/effets.js, `CHECK` de 0099).
const ANIMATIONS: [(&str, &str); 4] = [
    ("aucune", "Aucune"),
    ("confettis", "Confettis"),
    ("feux", "Feux d'artifice"),
    ("etoiles", "Pluie d'étoiles"),
];
/// Un texte plus long se déplie dans le bandeau.
const COURT: usize = 280;
/// Les dates par compte (affichage, « J'ai compris », courriel) : 12 mois.
const GARDE: i64 = 365 * 86_400;
/// Republier le même texte avant ce délai (double envoi du formulaire) ne fait rien.
const REPUBLIER: i64 = 600;
/// Entre deux courriels : 30 par minute au plus.
const PAUSE: Duration = Duration::from_secs(2);

/// Une annonce, vue par un compte.
#[derive(sqlx::FromRow)]
pub struct Annonce {
    pub id: i64,
    pub titre: String,
    pub texte: String,
    pub lien: Option<String>,
    pub publiee_le: i64,
    /// Minuit, au début du jour où le changement annoncé s'applique.
    pub effet_le: Option<i64>,
    /// Minuit, à la fin du dernier jour d'affichage.
    pub fin_le: i64,
    /// L'une d'[`ANIMATIONS`].
    pub animation: String,
    /// Premier affichage à ce compte.
    pub vue_le: Option<i64>,
    /// « J'ai compris ».
    pub lue_le: Option<i64>,
}

impl Annonce {
    pub fn courte(&self) -> bool {
        self.texte.chars().count() <= COURT
    }

    /// Les dates par compte sont effacées ([`purger`]) : ne plus en écrire, ni
    /// montrer l'annonce comme neuve.
    fn perimee(&self) -> bool {
        self.effet_le.unwrap_or(self.fin_le) <= time::now() - GARDE
    }

    /// Dans le bandeau, avec « J'ai compris ».
    pub fn a_lire(&self) -> bool {
        self.lue_le.is_none() && self.fin_le > time::now() && !self.perimee()
    }

    /// Acquittée : une ligne qui rouvre le texte, jour d'effet compris.
    pub fn reduite(&self) -> bool {
        self.lue_le.is_some()
            && self
                .effet_le
                .is_some_and(|effet| time::paris_date(time::now()) <= time::paris_date(effet))
    }

    pub fn publiee(&self) -> String {
        jour(self.publiee_le)
    }

    pub fn effet(&self) -> Option<String> {
        self.effet_le.map(jour)
    }

    pub fn lue(&self) -> Option<String> {
        self.lue_le.map(jour)
    }
}

fn jour(ts: i64) -> String {
    time::date_long(time::paris_date(ts))
}

/// Les annonces adressées au compte, la plus récente d'abord.
async fn du_compte(db: &SqlitePool, user: i64) -> sqlx::Result<Vec<Annonce>> {
    sqlx::query_as(
        "SELECT a.id, a.titre, a.texte, a.lien, a.publiee_le, a.effet_le, a.fin_le,
                a.animation, l.vue_le, l.lue_le
           FROM annonces a
           JOIN users u ON u.id = ? AND u.created_at <= a.publiee_le
           LEFT JOIN annonce_lectures l ON l.annonce_id = a.id AND l.user_id = u.id
          ORDER BY a.publiee_le DESC, a.id DESC",
    )
    .bind(user)
    .fetch_all(db)
    .await
}

/// Garde la date du premier affichage de celles qu'on va montrer.
async fn noter_vues(db: &SqlitePool, user: i64, annonces: &[Annonce]) -> sqlx::Result<()> {
    for annonce in annonces
        .iter()
        .filter(|a| a.vue_le.is_none() && !a.perimee())
    {
        sqlx::query(
            "INSERT INTO annonce_lectures (annonce_id, user_id, vue_le) VALUES (?, ?, ?)
             ON CONFLICT DO NOTHING",
        )
        .bind(annonce.id)
        .bind(user)
        .bind(time::now())
        .execute(db)
        .await?;
    }
    Ok(())
}

/// Toutes celles du compte, qui vont lui être montrées.
async fn toutes(db: &SqlitePool, user: i64) -> sqlx::Result<Vec<Annonce>> {
    let annonces = du_compte(db, user).await?;
    noter_vues(db, user, &annonces).await?;
    Ok(annonces)
}

/// Celles du bandeau (Accueil, page d'un compte suspendu), qui vont être montrées.
pub async fn bandeau(db: &SqlitePool, user: i64) -> sqlx::Result<Vec<Annonce>> {
    let mut annonces = du_compte(db, user).await?;
    annonces.retain(|a| a.a_lire() || a.reduite());
    noter_vues(db, user, &annonces).await?;
    Ok(annonces)
}

/// « J'ai compris ». Rend la date gardée, toujours la première ; `None` si
/// l'annonce n'existe pas pour ce compte, ou si ses dates sont effacées.
async fn acquitter(db: &SqlitePool, user: i64, annonce: i64) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "INSERT INTO annonce_lectures (annonce_id, user_id, vue_le, lue_le)
         SELECT a.id, u.id, ?1, ?1 FROM annonces a JOIN users u ON u.created_at <= a.publiee_le
          WHERE a.id = ?2 AND u.id = ?3 AND coalesce(a.effet_le, a.fin_le) > ?1 - ?4
         ON CONFLICT DO UPDATE SET lue_le = coalesce(lue_le, excluded.lue_le)
         RETURNING lue_le",
    )
    .bind(time::now())
    .bind(annonce)
    .bind(user)
    .bind(GARDE)
    .fetch_optional(db)
    .await
}

/// Ménage : efface les dates par compte 12 mois après la date d'effet, ou
/// après la fin de l'affichage. Les nombres de l'annonce restent.
pub async fn purger(db: &SqlitePool, now: i64) -> sqlx::Result<()> {
    sqlx::query(
        "DELETE FROM annonce_lectures WHERE annonce_id IN
           (SELECT id FROM annonces WHERE coalesce(effet_le, fin_le) <= ?)",
    )
    .bind(now - GARDE)
    .execute(db)
    .await?;
    sqlx::query(
        "DELETE FROM annonce_envois WHERE annonce_id IN
           (SELECT id FROM annonces WHERE coalesce(effet_le, fin_le) <= ?)",
    )
    .bind(now - GARDE)
    .execute(db)
    .await?;
    Ok(())
}

/// Ce que Survol garde du préavis d'un compte.
#[derive(sqlx::FromRow)]
pub struct Trace {
    pub titre: String,
    pub publiee_le: i64,
    pub vue_le: Option<i64>,
    pub lue_le: Option<i64>,
    pub envoye_le: Option<i64>,
}

/// Pour l'export du compte.
pub async fn traces(db: &SqlitePool, user: i64) -> sqlx::Result<Vec<Trace>> {
    sqlx::query_as(
        "SELECT a.titre, a.publiee_le, l.vue_le, l.lue_le, e.envoye_le
           FROM annonces a
           LEFT JOIN annonce_lectures l ON l.annonce_id = a.id AND l.user_id = ?1
           LEFT JOIN annonce_envois e ON e.annonce_id = a.id AND e.user_id = ?1
          WHERE l.vue_le IS NOT NULL OR e.envoye_le IS NOT NULL
          ORDER BY a.publiee_le, a.id",
    )
    .bind(user)
    .fetch_all(db)
    .await
}

#[derive(Template)]
#[template(path = "annonces/page.html")]
struct AnnoncesPage {
    annonces: Vec<Annonce>,
    shell: Shell,
}

/// `GET /annonces` : toutes les annonces du compte, même finies.
pub async fn page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    Ok(web::html(AnnoncesPage {
        annonces: toutes(&state.db, ctx.user.id).await?,
        shell: ctx.shell("settings").await?,
    }))
}

#[derive(Deserialize)]
pub struct LueForm {
    id: i64,
}

/// `POST /annonces` : « J'ai compris ». L'identifiant est dans le formulaire :
/// un compte suspendu n'a que des chemins exacts (`PERMIS_SUSPENDU`).
pub async fn lue(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<LueForm>,
) -> AppResult<Response> {
    acquitter(&state.db, ctx.user.id, form.id)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok(see_other("/"))
}

/// `GET /api/app/v1/annonces` : vaut affichage, comme la page.
pub async fn app_liste(
    user: ApiUser,
    State(state): State<AppState>,
) -> ApiResult<Json<serde_json::Value>> {
    let annonces: Vec<_> = toutes(&state.db, user.id)
        .await?
        .iter()
        .map(|a| {
            json!({
                "id": a.id,
                "titre": a.titre,
                "texte": a.texte,
                "lien": a.lien,
                "publiee_le": iso(a.publiee_le),
                "effet_le": a.effet_le.map(iso),
                "fin_le": iso(a.fin_le),
                "lue_le": a.lue_le.map(iso),
                "a_lire": a.a_lire(),
                "reduite": a.reduite(),
            })
        })
        .collect();
    Ok(Json(json!({ "annonces": annonces })))
}

/// `POST /api/app/v1/annonces/{id}/lue`
pub async fn app_lue(
    user: ApiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<serde_json::Value>> {
    match acquitter(&state.db, user.id, id).await? {
        Some(lue_le) => Ok(Json(json!({ "lue_le": iso(lue_le) }))),
        None => Err(ApiError::new(StatusCode::NOT_FOUND, "annonce introuvable")),
    }
}

/// Une annonce, vue par l'administrateur.
#[derive(sqlx::FromRow)]
struct Suivi {
    id: i64,
    titre: String,
    texte: String,
    lien: Option<String>,
    publiee_le: i64,
    effet_le: Option<i64>,
    fin_le: i64,
    /// Comptes concernés le jour de la publication.
    comptes: i64,
    /// Comptes prévenus par affichage, puis par courriel (comptes supprimés
    /// depuis compris).
    affichages: i64,
    courriels: i64,
    lues: i64,
    /// Adresses refusées par le relais.
    refuses: i64,
    /// Message en cours, ou coupé par un arrêt du serveur : jamais renvoyé.
    incertains: i64,
    /// Comptes à qui le courriel reste à envoyer.
    restants: i64,
    /// Les dates par compte sont effacées : les quatre nombres qui en viennent
    /// ne valent plus rien.
    perimee: bool,
}

impl Suivi {
    fn publiee(&self) -> String {
        format!("{} à {}", jour(self.publiee_le), time::hm(self.publiee_le))
    }

    fn effet(&self) -> Option<String> {
        self.effet_le.map(jour)
    }

    /// Le dernier jour d'affichage (`fin_le` est le minuit qui suit).
    fn dernier_jour(&self) -> String {
        jour(self.fin_le - 1)
    }
}

#[derive(Template)]
#[template(path = "annonces/admin.html")]
struct AdminPage {
    suivis: Vec<Suivi>,
    /// Comptes à qui s'adresserait une annonce publiée maintenant.
    comptes: i64,
    aujourd_hui: NaiveDate,
    titre_max: usize,
    texte_max: usize,
    lien_max: usize,
    /// Pourquoi aucun courriel ne peut partir maintenant.
    blocage: Option<&'static str>,
    brouillon: Option<Brouillon>,
    animations: [(&'static str, &'static str); 4],
    shell: Shell,
}

/// Ce que Claude a préparé, tel que le formulaire le reprend.
#[derive(sqlx::FromRow)]
struct Brouillon {
    titre: String,
    texte: String,
    lien: String,
    effet: String,
    fin: String,
    animation: String,
    version: String,
}

/// `GET /settings/instance/annonces`, pour l'administrateur.
pub async fn admin_page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    require_admin(&state, &ctx).await?;
    let suivis = sqlx::query_as(
        "SELECT a.id, a.titre, a.texte, a.lien, a.publiee_le, a.effet_le, a.fin_le,
                a.comptes, a.affichages, a.courriels,
                (SELECT count(*) FROM annonce_lectures
                  WHERE annonce_id = a.id AND lue_le IS NOT NULL) AS lues,
                (SELECT count(*) FROM annonce_envois
                  WHERE annonce_id = a.id AND echec IS NOT NULL) AS refuses,
                (SELECT count(*) FROM annonce_envois
                  WHERE annonce_id = a.id AND envoye_le IS NULL AND echec IS NULL) AS incertains,
                (SELECT count(*) FROM users u
                  WHERE u.created_at <= a.publiee_le
                    AND NOT EXISTS (SELECT 1 FROM annonce_envois e
                                     WHERE e.annonce_id = a.id AND e.user_id = u.id)) AS restants,
                coalesce(a.effet_le, a.fin_le) <= ? AS perimee
           FROM annonces a ORDER BY a.publiee_le DESC, a.id DESC",
    )
    .bind(time::now() - GARDE)
    .fetch_all(&state.db)
    .await?;
    let comptes = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&state.db)
        .await?;
    let brouillon = sqlx::query_as(
        "SELECT titre, texte, lien, effet, fin, animation, version FROM annonce_brouillon",
    )
    .fetch_optional(&state.db)
    .await?;
    let courrier = &state.courrier;
    let blocage = if !courrier.configure() {
        Some(
            "Aucun relais SMTP n'est réglé sur le serveur (SMTP_HOST) : aucun e-mail ne peut partir.",
        )
    } else if courrier.arret().is_some() {
        Some(
            "Le relais a refusé la clé SMTP ou dit son quota atteint : l'envoi est arrêté jusqu'au prochain redémarrage de Survol.",
        )
    } else if !courrier.place_en_nombre(&state.db, time::now()).await? {
        Some(
            "La part du jour est atteinte (le reste est gardé aux inscriptions et aux mots de passe oubliés) : reprends demain.",
        )
    } else {
        None
    };
    Ok(web::html(AdminPage {
        suivis,
        comptes,
        aujourd_hui: time::paris_date(time::now()),
        titre_max: TITRE_MAX,
        texte_max: TEXTE_MAX,
        lien_max: LIEN_MAX,
        blocage,
        brouillon,
        animations: ANIMATIONS,
        shell: ctx.shell("settings").await?,
    }))
}

/// Le formulaire de l'administrateur, et les arguments de l'outil
/// `preparer_annonce` (moins `version` et `courriel`, que son schéma n'a pas).
#[derive(Deserialize)]
pub struct PublierForm {
    titre: String,
    texte: String,
    #[serde(default)]
    lien: String,
    /// Jour où le changement s'applique, `AAAA-MM-JJ`, ou vide.
    #[serde(default)]
    effet: String,
    /// Dernier jour d'affichage, `AAAA-MM-JJ`.
    fin: String,
    /// L'une d'[`ANIMATIONS`] ; vide : aucune.
    #[serde(default)]
    animation: String,
    /// Le brouillon affiché dans le formulaire, à effacer une fois publié.
    #[serde(default)]
    version: String,
    /// Case « Envoyer aussi par e-mail ».
    #[serde(default)]
    courriel: Option<String>,
}

/// Ce qui se range en base.
struct Valide {
    titre: String,
    texte: String,
    lien: Option<String>,
    effet_le: Option<i64>,
    fin_le: i64,
    animation: &'static str,
}

/// Une page de Survol : un chemin, jamais une adresse d'un autre site.
fn lien_interne(lien: &str) -> bool {
    lien.starts_with('/')
        && !lien.starts_with("//")
        && lien.len() <= LIEN_MAX
        && !lien
            .chars()
            .any(|c| c == '\\' || c.is_whitespace() || c.is_control())
}

/// Les valeurs à ranger, ou le message du refus.
fn valider(form: &PublierForm, aujourd_hui: NaiveDate) -> Result<Valide, &'static str> {
    if form.titre.trim().chars().count() > TITRE_MAX {
        return Err("Titre trop long : 100 caractères au plus.");
    }
    let titre = gabarits::nettoyer(&form.titre);
    let texte: String = form
        .texte
        .replace("\r\n", "\n")
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect();
    let texte = texte.trim();
    if titre.is_empty() || texte.is_empty() {
        return Err("Donne un titre et un texte.");
    }
    if texte.chars().count() > TEXTE_MAX {
        return Err("Texte trop long : 3 000 caractères au plus.");
    }
    let lien = form.lien.trim();
    if !lien.is_empty() && !lien_interne(lien) {
        return Err("Lien invalide : une page de Survol, comme /cgu.");
    }
    let date = |brut: &str| {
        brut.parse::<NaiveDate>()
            .ok()
            .filter(|date| *date >= aujourd_hui)
    };
    let effet = match form.effet.trim() {
        "" => None,
        brut => Some(date(brut).ok_or("Date d'effet invalide : aujourd'hui ou plus tard.")?),
    };
    let fin = date(&form.fin).ok_or("Date de fin invalide : aujourd'hui ou plus tard.")?;
    if effet.is_some_and(|effet| effet > fin) {
        return Err("L'annonce doit rester affichée au moins jusqu'à la date d'effet.");
    }
    let lendemain = fin
        .checked_add_days(Days::new(1))
        .ok_or("Date de fin invalide.")?;
    let animation = match form.animation.as_str() {
        "" => ANIMATIONS[0].0,
        choisie => {
            ANIMATIONS
                .iter()
                .find(|(nom, _)| *nom == choisie)
                .ok_or("Animation inconnue.")?
                .0
        }
    };
    Ok(Valide {
        titre,
        texte: texte.to_string(),
        lien: (!lien.is_empty()).then(|| lien.to_string()),
        effet_le: effet.map(time::day_start),
        fin_le: time::day_start(lendemain),
        animation,
    })
}

/// Dépose le brouillon (outil `preparer_annonce` du connecteur, administrateur
/// de Survol seulement) à la place du précédent, et le prévient. Ne publie rien.
pub async fn preparer(state: &AppState, user: &ApiUser, form: PublierForm) -> ApiResult<()> {
    if !is_admin(&state.db, user.id).await? {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "outil inconnu"));
    }
    let valide = valider(&form, time::paris_date(time::now())).map_err(ApiError::bad_request)?;
    sqlx::query(
        "INSERT OR REPLACE INTO annonce_brouillon
           (id, titre, texte, lien, effet, fin, animation, version)
         VALUES (1, ?, ?, ?, ?, ?, ?, lower(hex(randomblob(8))))",
    )
    .bind(valide.titre)
    .bind(valide.texte)
    .bind(valide.lien.unwrap_or_default())
    .bind(form.effet.trim())
    .bind(form.fin.trim())
    .bind(valide.animation)
    .execute(&state.db)
    .await?;
    push::send_later(
        state,
        user.id,
        push::Kind::Invitations,
        push::Payload {
            title: "Annonce prête".into(),
            body: "Ouvre Survol pour la relire et la publier.".into(),
            url: ADMIN.into(),
            tag: "annonces".into(),
        },
    );
    Ok(())
}

/// `POST /settings/instance/annonces` : publie ; le courriel ne part que si sa
/// case est cochée.
pub async fn publier(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<PublierForm>,
) -> AppResult<Response> {
    require_admin(&state, &ctx).await?;
    let now = time::now();
    let annonce =
        valider(&form, time::paris_date(now)).map_err(|m| AppError::BadRequest(m.into()))?;
    let publiee: Option<i64> = sqlx::query_scalar(
        "INSERT INTO annonces (titre, texte, lien, publiee_le, effet_le, fin_le, animation, comptes)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?8, (SELECT count(*) FROM users WHERE created_at <= ?4)
          WHERE NOT EXISTS (SELECT 1 FROM annonces
                             WHERE titre = ?1 AND texte = ?2 AND publiee_le > ?4 - ?7)
         RETURNING id",
    )
    .bind(annonce.titre)
    .bind(annonce.texte)
    .bind(annonce.lien)
    .bind(now)
    .bind(annonce.effet_le)
    .bind(annonce.fin_le)
    .bind(REPUBLIER)
    .bind(annonce.animation)
    .fetch_optional(&state.db)
    .await?;
    let Some(id) = publiee else {
        ctx.flash_error("Cette annonce est déjà publiée, depuis moins de 10 minutes.")
            .await?;
        return Ok(see_other(ADMIN));
    };
    tracing::info!("annonce publiée");
    // Un brouillon déposé entre-temps reste.
    sqlx::query("DELETE FROM annonce_brouillon WHERE version = ?")
        .bind(form.version)
        .execute(&state.db)
        .await?;
    if form.courriel.is_none() {
        ctx.flash_ok("Annonce publiée. Aucun e-mail n'est parti.")
            .await?;
    } else if lancer_envoi(&state, id) {
        ctx.flash_ok(
            "Annonce publiée, envoi des e-mails commencé : recharge la page pour le suivre.",
        )
        .await?;
    } else {
        ctx.flash_error("Annonce publiée, mais un autre envoi est en cours : lance les e-mails plus bas quand il sera fini.")
            .await?;
    }
    Ok(see_other(ADMIN))
}

/// `POST /settings/instance/annonces/{id}/envoyer` : lance l'envoi, ou le
/// reprend, en tâche de fond. Un seul envoi à la fois.
pub async fn envoyer(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    require_admin(&state, &ctx).await?;
    let connue: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM annonces WHERE id = ? AND coalesce(effet_le, fin_le) > ?",
    )
    .bind(id)
    .bind(time::now() - GARDE)
    .fetch_optional(&state.db)
    .await?;
    connue.ok_or(AppError::NotFound)?;
    if lancer_envoi(&state, id) {
        ctx.flash_ok("Envoi commencé : recharge la page pour le suivre.")
            .await?;
    } else {
        ctx.flash_error("Envoi déjà en cours.").await?;
    }
    Ok(see_other(ADMIN))
}

/// Envoie en tâche de fond. Faux si un envoi est déjà en cours.
fn lancer_envoi(state: &AppState, id: i64) -> bool {
    let Ok(tenu) = state.envoi_annonce.clone().try_lock_owned() else {
        return false;
    };
    let fond = state.clone();
    tokio::spawn(async move {
        // Rendu à la fin de la tâche, même si elle panique.
        let _tenu = tenu;
        match envoyer_a_tous(&fond, id, PAUSE).await {
            Ok(()) => tracing::info!(annonce = id, "annonce : envoi terminé"),
            // Le code, jamais l'adresse.
            Err(echec) => {
                tracing::warn!(annonce = id, code = %echec.code(), "annonce : envoi arrêté");
            }
        }
    });
    true
}

/// Un courriel par compte concerné qui n'a pas encore sa ligne dans
/// `annonce_envois`. S'arrête à la première panne qui vaut pour tous ; le
/// geste suivant de l'administrateur reprend.
///
/// raccourci : une panne de réseau rend la ligne, et le message repartira à la
/// reprise ; si le relais l'avait pourtant accepté sans que sa réponse arrive,
/// cette personne le recevra deux fois. À revoir si le relais donne un jour un
/// identifiant de message à vérifier.
pub async fn envoyer_a_tous(state: &AppState, annonce: i64, pause: Duration) -> Result<(), Echec> {
    let (db, courrier) = (&state.db, &state.courrier);
    let (titre, texte, lien): (String, String, Option<String>) =
        sqlx::query_as("SELECT titre, texte, lien FROM annonces WHERE id = ?")
            .bind(annonce)
            .fetch_one(db)
            .await?;
    let lien = lien.map(|lien| format!("{}{lien}", state.config.base_url));
    let mut dernier = 0;
    loop {
        let suivant: Option<(i64, String)> = sqlx::query_as(
            "SELECT u.id, u.email FROM users u
               JOIN annonces a ON a.id = ?1 AND u.created_at <= a.publiee_le
              WHERE u.id > ?2
                AND NOT EXISTS (SELECT 1 FROM annonce_envois e
                                 WHERE e.annonce_id = a.id AND e.user_id = u.id)
              ORDER BY u.id LIMIT 1",
        )
        .bind(annonce)
        .bind(dernier)
        .fetch_optional(db)
        .await?;
        let Some((user, email)) = suivant else {
            return Ok(());
        };
        dernier = user;
        let now = time::now();
        if courrier.configure() && !courrier.place_en_nombre(db, now).await? {
            return Err(Echec::Plafond(Plafond::Jour));
        }
        match courrier.reserver(db, now, &email, Rang::Autre).await {
            Ok(()) => {}
            // Cette adresse vient de recevoir un autre courriel : à la reprise.
            Err(Echec::Plafond(Plafond::AdresseDixMinutes | Plafond::AdresseJour)) => continue,
            Err(echec) => return Err(echec),
        }
        // `SELECT … FROM users` : rien si le compte vient d'être supprimé.
        let pris = sqlx::query(
            "INSERT INTO annonce_envois (annonce_id, user_id, pris_le)
             SELECT ?, id, ? FROM users WHERE id = ? ON CONFLICT DO NOTHING",
        )
        .bind(annonce)
        .bind(now)
        .bind(user)
        .execute(db)
        .await?
        .rows_affected();
        if pris == 0 {
            courrier.rendre(db, now, &email).await?;
            continue;
        }
        let rendu = gabarits::annonce(&state.config.base_url, &titre, &texte, lien.as_deref());
        let (envoye_le, code) = match courrier.transmettre(&email, rendu).await.1 {
            Ok(()) => (Some(time::now()), None),
            Err(echec @ (Echec::Refuse(_) | Echec::Invalide)) => (None, Some(echec.code())),
            Err(echec) => {
                sqlx::query("DELETE FROM annonce_envois WHERE annonce_id = ? AND user_id = ?")
                    .bind(annonce)
                    .bind(user)
                    .execute(db)
                    .await?;
                // Le relais répond, mais pas pour cette adresse : aux suivantes.
                if matches!(&echec, Echec::Temporaire(code) if code != "reseau") {
                    tokio::time::sleep(pause).await;
                    continue;
                }
                return Err(echec);
            }
        };
        sqlx::query(
            "UPDATE annonce_envois SET envoye_le = ?, echec = ? WHERE annonce_id = ? AND user_id = ?",
        )
        .bind(envoye_le)
        .bind(code)
        .bind(annonce)
        .bind(user)
        .execute(db)
        .await?;
        tokio::time::sleep(pause).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seules_les_pages_de_survol_sont_des_liens() {
        for bon in ["/cgu", "/confidentialite#scaleway", "/"] {
            assert!(lien_interne(bon), "{bon}");
        }
        for mauvais in [
            "",
            "cgu",
            "//ailleurs.test",
            "/\\ailleurs.test",
            "https://ailleurs.test",
            "javascript:alert(1)",
            "/a b",
            "/\t/ailleurs.test",
        ] {
            assert!(!lien_interne(mauvais), "{mauvais}");
        }
    }

    #[test]
    fn les_dates_comprennent_le_dernier_jour_et_l_effet_vient_avant_la_fin() {
        let jour = |m, j| NaiveDate::from_ymd_opt(2027, m, j).unwrap();
        let essai = |effet: &str, fin: &str| {
            let form = PublierForm {
                titre: "Titre".into(),
                texte: "Un\r\ndeux".into(),
                lien: String::new(),
                effet: effet.into(),
                fin: fin.into(),
                animation: String::new(),
                version: String::new(),
                courriel: None,
            };
            valider(&form, jour(1, 10))
        };
        let annonce = essai("2027-01-26", "2027-01-26").ok().unwrap();
        assert_eq!(annonce.texte, "Un\ndeux");
        assert_eq!(annonce.lien, None);
        assert_eq!(annonce.effet_le, Some(time::day_start(jour(1, 26))));
        assert_eq!(annonce.fin_le, time::day_start(jour(1, 27)));
        assert!(essai("", "2027-01-10").is_ok());
        for (effet, fin) in [
            ("", "2027-01-09"),
            ("", "26/01/2027"),
            ("", ""),
            ("2027-01-09", "2027-01-26"),
            ("2027-01-27", "2027-01-26"),
        ] {
            assert!(essai(effet, fin).is_err(), "{effet} {fin}");
        }
    }
}
