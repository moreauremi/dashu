//! Ajouter son emploi du temps : un écran à part, un seul champ. Le lien collé
//! est lu avant d'être enregistré (`sync::lire`, mêmes contrôles que la synchro) :
//! s'il ne marche pas, la page dit pourquoi et rien n'est gardé.
//!
//! Le lien porte un jeton d'accès : il n'est jamais remis dans la page, ni dans
//! une adresse, ni dans les journaux.

use std::time::Duration;

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::Datelike;
use governor::DefaultKeyedRateLimiter;
use serde::Deserialize;
use sqlx::SqlitePool;
use url::Url;

use super::changements::Comparaison;
use super::events::calendar_url;
use super::groupe;
use super::ical;
use super::liens;
use super::sync::{self, Echec};
use crate::AppState;
use crate::auth::ratelimit;
use crate::auth::session::{Ctx, Shell};
use crate::settings::SOURCE_NAME_MAX_CHARS;
use crate::spaces::Space;
use crate::time;
use crate::web::{self, AppError, AppResult, see_other};

/// Agendas externes au plus par compte. Un compte qui en a déjà plus garde les siens.
pub(crate) const SOURCES_MAX: i64 = 20;

/// Pourquoi un lien n'est pas ajouté.
#[derive(Debug)]
pub enum Refus {
    SansLien,
    PlusieursLiens,
    /// Refusé par `sync::validate_url`, avec sa raison.
    Adresse(&'static str),
    /// Déjà dans cette source du compte.
    Deja(i64),
    /// Le compte a déjà [`SOURCES_MAX`] agendas.
    Complet,
    Illisible(Echec),
    TropDEssais(u64),
}

impl Refus {
    /// Ce qui ne va pas, en une phrase.
    pub fn titre(&self) -> &'static str {
        match self {
            Refus::SansLien => "Il n'y a pas de lien dans ce que tu as collé.",
            Refus::PlusieursLiens => "Il y a plusieurs liens dans ce que tu as collé.",
            Refus::Adresse(raison) => raison,
            Refus::Deja(_) => "Cet agenda est déjà dans Survol.",
            Refus::Complet => "Tu as déjà le maximum d'agendas.",
            Refus::Illisible(Echec::Statut(401 | 403)) => "Ce lien refuse l'accès.",
            Refus::Illisible(Echec::Statut(404 | 410)) => "Ce lien ne mène plus à rien.",
            Refus::Illisible(Echec::PasUnCalendrier(_)) => {
                "Ce lien ouvre une page web, pas un agenda."
            }
            Refus::Illisible(Echec::Incomplet) => "L'agenda reçu est incomplet.",
            Refus::Illisible(Echec::TropGros | Echec::TropDeDates) => {
                "Cet agenda est trop gros pour Survol."
            }
            Refus::Illisible(Echec::Redirection(_)) => {
                "Ce lien renvoie vers une adresse que Survol n'ouvre pas."
            }
            Refus::Illisible(
                Echec::Statut(_) | Echec::Delai | Echec::Injoignable | Echec::Reseau,
            ) => "Le site de ce lien ne répond pas.",
            Refus::Illisible(Echec::Google(_)) => "Ton agenda Google n'a pas pu être lu.",
            Refus::TropDEssais(_) => "Trop d'essais d'affilée.",
        }
    }

    /// Quoi faire.
    pub fn conseil(&self) -> String {
        let texte = match self {
            Refus::SansLien => {
                "Il commence par https:// ou webcal://. Copie-le en entier, puis colle-le ici."
            }
            Refus::PlusieursLiens => {
                "Garde seulement celui de l'agenda\u{a0}: il contient souvent «\u{a0}ical\u{a0}» ou «\u{a0}.ics\u{a0}»."
            }
            Refus::Adresse(_) => {
                "Copie le lien en entier depuis le site de l'agenda. S'il est toujours refusé, demande un lien iCal en https:// à la personne qui tient cet agenda."
            }
            Refus::Deja(_) => "Il se met à jour tout seul, toutes les heures.",
            Refus::Illisible(Echec::Statut(401 | 403 | 404 | 410)) => {
                "Il a peut-être expiré ou été remplacé. Reprends un lien neuf sur le site de l'agenda, puis colle-le ici."
            }
            Refus::Illisible(Echec::PasUnCalendrier(_)) => {
                "C'est sans doute l'adresse de la page où tu lis l'agenda. Il faut le lien iCal\u{a0}: choisis ton agenda plus haut, ses étapes t'aident à le trouver."
            }
            Refus::Illisible(Echec::Incomplet) => {
                "Le lien est bon, mais le site n'a pas tout envoyé. Réessaie dans quelques minutes\u{a0}; si ça continue, reprends un lien neuf sur le site de l'agenda."
            }
            Refus::Illisible(Echec::TropGros) => {
                "La limite est de 5\u{a0}Mo. Choisis moins de semaines sur le site de l'agenda, ou un agenda plus petit."
            }
            Refus::Illisible(Echec::Redirection(_)) => {
                "Reprends le lien iCal sur le site de l'agenda, sans passer par un lien raccourci."
            }
            Refus::Illisible(Echec::Google(_)) => "Réessaie dans quelques minutes.",
            Refus::Illisible(_) => {
                "Vérifie que le lien est entier, ou réessaie dans quelques minutes."
            }
            Refus::Complet => return complet(),
            Refus::TropDEssais(attente) => return format!("Réessaie dans {attente}\u{a0}s."),
        };
        texte.to_string()
    }

    /// La source qui a déjà ce lien.
    pub fn deja(&self) -> Option<i64> {
        match self {
            Refus::Deja(id) => Some(*id),
            _ => None,
        }
    }
}

#[derive(Template)]
#[template(path = "calendar/ajouter.html")]
struct AjouterPage {
    shell: Shell,
    /// Nom de l'espace où iront les cours.
    espace: String,
    /// Le lien vient de la page Membres, pour ce groupe : (espace, nom).
    groupe: Option<(i64, String)>,
    refus: Option<Refus>,
    /// Google est réglé sur ce serveur : son agenda s'ajoute en un geste.
    google: bool,
}

impl AjouterPage {
    /// En-tête du téléphone.
    fn titre(&self) -> &'static str {
        if self.groupe.is_some() {
            "Agenda du groupe"
        } else {
            "Agenda"
        }
    }
}

#[derive(Template)]
#[template(path = "calendar/source.html")]
struct SourcePage {
    shell: Shell,
    id: i64,
    nom: String,
    space_id: i64,
    /// « 42 dates trouvées » ; un agenda encore vide est ajouté quand même.
    bilan: String,
    vide: bool,
    /// La dernière lecture a échoué (`calendar::lecture_ratee`).
    erreur: Option<String>,
    /// « Droit, lundi à 8 h 30 » ; `None` si aucun cours n'est à venir.
    prochain: Option<String>,
    agenda_href: String,
    /// Le groupe avec qui il est partagé.
    partage: Option<String>,
    /// Le groupe avec qui il est proposé de le partager.
    cible: Option<Cible>,
    rappel: Option<Rappel>,
}

/// « Me prévenir 10 min avant chaque cours ». Absent sans date, en lecture seule,
/// ou si un autre délai est déjà choisi dans Réglages › Notifications.
pub(crate) struct Rappel {
    /// Clé publique des notifications (VAPID).
    pub cle: String,
    pub actif: bool,
}

impl Rappel {
    pub(crate) async fn lire(state: &AppState, ctx: &Ctx) -> AppResult<Option<Self>> {
        let minutes = crate::push::prefs(&state.db, ctx.user.id).await?.courses;
        if crate::DEMO || ctx.lecture_seule || ![0, crate::push::COURS_AVANT].contains(&minutes) {
            return Ok(None);
        }
        let vapid = crate::push::vapid(state)
            .await
            .map_err(AppError::Internal)?;
        Ok(Some(Self {
            cle: vapid.public.clone(),
            actif: minutes > 0,
        }))
    }
}

impl SourcePage {
    /// En-tête du téléphone.
    fn titre(&self) -> &'static str {
        if self.cible.is_some() || self.partage.is_some() {
            "Agenda du groupe"
        } else {
            "Agenda"
        }
    }
}

/// « Partager avec les 26 autres » : ce que le groupe verra, avant de décider.
struct Cible {
    id: i64,
    nom: String,
    /// Les personnes de l'espace, sans soi.
    autres: i64,
    /// Trois dates à venir, telles que le groupe les verra.
    exemples: Vec<String>,
}

#[derive(Deserialize)]
pub struct LienForm {
    lien: String,
    /// L'espace avec qui le partager ensuite (page Membres) ; absent : pour soi.
    espace: Option<i64>,
}

#[derive(Deserialize)]
pub struct SourceQuery {
    /// L'espace avec qui proposer de le partager.
    partager: Option<i64>,
}

#[derive(Deserialize)]
pub struct SourceForm {
    name: String,
    space_id: i64,
}

/// L'unique lien d'un texte collé, même entouré d'espaces ou de mots.
fn lien(colle: &str) -> Result<String, Refus> {
    let mut liens: Vec<&str> = colle
        .split(|c: char| {
            c.is_whitespace() || c.is_control() || "<>\"«»\u{200b}\u{feff}".contains(c)
        })
        .filter_map(|mot| {
            let minuscules = mot.to_ascii_lowercase();
            let debut = ["https://", "http://", "webcal://"]
                .iter()
                .filter_map(|schema| minuscules.find(*schema))
                .min()?;
            // La ponctuation de la phrase autour n'est pas dans le lien.
            Some(mot[debut..].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '\'']))
        })
        .collect();
    liens.sort_unstable();
    liens.dedup();
    match liens.as_slice() {
        [] => Err(Refus::SansLien),
        [seul] => Ok((*seul).to_string()),
        _ => Err(Refus::PlusieursLiens),
    }
}

/// Le nom proposé, d'après le site du lien. Il se change ensuite.
fn nom_devine(url: &str) -> &'static str {
    let Ok(url) = Url::parse(url) else {
        return "Agenda";
    };
    // Le domaine et le chemin seulement : les paramètres portent le jeton.
    let adresse = format!("{}{}", url.host_str().unwrap_or_default(), url.path()).to_lowercase();
    [
        ("hyperplanning", "Hyperplanning"),
        ("pronote", "Pronote"),
        ("calendar.google.com", "Google Agenda"),
        ("outlook.", "Outlook"),
        ("icloud.com", "Calendrier Apple"),
    ]
    .iter()
    .find(|(indice, _)| adresse.contains(*indice))
    .map_or("Agenda", |(_, nom)| *nom)
}

/// L'espace proposé : celui où l'on est, s'il est à soi seul. Depuis Perso, qui
/// montre tout, un groupe ou un espace archivé : École s'il existe, sinon Perso.
pub(super) async fn espace<'a>(db: &SqlitePool, ctx: &'a Ctx) -> AppResult<&'a Space> {
    let ici = &ctx.active;
    if ici.mine
        && !ici.is_overview()
        && !ici.archived
        && !crate::spaces::vu_par_d_autres(db, ici.id).await?
    {
        return Ok(ici);
    }
    Ok(ctx
        .spaces
        .iter()
        .find(|s| s.mine && s.slug == "ecole")
        .or_else(|| ctx.spaces.iter().find(|s| s.is_overview()))
        .unwrap_or(&ctx.active))
}

/// « demain à 8 h 30 », « lundi à 10 h », « lundi 4 janvier à 8 h 30 » ; sans
/// l'heure pour une journée entière.
fn quand(debut: i64, journee: bool, now: i64) -> String {
    let jour = time::paris_date(debut);
    let nom = match (jour - time::paris_date(now)).num_days() {
        0 => "aujourd'hui".to_string(),
        1 => "demain".to_string(),
        2..=6 => time::weekday(jour.weekday()).to_string(),
        _ => time::weekday_day_month(jour),
    };
    if journee {
        nom
    } else {
        format!("{nom} à {}", time::hm(debut))
    }
}

/// La source du compte qui a déjà ce lien. Pas celle qu'un membre parti lui a
/// laissée : elle s'effacera avec le groupe, la sienne lui restera.
async fn deja(state: &AppState, user: i64, url: &str) -> AppResult<Option<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM calendar_sources WHERE user_id = ? AND ical_empreinte = ? AND confie = 0",
    )
    .bind(user)
    .bind(liens::empreinte(url))
    .fetch_optional(&state.db)
    .await?)
}

/// Le refus au-delà de [`SOURCES_MAX`], et quoi faire.
pub(crate) fn complet() -> String {
    format!(
        "{SOURCES_MAX} agendas au plus\u{a0}: retires-en un dans Réglages › Agenda et tâches pour en ajouter un autre."
    )
}

/// Lectures d'agendas à la demande d'un compte : un lien ajouté (cette page,
/// l'API, `/add agenda`) ou « Rafraîchir » (site, API, app), qui compte pour une
/// quel que soit le nombre d'agendas : 10 d'un coup, puis une toutes les 30 secondes.
pub fn debit() -> DefaultKeyedRateLimiter<i64> {
    DefaultKeyedRateLimiter::keyed(ratelimit::quota(10, Duration::from_secs(30)))
}

/// Lit le flux, puis enregistre la source et ses cours ; rien n'est gardé s'il
/// est refusé. `url` sort de `sync::validate_url`, `space` est déjà vérifié.
pub async fn ajouter(
    state: &AppState,
    user: i64,
    space: i64,
    url: &str,
) -> AppResult<Result<i64, Refus>> {
    if let Some(id) = deja(state, user, url).await? {
        return Ok(Err(Refus::Deja(id)));
    }
    let siennes: i64 =
        sqlx::query_scalar("SELECT count(*) FROM calendar_sources WHERE user_id = ?")
            .bind(user)
            .fetch_one(&state.db)
            .await?;
    if siennes >= SOURCES_MAX {
        return Ok(Err(Refus::Complet));
    }
    if let Err(attente) = ratelimit::passer(&state.debit_flux, &user) {
        return Ok(Err(Refus::TropDEssais(attente)));
    }
    let flux = match sync::lire(state, user, url).await {
        Ok(flux) => flux,
        Err(echec) => return Ok(Err(Refus::Illisible(echec))),
    };
    let now = time::now();
    // Deux envois en même temps : un seul entre, et le plafond tient.
    let mut tx = state.db.begin().await?;
    let ajout = sqlx::query(
        "INSERT INTO calendar_sources (id, user_id, space_id, name, ical_url, created_at)
         SELECT (SELECT dernier + 1 FROM calendar_numero), ?1, ?2, ?3, '', ?5
          WHERE NOT EXISTS (SELECT 1 FROM calendar_sources WHERE user_id = ?1 AND ical_empreinte = ?4 AND confie = 0)
            AND (SELECT count(*) FROM calendar_sources WHERE user_id = ?1) < ?6",
    )
    .bind(user)
    .bind(space)
    .bind(nom_devine(url))
    .bind(liens::empreinte(url))
    .bind(now)
    .bind(SOURCES_MAX)
    .execute(&mut *tx)
    .await?;
    if ajout.rows_affected() == 0 {
        drop(tx);
        let refus = deja(state, user, url).await?;
        return Ok(Err(refus.map_or(Refus::Complet, Refus::Deja)));
    }
    let id = ajout.last_insert_rowid();
    liens::poser(&mut tx, id, url).await?;
    tx.commit().await?;
    let comparaison = Comparaison::de(state.config.changements);
    sync::ranger(&state.db, id, Some(url), &flux, now, comparaison).await?;
    tracing::info!(events = flux.events.len(), "agenda iCal ajouté");
    Ok(Ok(id))
}

/// L'Agenda coupé (Réglages › Outils) : ces pages n'existent pas. Masqué dans
/// l'espace ouvert seulement, on peut quand même ajouter ses cours.
pub(super) fn permis(ctx: &Ctx) -> AppResult<()> {
    if ctx.tools.is_cut("calendar") {
        return Err(AppError::NotFound);
    }
    Ok(())
}

/// `GET /calendar/ajouter`
pub async fn page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    permis(&ctx)?;
    Ok(web::html(AjouterPage {
        espace: espace(&state.db, &ctx).await?.name.clone(),
        groupe: None,
        refus: None,
        google: state.config.google.is_some(),
        shell: ctx.shell("calendar").await?,
    }))
}

/// `POST /calendar/ajouter` : le lien collé. Ajouté, il mène à sa page ;
/// refusé, la même page dit pourquoi, sans le lien. Collé pour un groupe, il
/// reste privé, rangé chez soi : sa page montre les dates avant de le partager.
pub async fn envoyer(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<LienForm>,
) -> AppResult<Response> {
    permis(&ctx)?;
    let groupe = match form.espace {
        Some(id) => Some(groupe::ouvert(&ctx, id)?),
        None => None,
    };
    let chez = espace(&state.db, &ctx).await?;
    let url = lien(&form.lien).and_then(|lien| sync::validate_url(&lien).map_err(Refus::Adresse));
    let ajout = match url {
        Ok(url) => ajouter(&state, ctx.user.id, chez.id, &url).await?,
        Err(refus) => Err(refus),
    };
    let refus = match (ajout, groupe) {
        // Un lien déjà dans Survol se partage tel quel, sans une deuxième lecture.
        (Ok(id) | Err(Refus::Deja(id)), Some(groupe)) => {
            return Ok(see_other(&format!(
                "/calendar/sources/{id}?partager={}",
                groupe.id
            )));
        }
        (Ok(id), None) => return Ok(see_other(&format!("/calendar/sources/{id}"))),
        (Err(refus), _) => refus,
    };
    let page = AjouterPage {
        espace: chez.name.clone(),
        groupe: groupe.map(|g| (g.id, g.name.clone())),
        refus: Some(refus),
        google: state.config.google.is_some(),
        shell: ctx.shell("calendar").await?,
    };
    Ok((StatusCode::UNPROCESSABLE_ENTITY, web::html(page)).into_response())
}

/// `GET /calendar/sources/{id}` : ce qu'on y a trouvé, son nom et son espace.
pub async fn source(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<SourceQuery>,
) -> AppResult<Response> {
    permis(&ctx)?;
    let now = time::now();
    let (nom, space_id, erreur, lu, partagee, total): (String, i64, Option<String>, Option<i64>, bool, i64) = sqlx::query_as(
        "SELECT name, space_id, last_error, last_fetched_at, partagee, (SELECT count(*) FROM calendar_events WHERE source_id = s.id)
           FROM calendar_sources s WHERE s.id = ? AND s.user_id = ?",
    )
    .bind(id)
    .bind(ctx.user.id)
    .fetch_optional(&state.db)
    .await?
    .ok_or(AppError::NotFound)?;
    let a_venir: Vec<(String, String, i64, bool)> = sqlx::query_as(
        "SELECT title, location, starts_at, all_day FROM calendar_events
          WHERE source_id = ? AND starts_at > ? ORDER BY starts_at LIMIT 3",
    )
    .bind(id)
    .bind(now)
    .fetch_all(&state.db)
    .await?;
    let prochain = a_venir.first();
    let jour = time::paris_date(prochain.map_or(now, |(_, _, debut, _)| *debut));
    let cible = match query.partager {
        Some(espace) if !partagee => {
            let espace = groupe::ouvert(&ctx, espace)?;
            Some(Cible {
                id: espace.id,
                nom: espace.name.clone(),
                autres: groupe::personnes(&state.db, espace.id).await? - 1,
                exemples: a_venir
                    .iter()
                    .map(|(titre, lieu, debut, journee)| {
                        let quand = quand(*debut, *journee, now);
                        match lieu.trim() {
                            "" => format!("{titre}, {quand}"),
                            lieu => format!("{titre}, {quand}, {lieu}"),
                        }
                    })
                    .collect(),
            })
        }
        _ => None,
    };
    let partage = partagee
        .then(|| ctx.space_by_id(space_id).map(|s| s.name.clone()))
        .flatten();
    Ok(web::html(SourcePage {
        id,
        nom,
        space_id,
        bilan: match total {
            0 => "Ton agenda est ajouté".into(),
            // Un agenda n'est pas toujours celui d'une école : des dates, pas des cours.
            n => {
                let accord = if n == 1 { "trouvée" } else { "trouvées" };
                format!("{} {accord}", groupe::dates(n))
            }
        },
        vide: total == 0,
        erreur: erreur.map(|e| super::lecture_ratee(&e, lu, now)),
        prochain: prochain.map(|(titre, _, debut, journee)| {
            format!("{}, {}", ical::subject(titre), quand(*debut, *journee, now))
        }),
        partage,
        rappel: if total == 0 || cible.is_some() {
            None
        } else {
            Rappel::lire(&state, &ctx).await?
        },
        cible,
        agenda_href: calendar_url(&ctx, space_id, jour),
        shell: ctx.shell("calendar").await?,
    }))
}

/// `POST /calendar/sources/{id}` : son nom et son espace. Partagé avec un groupe,
/// il n'en change pas : il passerait à un autre groupe sans confirmation.
pub async fn modifier(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<SourceForm>,
) -> AppResult<Response> {
    permis(&ctx)?;
    let space = ctx.space_by_id(form.space_id).ok_or(AppError::NotFound)?;
    let nom: String = form
        .name
        .trim()
        .chars()
        .take(SOURCE_NAME_MAX_CHARS)
        .collect();
    let retour = see_other(&format!("/calendar/sources/{id}"));
    if nom.is_empty() {
        ctx.flash_error("Donne un nom à cet agenda.").await?;
        return Ok(retour);
    }
    let change = sqlx::query(
        "UPDATE calendar_sources SET name = ?, space_id = CASE WHEN partagee = 1 THEN space_id ELSE ? END
          WHERE id = ? AND user_id = ?",
    )
    .bind(&nom)
    .bind(space.id)
    .bind(id)
    .bind(ctx.user.id)
    .execute(&state.db)
    .await?;
    if change.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    ctx.flash_ok("Agenda modifié").await?;
    Ok(retour)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn un_seul_lien_dans_le_texte_colle() {
        for colle in [
            "https://edt.example.fr/a.ics?k=1",
            "  https://edt.example.fr/a.ics?k=1\n",
            "Mon lien : https://edt.example.fr/a.ics?k=1.",
            "«\u{a0}https://edt.example.fr/a.ics?k=1\u{a0}»",
            "<https://edt.example.fr/a.ics?k=1>",
            "(https://edt.example.fr/a.ics?k=1)",
            "https://edt.example.fr/a.ics?k=1 https://edt.example.fr/a.ics?k=1",
        ] {
            assert_eq!(
                lien(colle).unwrap(),
                "https://edt.example.fr/a.ics?k=1",
                "{colle}"
            );
        }
        assert_eq!(
            lien("WebCal://edt.example.fr/a.ics").unwrap(),
            "WebCal://edt.example.fr/a.ics"
        );
        // Une adresse dans les paramètres d'une autre n'en fait pas deux.
        assert_eq!(
            lien("https://a.example/?u=https://b.example/x.ics").unwrap(),
            "https://a.example/?u=https://b.example/x.ics"
        );
        for vide in ["", "   ", "mon emploi du temps", "Edt.ics"] {
            assert!(matches!(lien(vide), Err(Refus::SansLien)), "{vide}");
        }
        assert!(matches!(
            lien("https://a.example/a.ics ou webcal://b.example/b.ics"),
            Err(Refus::PlusieursLiens)
        ));
    }

    #[test]
    fn le_nom_se_devine_sans_les_parametres() {
        for (url, nom) in [
            (
                "https://hyperplanning.ecole.fr/ical/Edt.ics",
                "Hyperplanning",
            ),
            ("https://ecole.fr/pronote/ical/Edt.ics?k=1", "Pronote"),
            (
                "https://calendar.google.com/calendar/ical/x/basic.ics",
                "Google Agenda",
            ),
            (
                "https://outlook.office365.com/owa/calendar/x/calendar.ics",
                "Outlook",
            ),
            (
                "https://p01-caldav.icloud.com/published/2/x",
                "Calendrier Apple",
            ),
            ("https://edt.ecole.fr/a.ics?k=pronote", "Agenda"),
        ] {
            assert_eq!(nom_devine(url), nom, "{url}");
        }
    }

    #[test]
    fn le_prochain_cours_se_dit_simplement() {
        let a = |mois, jour, heure, minute| {
            time::local_to_ts(
                NaiveDate::from_ymd_opt(2026, mois, jour)
                    .unwrap()
                    .and_hms_opt(heure, minute, 0)
                    .unwrap(),
                time::PARIS,
            )
        };
        // Mercredi 2 décembre 2026.
        let now = a(12, 2, 7, 0);
        assert_eq!(quand(a(12, 2, 8, 30), false, now), "aujourd'hui à 08:30");
        assert_eq!(quand(a(12, 3, 10, 0), false, now), "demain à 10:00");
        assert_eq!(quand(a(12, 7, 8, 5), false, now), "lundi à 08:05");
        assert_eq!(
            quand(a(12, 14, 14, 0), false, now),
            "lundi 14 décembre à 14:00"
        );
        assert_eq!(quand(a(12, 3, 0, 0), true, now), "demain");
    }
}
