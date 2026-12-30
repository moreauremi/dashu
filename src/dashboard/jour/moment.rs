//! Un moment et son fil (SPEC, « Un moment et son fil ») : la page d'un
//! événement de l'agenda, sa note préparée, la dernière séance du même sujet,
//! et ce qu'on note « pour la prochaine fois ».
//!
//! Un lien (`moment_liens`) rattache une note ou une tâche à un événement,
//! compte par compte. Les événements reçus par lien iCal sont effacés et
//! recréés à chaque relecture : le lien garde leur `uid`, et une copie du titre
//! et de l'heure que [`suivre_source`] remet à jour. On retrouve donc une note
//! par son jour et son nom, sans relire l'`uid`.
//!
//! Le sujet d'un événement est son nom ([`nom`]), sauf correction du compte
//! (`moment_sujets`). Deux événements du même sujet et du même espace forment
//! un fil. Un cours annulé garde son sujet, mais n'est jamais « la dernière
//! fois » ni la prochaine.

use std::collections::{BTreeMap, HashMap};

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::Response;
use chrono::{Datelike, Days, NaiveDate};
use serde::Deserialize;
use sqlx::{SqliteConnection, SqlitePool};

use super::{Evenement, NOTES_MAX, SEPARATEUR, evenement};
use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::calendar::ical;
use crate::commands::fold;
use crate::notes::{self as contenu, cle, markdown};
use crate::spaces::SpaceTag;
use crate::time;
use crate::web::{self, AppError, AppResult, see_other};

/// Événements relus, avant ou après, pour trouver la séance voisine.
// raccourci : un titre n'est pas rangé par sujet, on relit les 300 plus proches de l'espace ; à filtrer en base si deux séances du même sujet sont plus éloignées que cela.
const LUS: i64 = 300;
/// Sujets proposés quand on corrige.
const SUJETS_MAX: usize = 30;
const EXTRAIT_MAX: usize = 240;
/// Le nom que `ical` donne à un événement qui n'en a pas : ce n'est pas un sujet.
const SANS_TITRE: &str = "(sans titre)";
/// Les parties de la note préparée ; le début d'une note se lit après « Pendant ».
const PENDANT: &str = "\n## Pendant\n";
const A_FAIRE: &str = "\n## À faire\n";

/// Cherche puis crée : deux touchers rapprochés passent l'un après l'autre, le
/// second trouve la note du premier. Un verrou de processus suffit : un seul
/// binaire par base.
static CREATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Ce qui désigne un moment : l'identifiant d'une ligne de l'agenda change à
/// chaque relecture, et le nom d'un rendez-vous n'a rien à faire dans une
/// adresse (historique, journaux).
#[derive(Deserialize)]
pub struct Cible {
    espace: i64,
    debut: i64,
    empreinte: String,
    /// Celui d'un autre membre : un cours peut avoir le même titre à la même heure.
    #[serde(default)]
    evenement: Option<i64>,
}

/// Le début du SHA-256 d'un titre : assez pour le reconnaître parmi les
/// quelques événements qui commencent au même instant.
pub(super) fn empreinte(titre: &str) -> String {
    let mut hex = crate::auth::tokens::hash(titre);
    hex.truncate(12);
    hex
}

/// `autre` : l'événement d'un autre membre ([`Evenement::autre`]).
pub(super) fn requete(espace: i64, debut: i64, titre: &str, autre: Option<i64>) -> String {
    let evenement = autre.map_or_else(String::new, |id| format!("&evenement={id}"));
    format!(
        "espace={espace}&debut={debut}&empreinte={}{evenement}",
        empreinte(titre)
    )
}

/// L'adresse de la page d'un moment.
pub(crate) fn adresse(espace: i64, debut: i64, titre: &str, autre: Option<i64>) -> String {
    format!("/moment?{}", requete(espace, debut, titre, autre))
}

/// L'événement, dans l'agenda du compte ; 404 sinon.
async fn trouver(db: &SqlitePool, ctx: &Ctx, c: &Cible) -> AppResult<Evenement> {
    if ctx.tools.is_cut("calendar") || ctx.space_by_id(c.espace).is_none() {
        return Err(AppError::NotFound);
    }
    let mut ensemble: Vec<Evenement> = sqlx::query_as(evenement!(
        "e.space_id = ?2 AND e.starts_at = ?3 ORDER BY e.auteur IS NOT NULL, e.event_id DESC"
    ))
    .bind(ctx.user.id)
    .bind(c.espace)
    .bind(c.debut)
    .fetch_all(db)
    .await?;
    ensemble.retain(|e| empreinte(&e.title) == c.empreinte);
    // Celui que nomme l'adresse, d'abord ; le tri garde l'ordre des autres.
    ensemble.sort_by_key(|e| c.evenement.is_none() || e.autre() != c.evenement);
    ensemble.into_iter().next().ok_or(AppError::NotFound)
}

/// Le nom d'un événement, sans ses détails : « CEJM - MARTIN P. - A03 » donne
/// « CEJM ». Hors d'une école, un seul tiret est écrit à la main : « Point -
/// Maison Brun » reste entier, ce n'est pas « Point - Atelier Mésange ».
pub(crate) fn nom(titre: &str, ecole: bool) -> String {
    if ecole || titre.matches(" - ").count() > 1 {
        super::matiere(titre)
    } else {
        super::court(titre)
    }
}

/// « jeudi 7 janvier », avec l'année si ce n'est pas celle-ci.
pub(super) fn jour_dit(date: NaiveDate, aujourdhui: NaiveDate) -> String {
    if date.year() == aujourdhui.year() {
        time::weekday_day_month(date)
    } else {
        time::date_long(date)
    }
}

// ------------------------------------------------------------------ Le sujet

/// Les corrections du compte : (espace, nom d'un événement) vers son sujet.
#[derive(Default)]
pub(super) struct Sujets(HashMap<(i64, String), String>);

impl Sujets {
    pub(super) async fn lire(db: &SqlitePool, user: i64) -> AppResult<Self> {
        let rows: Vec<(i64, String, String)> =
            sqlx::query_as("SELECT space_id, nom, sujet FROM moment_sujets WHERE user_id = ?")
                .bind(user)
                .fetch_all(db)
                .await?;
        Ok(Self(
            rows.into_iter()
                .map(|(espace, nom, sujet)| {
                    ((espace, nom), ical::titre_d_avant(&sujet).to_string())
                })
                .collect(),
        ))
    }

    /// De quoi parle un événement de ce nom ; `None` : rien, il reste sans fil.
    fn de(&self, espace: i64, nom: &str) -> Option<String> {
        let d_avant = ical::titre_d_avant(nom);
        // D'abord le choix déjà fait sous « Cours annulé : Maths ».
        let choisi = [nom, d_avant]
            .iter()
            .find_map(|n| self.0.get(&(espace, fold(n))));
        match choisi {
            Some(sujet) => (!sujet.is_empty()).then(|| sujet.clone()),
            None => (d_avant != SANS_TITRE).then(|| d_avant.to_string()),
        }
    }

    /// Ceux qui parlent du même sujet que `nom`.
    fn meme<'a>(&'a self, espace: i64, nom: &str) -> impl Fn(&str) -> bool + 'a {
        let sujet = self.de(espace, nom).map(|s| fold(&s));
        move |autre| sujet.is_some() && self.de(espace, autre).map(|s| fold(&s)) == sujet
    }

    /// Les notes du même sujet rangées dans `ou`, avec leur jour, de la plus
    /// récente à la plus ancienne. `espace` et `ecole` : ceux de l'événement.
    pub(super) fn du_sujet<'a>(
        &self,
        notes: &'a [Note],
        ou: i64,
        (espace, ecole): (i64, bool),
        nom: &str,
    ) -> Vec<(&'a Note, NaiveDate)> {
        let meme = self.meme(espace, nom);
        let mut fil: Vec<_> = notes
            .iter()
            .filter(|n| n.space_id == ou)
            .filter_map(|n| Some((n, n.lien.as_ref()?)))
            .filter(|(_, l)| meme(&l.nom(ecole)))
            .map(|(n, l)| (n, time::paris_date(l.debut)))
            .collect();
        fil.sort_by_key(|(n, jour)| std::cmp::Reverse((*jour, n.id)));
        fil
    }

    pub(super) fn fil<'a>(&self, notes: &'a [Note], e: &Evenement) -> Vec<(&'a Note, NaiveDate)> {
        self.du_sujet(notes, e.fil, (e.space_id, e.ecole), &e.nom())
    }
}

/// La première séance du même sujet à partir de `de`.
pub(super) async fn prochaine(
    db: &SqlitePool,
    user: i64,
    sujets: &Sujets,
    (espace, nom): (i64, &str),
    de: i64,
) -> AppResult<Option<Evenement>> {
    let suite = sqlx::query_as(evenement!(
        "e.space_id = ?2 AND e.starts_at >= ?3 ORDER BY e.starts_at LIMIT ?4"
    ));
    voisine(db, suite, user, sujets, (espace, nom), de).await
}

/// La dernière séance du même sujet avant `jour`, avec ou sans note.
async fn precedente(
    db: &SqlitePool,
    user: i64,
    sujets: &Sujets,
    e: &Evenement,
    jour: NaiveDate,
) -> AppResult<Option<Evenement>> {
    let suite = sqlx::query_as(evenement!(
        "e.space_id = ?2 AND e.starts_at < ?3 ORDER BY e.starts_at DESC LIMIT ?4"
    ));
    let avant = time::day_start(jour);
    voisine(db, suite, user, sujets, (e.space_id, &e.nom()), avant).await
}

type Lecture<'q> =
    sqlx::query::QueryAs<'q, sqlx::Sqlite, Evenement, sqlx::sqlite::SqliteArguments<'q>>;

async fn voisine(
    db: &SqlitePool,
    lecture: Lecture<'_>,
    user: i64,
    sujets: &Sujets,
    (espace, nom): (i64, &str),
    borne: i64,
) -> AppResult<Option<Evenement>> {
    let lus = lecture
        .bind(user)
        .bind(espace)
        .bind(borne)
        .bind(LUS)
        .fetch_all(db)
        .await?;
    let meme = sujets.meme(espace, nom);
    Ok(lus
        .into_iter()
        .find(|e| ical::sans_annulation(&e.title).is_none() && meme(&e.nom())))
}

// ------------------------------------------------------------------ La note

pub(super) struct Note {
    pub(super) id: i64,
    pub(super) space_id: i64,
    titre: String,
    /// En lecture seule pour ce compte : elle se lit, mais il lui faut la sienne.
    verrouillee: bool,
    /// Le moment auquel elle tient.
    pub(super) lien: Option<Lien>,
}

pub(super) struct Lien {
    event_id: Option<i64>,
    /// Le titre de l'événement, ou le nom lu dans celui de la note.
    titre: String,
    pub(super) debut: i64,
    /// Faux : lu dans le titre d'une note d'avant les liens.
    vrai: bool,
}

impl Lien {
    /// `ecole` : l'événement est dans une école. La note peut être ailleurs.
    pub(super) fn nom(&self, ecole: bool) -> String {
        if self.vrai {
            nom(&self.titre, ecole)
        } else {
            self.titre.clone()
        }
    }
}

/// « Bloc 2 – SQL – 1er mars 2027 » : le nom et le jour d'une note de cours.
fn lire_titre(titre: &str) -> Option<(&str, NaiveDate)> {
    let (nom, date) = titre.trim().rsplit_once(SEPARATEUR)?;
    let mots: Vec<&str> = date.split_whitespace().collect();
    let [jour, mois, annee] = mots.as_slice() else {
        return None;
    };
    let mois = (0..12).find(|&m| time::month_name(m) == mois.to_lowercase())?;
    let jour = jour.trim_end_matches("er").parse().ok()?;
    NaiveDate::from_ymd_opt(annee.parse().ok()?, mois + 1, jour).map(|date| (nom.trim(), date))
}

type NoteLue = (
    i64,
    i64,
    String,
    bool,
    Option<i64>,
    Option<String>,
    Option<i64>,
);

/// Les notes que le compte peut lire, les plus récentes d'abord.
// raccourci : tous les titres sont déchiffrés (quelques microsecondes chacun), à borner si un compte dépasse quelques milliers de notes.
pub(super) async fn notes(db: &SqlitePool, ctx: &Ctx) -> AppResult<Vec<Note>> {
    let rows: Vec<NoteLue> = sqlx::query_as(concat!(
        "SELECT n.id, n.space_id, n.title, ",
        crate::verrou::verrouille!("n"),
        ", l.event_id, l.titre, l.debut
         FROM notes n LEFT JOIN moment_liens l ON l.note_id = n.id AND l.user_id = ?1
         WHERE n.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
           AND (n.title <> '' OR l.id IS NOT NULL)
         ORDER BY n.updated_at DESC, n.id DESC"
    ))
    .bind(ctx.user.id)
    .fetch_all(db)
    .await?;
    rows.into_iter()
        .map(
            |(id, space_id, titre, verrouillee, event_id, evenement, debut)| {
                let titre = cle::cle().titre(id, &titre)?;
                let lien = match evenement.zip(debut) {
                    Some((evenement, debut)) => Some(Lien {
                        event_id,
                        titre: evenement,
                        debut,
                        vrai: true,
                    }),
                    None => lire_titre(&titre).map(|(nom, jour)| Lien {
                        event_id: None,
                        titre: nom.to_string(),
                        debut: time::day_start(jour),
                        vrai: false,
                    }),
                };
                Ok(Note {
                    id,
                    space_id,
                    titre,
                    verrouillee,
                    lien,
                })
            },
        )
        .collect()
}

/// La note de ce moment : celle liée à cet événement, sinon celle du même nom
/// ce jour-là, dans l'espace de son fil. Deux séances du même nom le même jour
/// ont la même note.
pub(super) fn note_de<'a>(notes: &'a [Note], e: &Evenement) -> Option<&'a Note> {
    let jour = time::paris_date(e.starts_at);
    let nom = fold(ical::titre_d_avant(&e.nom()));
    // Le nom qu'avaient les notes d'avant les liens.
    let ancien = fold(ical::titre_d_avant(&super::matiere(&e.title)));
    let rang = |n: &Note| {
        let l = n.lien.as_ref().filter(|_| !n.verrouillee)?;
        if e.event_id.is_some() && l.event_id == e.event_id {
            return Some(0);
        }
        if n.space_id != e.fil || time::paris_date(l.debut) != jour {
            return None;
        }
        let autre = fold(ical::titre_d_avant(&l.nom(e.ecole)));
        // Dans un espace partagé, la note liée par le compte passe avant celle
        // d'un autre membre, reconnue à son titre.
        match l.vrai {
            true => (autre == nom).then_some(1),
            false => (autre == nom || autre == ancien).then_some(2),
        }
    };
    notes
        .iter()
        .filter_map(|n| {
            // À rang égal, celle de cette heure-là.
            let ailleurs = n.lien.as_ref().is_none_or(|l| l.debut != e.starts_at);
            rang(n).map(|r| ((r, ailleurs), n))
        })
        .min_by_key(|(r, _)| *r)
        .map(|(_, n)| n)
}

/// L'événement auquel tient une note, s'il est toujours dans l'agenda : la note
/// d'un agenda de groupe est chez soi, pas dans l'espace de l'événement.
pub(super) async fn evenement_de(
    db: &SqlitePool,
    user: i64,
    note: &Note,
) -> AppResult<Option<Evenement>> {
    match note.lien.as_ref().filter(|l| l.vrai) {
        Some(l) => evenement_lie(db, user, (&l.titre, l.debut), note.space_id).await,
        None => Ok(None),
    }
}

async fn evenement_lie(
    db: &SqlitePool,
    user: i64,
    (titre, debut): (&str, i64),
    fil: i64,
) -> AppResult<Option<Evenement>> {
    let lus: Vec<Evenement> = sqlx::query_as(evenement!(
        "e.starts_at = ?2 AND e.title = ?3 ORDER BY e.partagee"
    ))
    .bind(user)
    .bind(debut)
    .bind(titre)
    .fetch_all(db)
    .await?;
    Ok(lus.into_iter().find(|e| e.fil == fil))
}

/// Le moment de la note `id`, rangée dans `espace` : le compte a déjà pu la lire.
async fn moment_lie(
    db: &SqlitePool,
    ctx: &Ctx,
    id: i64,
    espace: i64,
) -> AppResult<Option<Evenement>> {
    if ctx.tools.is_cut("calendar") {
        return Ok(None);
    }
    let lien: Option<(String, i64)> =
        sqlx::query_as("SELECT titre, debut FROM moment_liens WHERE user_id = ? AND note_id = ?")
            .bind(ctx.user.id)
            .bind(id)
            .fetch_optional(db)
            .await?;
    let Some((titre, debut)) = lien else {
        return Ok(None);
    };
    let e = evenement_lie(db, ctx.user.id, (&titre, debut), espace).await?;
    Ok(e.filter(|e| ctx.space_by_id(e.space_id).is_some()))
}

/// Ce que la page d'une note dit de son moment.
pub(crate) struct MomentDeNote {
    /// Celle de sa page, faite de ce qui le désigne ([`Cible`]) : jamais une ligne de l'agenda.
    pub(crate) adresse: String,
    pub(crate) nom: String,
    pub(crate) cours: bool,
    pub(crate) en_cours: bool,
}

pub(crate) async fn de_la_note(
    db: &SqlitePool,
    ctx: &Ctx,
    id: i64,
    espace: i64,
) -> AppResult<Option<MomentDeNote>> {
    let now = time::now();
    Ok(moment_lie(db, ctx, id, espace)
        .await?
        .map(|e| MomentDeNote {
            adresse: adresse(e.space_id, e.starts_at, &e.title, e.autre()),
            nom: e.nom(),
            cours: e.cours(),
            en_cours: !e.all_day && e.starts_at <= now && e.ends_at > now,
        }))
}

/// La note a gardé sa partie « Pendant », et rien n'y est écrit.
pub(crate) fn pendant_vide(texte: &str) -> bool {
    let texte = format!("\n{texte}\n");
    texte.split_once(PENDANT).is_some_and(|(_, suite)| {
        let suite = format!("\n{suite}");
        let ecrit = suite.split_once("\n## ").map_or(suite.as_str(), |(e, _)| e);
        ecrit.trim().is_empty()
    })
}

/// Donne un vrai lien à une note reconnue par son titre, ou une ancre fraîche à
/// celle dont la séance a changé d'heure ([`lier`]). Appelé par des pages qui ne
/// font que lire : un compte en lecture seule n'écrit rien, et un échec (base
/// occupée) attend la prochaine visite sans empêcher l'affichage.
pub(super) async fn adopter(db: &SqlitePool, ctx: &Ctx, note: &Note, e: &Evenement) {
    let deja = note
        .lien
        .as_ref()
        .is_some_and(|l| l.vrai && l.debut == e.starts_at);
    if deja || ctx.lecture_seule {
        return;
    }
    let pose = async {
        let mut conn = db.acquire().await?;
        lier(&mut conn, ctx.user.id, (Some(note.id), None), e).await
    };
    if let Err(error) = pose.await {
        tracing::warn!(%error, "lien d'une note à son moment remis à plus tard");
    }
}

/// Rattache une note, ou une tâche, à un moment du compte. Un lien déjà posé ne
/// change que si son `uid` n'est plus dans l'agenda où il a été posé : une série
/// entière décalée d'une heure change aussi les `uid` de ses dates.
async fn lier(
    conn: &mut SqliteConnection,
    user: i64,
    (note, tache): (Option<i64>, Option<i64>),
    e: &Evenement,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO moment_liens (user_id, note_id, task_id, event_id, titre, debut, uid, source_id)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, COALESCE(a.uid, ''), a.source_id
           FROM (SELECT 1) LEFT JOIN (
             SELECT c.uid, c.source_id
               FROM calendar_events c JOIN agendas_vus s ON s.source_id = c.source_id
              WHERE ?4 IS NULL AND s.user_id = ?1 AND s.space_id = ?7 AND c.starts_at = ?6 AND c.title = ?5
              ORDER BY s.partagee, c.id LIMIT 1) a ON true
          WHERE true
         ON CONFLICT DO UPDATE SET uid = excluded.uid, titre = excluded.titre, debut = excluded.debut,
                                   source_id = excluded.source_id
          WHERE moment_liens.uid <> '' AND excluded.uid <> '' AND NOT EXISTS (
             SELECT 1 FROM calendar_events c JOIN agendas_vus s ON s.source_id = c.source_id
              WHERE s.user_id = ?1 AND c.source_id = moment_liens.source_id AND c.uid = moment_liens.uid)",
    )
    .bind(user)
    .bind(note)
    .bind(tache)
    .bind(e.event_id)
    .bind(&e.title)
    .bind(e.starts_at)
    .bind(e.space_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Après une relecture : les liens de tous ceux qui voient cet agenda suivent
/// leur événement (heure, titre), par son `uid`. Seul l'agenda où le lien a été
/// posé le déplace ; retiré, puis collé à nouveau, le nouveau prend sa suite.
/// Une séance passée ne bouge plus. Un `uid` porté par plusieurs lignes (une série sans son `#`, un flux
/// mal fait) ne dit pas laquelle : le lien garde alors son jour. La transaction
/// tient le verrou d'écriture : les conditions partent du lien (`l.uid`) et de
/// l'index, jamais de chaque événement.
pub(crate) async fn suivre_source(
    conn: &mut SqliteConnection,
    source: i64,
    now: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE moment_liens AS l SET debut = c.starts_at, titre = c.title, source_id = ?1
           FROM calendar_events c JOIN agendas_vus s ON s.source_id = c.source_id
          WHERE c.source_id = ?1 AND c.uid <> '' AND l.user_id = s.user_id AND l.uid = c.uid
            AND l.debut > ?2
            AND (l.source_id = ?1 OR NOT EXISTS (
                SELECT 1 FROM agendas_vus v WHERE v.user_id = l.user_id AND v.source_id = l.source_id))
            AND (instr(l.uid, '#') > 0 OR NOT EXISTS (
                SELECT 1 FROM calendar_events d
                 WHERE d.source_id = ?1 AND d.uid = l.uid AND d.id <> c.id)
             AND NOT EXISTS (
                SELECT 1 FROM calendar_events d
                 WHERE d.source_id = ?1 AND d.uid > l.uid || '#' AND d.uid < l.uid || '$'))",
    )
    .bind(source)
    .bind(now - 86_400)
    .execute(conn)
    .await?;
    Ok(())
}

/// Le début d'une note, en texte nu : ce qui a été écrit pendant, si elle a
/// gardé ses parties, sinon le texte depuis le haut.
fn debut_de_note(texte: &str) -> String {
    let texte = format!("\n{texte}\n");
    let ecrit = texte.split_once(PENDANT).map_or(texte.as_str(), |(_, s)| s);
    let nu = markdown::plain(&ecrit.replace(A_FAIRE, "\n"));
    let nu = nu.split_whitespace().collect::<Vec<_>>().join(" ");
    match nu.char_indices().nth(EXTRAIT_MAX) {
        Some((fin, _)) => format!("{}…", nu[..fin].trim_end()),
        None => nu,
    }
}

/// La dernière séance notée du même sujet.
struct Derniere {
    id: i64,
    titre: String,
    quand: String,
    /// Vide : rien d'écrit.
    extrait: String,
}

async fn derniere(
    db: &SqlitePool,
    fil: &[(&Note, NaiveDate)],
    jour: NaiveDate,
    aujourdhui: NaiveDate,
) -> AppResult<Option<Derniere>> {
    let annule = |n: &Note| {
        n.lien
            .as_ref()
            .is_some_and(|l| ical::sans_annulation(&l.titre).is_some())
    };
    let Some((note, date)) = fil.iter().find(|(n, d)| *d < jour && !annule(n)) else {
        return Ok(None);
    };
    let texte = cle::lire_note(db, note.id).await?.unwrap_or_default().1;
    Ok(Some(Derniere {
        id: note.id,
        titre: note.titre.clone(),
        quand: jour_dit(*date, aujourdhui),
        extrait: debut_de_note(&texte),
    }))
}

/// Du texte ordinaire, dans du Markdown : ses signes restent des signes.
fn neutre(texte: &str) -> String {
    let mut sortie = String::with_capacity(texte.len());
    for c in texte.chars() {
        if "\\`*_[]<>#|~&!".contains(c) {
            sortie.push('\\');
        }
        sortie.push(c);
    }
    sortie
}

/// Le texte d'une note neuve : la date et le lieu, puis « Avant » rempli.
/// `None` pour `avant` : le moment n'a pas de sujet, ou sa dernière séance n'a
/// pas de note.
fn note_preparee(
    e: &Evenement,
    derniere: Option<&Derniere>,
    premiere: bool,
    a_faire: &[&str],
) -> String {
    let mut texte = crate::calendar::capitalize(&time::date_long(time::paris_date(e.starts_at)));
    if !e.all_day {
        texte += &format!(", {}", time::span(e.starts_at, e.ends_at));
    }
    texte += "\n";
    let lieu = super::court_ou_vide(&e.location);
    if !lieu.is_empty() {
        texte += &format!("\nLieu : {}\n", neutre(&lieu));
    }
    texte += "\n## Avant\n";
    if let Some(d) = derniere {
        let extrait = if d.extrait.is_empty() {
            String::new()
        } else {
            format!(" {}", neutre(&d.extrait))
        };
        texte += &format!(
            "\n**La dernière fois, {} :**{extrait} [Ouvrir la note](/notes/{})\n",
            d.quand, d.id
        );
    } else if premiere {
        texte += "\nC'est la première fois : rien à rappeler.\n";
    }
    if !a_faire.is_empty() {
        texte += "\n**À faire pour ce jour :**\n\n";
        for t in a_faire {
            texte += &format!("- {}\n", neutre(t));
        }
    }
    // Sans retour à la ligne final, comme l'éditeur l'écrit : l'ouvrir n'enregistre rien.
    texte + PENDANT + A_FAIRE.trim_end()
}

/// `POST /widgets/aujourdhui/note` : ouvre la note de ce moment, préparée et
/// créée dans l'espace de son fil si elle n'existe pas encore. Une note qui
/// existe n'est jamais touchée.
pub async fn ouvrir_note(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(cible): axum::Form<Cible>,
) -> AppResult<Response> {
    let db = &state.db;
    let e = trouver(db, &ctx, &cible).await?;
    if ctx.tools.is_cut("notes") {
        return Err(AppError::NotFound);
    }
    let _un_a_la_fois = CREATION.lock().await;
    let toutes = notes(db, &ctx).await?;
    let id = match note_de(&toutes, &e) {
        Some(note) => {
            adopter(db, &ctx, note, &e).await;
            note.id
        }
        None => creer_note(db, &ctx, &toutes, &e).await?,
    };
    Ok(see_other(&format!("/notes/{id}?ecrire=1")))
}

async fn creer_note(db: &SqlitePool, ctx: &Ctx, toutes: &[Note], e: &Evenement) -> AppResult<i64> {
    let now = time::now();
    let (jour, aujourdhui) = (time::paris_date(e.starts_at), time::paris_date(now));
    let sujets = Sujets::lire(db, ctx.user.id).await?;
    let avant = derniere(db, &sujets.fil(toutes, e), jour, aujourdhui).await?;
    let premiere = avant.is_none()
        && sujets.de(e.space_id, &e.nom()).is_some()
        && precedente(db, ctx.user.id, &sujets, e, jour)
            .await?
            .is_none();
    let choses = if ctx.tools.is_cut("tasks") {
        Vec::new()
    } else {
        choses(db, ctx, &sujets, e).await?.ici
    };
    let a_faire: Vec<&str> = choses
        .iter()
        .filter(|t| !t.done)
        .map(|t| t.title.as_str())
        .collect();
    let texte = note_preparee(e, avant.as_ref(), premiere, &a_faire);
    let mut tx = db.begin().await?;
    // Toujours une ligne neuve : la note vierge que `create_note` ressert peut
    // être ouverte ailleurs, avec un texte pas encore enregistré.
    let id = sqlx::query(
        "INSERT INTO notes (user_id, space_id, created_at, updated_at) VALUES (?, ?, ?, ?)",
    )
    .bind(ctx.user.id)
    .bind(e.fil)
    .bind(now)
    .bind(now)
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    cle::ecrire(&mut tx, id, &super::titre_de_note(&e.nom(), jour), &texte).await?;
    lier(&mut tx, ctx.user.id, (Some(id), None), e).await?;
    tx.commit().await?;
    Ok(id)
}

// ------------------------------------------------------------------ Les tâches

struct Chose {
    id: i64,
    title: String,
    done: bool,
    /// « aujourd'hui », « jeu. 14 janv. », « sans date »
    quand: String,
    retard: bool,
}

/// « Pour aujourd'hui » et « Pour la prochaine fois » : une partie de la page,
/// et la réponse d'un ajout ou d'une case cochée.
#[derive(Template)]
#[template(path = "dashboard/_moment_choses.html")]
struct Choses {
    requete: String,
    aujourdhui: bool,
    ici: Vec<Chose>,
    ensuite: Vec<Chose>,
    /// Le jour de la prochaine séance connue.
    prochaine: Option<String>,
}

/// Où se montre une tâche du sujet : `Some(true)` le jour du moment (ou en
/// retard ce jour-là), `Some(false)` pour la prochaine fois, `None` plus tard,
/// ou finie avant. `vieille` : cochée un autre jour qu'aujourd'hui.
fn place(
    due: Option<NaiveDate>,
    done: bool,
    vieille: bool,
    jour: NaiveDate,
    prochaine: Option<NaiveDate>,
) -> Option<bool> {
    match due {
        Some(d) if d == jour || d < jour && !done => Some(true),
        Some(d) if d < jour => None,
        Some(d) => prochaine.is_none_or(|p| d <= p).then_some(false),
        None => (!done || !vieille).then_some(false),
    }
}

/// (tâche, titre, faite, échéance, cochée à, événement lié, son titre, son début)
type ChoseLue = (
    i64,
    String,
    bool,
    Option<String>,
    i64,
    Option<i64>,
    String,
    i64,
);

async fn choses(db: &SqlitePool, ctx: &Ctx, sujets: &Sujets, e: &Evenement) -> AppResult<Choses> {
    let aujourdhui = time::paris_date(time::now());
    let (jour, nom_ici) = (time::paris_date(e.starts_at), e.nom());
    let prochaine = date_prochaine(db, ctx, sujets, e).await?;
    let rows: Vec<ChoseLue> = sqlx::query_as(
        "SELECT t.id, t.title, t.done, t.due_date, COALESCE(t.done_at, 0), l.event_id, l.titre, l.debut
         FROM moment_liens l JOIN taches_vues t ON t.id = l.task_id AND t.lecteur = l.user_id
         WHERE l.user_id = ?1 AND t.space_id = ?2
         ORDER BY t.due_date, t.created_at, t.id",
    )
    .bind(ctx.user.id)
    .bind(e.fil)
    .fetch_all(db)
    .await?;
    let meme = sujets.meme(e.space_id, &nom_ici);
    // Sans sujet, un moment ne montre que ce qui a été noté sur lui.
    let ce_moment = |event_id: Option<i64>, nom: &str, debut: i64| {
        event_id.is_some() && event_id == e.event_id
            || fold(nom) == fold(&nom_ici) && time::paris_date(debut) == jour
    };
    let (mut ici, mut ensuite) = (Vec::new(), Vec::new());
    for (id, title, done, due, done_at, event_id, titre, debut) in rows {
        let nom = nom(&titre, e.ecole);
        if !meme(&nom) && !ce_moment(event_id, &nom, debut) {
            continue;
        }
        let vieille = done_at < time::day_start(aujourdhui);
        let date = due
            .as_deref()
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
        let (quand, tard) = crate::tasks::due_label(due.as_deref(), None, aujourdhui);
        let chose = Chose {
            id,
            title,
            done,
            quand: if quand.is_empty() {
                "sans date".into()
            } else {
                quand
            },
            retard: tard && !done,
        };
        match place(date, done, vieille, jour, prochaine) {
            Some(true) => ici.push(chose),
            Some(false) => ensuite.push(chose),
            None => {}
        }
    }
    Ok(Choses {
        requete: requete(e.space_id, e.starts_at, &e.title, e.autre()),
        aujourdhui: jour == aujourdhui,
        ici,
        ensuite,
        prochaine: prochaine.map(|d| jour_dit(d, aujourdhui)),
    })
}

/// Le jour de la prochaine séance du même sujet, après ce moment et pas dans
/// le passé.
async fn date_prochaine(
    db: &SqlitePool,
    ctx: &Ctx,
    sujets: &Sujets,
    e: &Evenement,
) -> AppResult<Option<NaiveDate>> {
    let apres = time::day_start(time::paris_date(e.starts_at) + Days::new(1)).max(time::now());
    let suivante = prochaine(db, ctx.user.id, sujets, (e.space_id, &e.nom()), apres).await?;
    Ok(suivante.map(|s| time::paris_date(s.starts_at)))
}

#[derive(Deserialize)]
pub struct TacheForm {
    titre: String,
}

impl TacheForm {
    fn titre(&self) -> String {
        let max = crate::tasks::TITLE_MAX;
        self.titre.trim().chars().take(max).collect()
    }
}

/// `POST /moment/tache` : une chose pour la prochaine fois. C'est une tâche
/// ordinaire, datée de la prochaine séance si elle est connue.
pub async fn tache(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(cible): Query<Cible>,
    axum::Form(form): axum::Form<TacheForm>,
) -> AppResult<Response> {
    let db = &state.db;
    let e = trouver(db, &ctx, &cible).await?;
    if ctx.tools.is_cut("tasks") {
        return Err(AppError::NotFound);
    }
    let sujets = Sujets::lire(db, ctx.user.id).await?;
    let titre = form.titre();
    if !titre.is_empty() {
        noter(db, &ctx, &sujets, &e, &titre).await?;
    }
    Ok(web::html(choses(db, &ctx, &sujets, &e).await?))
}

/// Crée la tâche dans l'espace du fil, et rend son jour.
async fn noter(
    db: &SqlitePool,
    ctx: &Ctx,
    sujets: &Sujets,
    e: &Evenement,
    titre: &str,
) -> AppResult<Option<NaiveDate>> {
    let jour = date_prochaine(db, ctx, sujets, e).await?;
    let mut tx = db.begin().await?;
    let id = sqlx::query(
        "INSERT INTO tasks (user_id, space_id, title, due_date, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(ctx.user.id)
    .bind(e.fil)
    .bind(titre)
    .bind(jour.map(|d| d.format("%Y-%m-%d").to_string()))
    .bind(time::now())
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    lier(&mut tx, ctx.user.id, (None, Some(id)), e).await?;
    tx.commit().await?;
    Ok(jour)
}

/// `POST /notes/{id}/tache` : le texte choisi sous « À faire », dans la note
/// d'un moment, devient une tâche pour la prochaine fois. Rend la phrase à
/// montrer. Le même texte, pour le même moment, ne donne qu'une tâche.
pub async fn tache_de_note(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<TacheForm>,
) -> AppResult<String> {
    let db = &state.db;
    if ctx.tools.is_cut("tasks") {
        return Err(AppError::NotFound);
    }
    let espace: i64 = sqlx::query_scalar(
        "SELECT space_id FROM notes WHERE id = ?
            AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
    )
    .bind(id)
    .bind(ctx.user.id)
    .fetch_optional(db)
    .await?
    .ok_or(AppError::NotFound)?;
    let e = moment_lie(db, &ctx, id, espace)
        .await?
        .ok_or(AppError::NotFound)?;
    let titre = form.titre();
    if titre.is_empty() {
        return Err(AppError::BadRequest("Choisis d'abord du texte.".into()));
    }
    let deja: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM moment_liens l JOIN tasks t ON t.id = l.task_id
          WHERE l.user_id = ? AND l.titre = ? AND l.debut = ? AND t.space_id = ? AND t.title = ?)",
    )
    .bind(ctx.user.id)
    .bind(&e.title)
    .bind(e.starts_at)
    .bind(e.fil)
    .bind(&titre)
    .fetch_one(db)
    .await?;
    if deja {
        return Ok("Cette tâche existe déjà.".into());
    }
    let sujets = Sujets::lire(db, ctx.user.id).await?;
    Ok(match noter(db, &ctx, &sujets, &e, &titre).await? {
        Some(jour) => format!(
            "Tâche créée pour {}.",
            jour_dit(jour, time::paris_date(time::now()))
        ),
        None => "Tâche créée, sans date.".into(),
    })
}

#[derive(Deserialize)]
pub struct CocheForm {
    tache: i64,
}

/// `POST /moment/coche` : coche ou décoche une tâche depuis la page.
pub async fn coche(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(cible): Query<Cible>,
    axum::Form(form): axum::Form<CocheForm>,
) -> AppResult<Response> {
    let db = &state.db;
    let e = trouver(db, &ctx, &cible).await?;
    if ctx.tools.is_cut("tasks") {
        return Err(AppError::NotFound);
    }
    super::super::basculer(db, ctx.user.id, form.tache).await?;
    let sujets = Sujets::lire(db, ctx.user.id).await?;
    Ok(web::html(choses(db, &ctx, &sujets, &e).await?))
}

// ------------------------------------------------------------------ La page

#[derive(Template)]
#[template(path = "dashboard/moment.html")]
struct Page {
    shell: Shell,
    requete: String,
    /// Ce qui désigne le moment pour créer sa note.
    cible: Cible,
    /// « Aujourd'hui · 14:00 – 16:00 »
    quand: String,
    nom: String,
    /// L'enseignant, la salle : le reste du titre d'un cours.
    details: String,
    lieu: String,
    space: Option<SpaceTag>,
    /// « Matière » pour un vrai cours, « Sujet » sinon.
    mot: &'static str,
    sujet: Option<String>,
    /// Les sujets proposés, et si c'est le bon.
    choix: Vec<(String, bool)>,
    /// Le formulaire d'un événement créé dans Survol.
    modifier: Option<String>,
    /// Qui l'a créé, s'il est à un autre membre du groupe.
    auteur: Option<String>,
    /// L'événement d'un autre : il se signale.
    autre: Option<i64>,
    /// À un autre, dans un espace à soi : l'événement qu'on peut supprimer.
    a_supprimer: Option<i64>,
    /// Le module Notes est allumé.
    notes: bool,
    note: Option<i64>,
    derniere: Option<Derniere>,
    /// Il y a eu une séance, sans note : son jour.
    sans_note: Option<String>,
    /// `None` : le module Tâches est coupé.
    choses: Option<Choses>,
    /// Les autres notes du sujet : (identifiant, titre, jour).
    autres: Vec<(i64, String, String)>,
    /// Les fichiers posés dans la note du moment.
    fichiers: Vec<(i64, String)>,
}

impl Page {
    fn titre(&self) -> &'static str {
        match self.mot {
            "Matière" => "Cours",
            _ => "Événement",
        }
    }
}

/// `GET /moment` : la page d'un moment de l'agenda du compte.
pub async fn page(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(cible): Query<Cible>,
) -> AppResult<Response> {
    let db = &state.db;
    let e = trouver(db, &ctx, &cible).await?;
    // Dans son espace, comme une note ; Perso réunit tous les agendas.
    if e.space_id != ctx.active.id
        && !ctx.active.is_overview()
        && let Some(space) = ctx.space_by_id(e.space_id)
    {
        return Ok(see_other(&crate::spaces::url::prefixed(
            &space.slug,
            &adresse(e.space_id, e.starts_at, &e.title, e.autre()),
        )));
    }
    let aujourdhui = time::paris_date(time::now());
    let jour = time::paris_date(e.starts_at);
    let nom = e.nom();
    let sujets = Sujets::lire(db, ctx.user.id).await?;
    let sujet = sujets.de(e.space_id, &nom);

    let avec_notes = !ctx.tools.is_cut("notes");
    let toutes = if avec_notes {
        notes(db, &ctx).await?
    } else {
        Vec::new()
    };
    let note = note_de(&toutes, &e);
    let mut fichiers = Vec::new();
    if let Some(note) = note {
        adopter(db, &ctx, note, &e).await;
        fichiers = fichiers_de(db, &ctx, note.id).await?;
    }
    let note = note.map(|n| n.id);
    let fil = sujets.fil(&toutes, &e);
    let avant = derniere(db, &fil, jour, aujourdhui).await?;
    let sans_note = if avant.is_none() && sujet.is_some() {
        precedente(db, ctx.user.id, &sujets, &e, jour)
            .await?
            .map(|s| jour_dit(time::paris_date(s.starts_at), aujourdhui))
    } else {
        None
    };
    let choses = if ctx.tools.is_cut("tasks") {
        None
    } else {
        Some(choses(db, &ctx, &sujets, &e).await?)
    };
    let relatif = time::relative_day(jour, aujourdhui);
    let relatif = if (jour - aujourdhui).num_days().abs() > 1 {
        jour_dit(jour, aujourdhui)
    } else {
        relatif
    };
    let mot = if e.cours() { "Matière" } else { "Sujet" };
    Ok(web::html(Page {
        requete: requete(e.space_id, e.starts_at, &e.title, e.autre()),
        quand: if e.all_day {
            format!("{relatif} · toute la journée")
        } else {
            format!("{relatif} · {}", time::span(e.starts_at, e.ends_at))
        },
        details: if nom == super::court(&e.title) {
            String::new()
        } else {
            // Pronote répète la salle dans le titre.
            let details = ical::details(&e.title);
            let details = details.split(" · ").filter(|d| *d != e.location);
            details.collect::<Vec<_>>().join(" · ")
        },
        space: ctx.space_by_id(e.space_id).map(|s| SpaceTag {
            name: s.name.clone(),
            color: s.color.clone(),
        }),
        mot,
        choix: choix(db, &ctx, &sujets, &e, sujet.as_deref()).await?,
        sujet,
        modifier: e
            .event_id
            .filter(|_| e.auteur.is_none())
            .map(|id| format!("/calendar/events/{id}")),
        a_supprimer: e
            .autre()
            .filter(|_| !ctx.lecture_seule && ctx.space_by_id(e.space_id).is_some_and(|s| s.mine)),
        autre: e.autre(),
        auteur: e.auteur,
        notes: avec_notes,
        note,
        autres: fil
            .iter()
            .filter(|(n, _)| Some(n.id) != note && avant.as_ref().is_none_or(|d| d.id != n.id))
            .take(NOTES_MAX)
            .map(|(n, d)| (n.id, n.titre.clone(), jour_dit(*d, aujourdhui)))
            .collect(),
        derniere: avant,
        sans_note,
        choses,
        fichiers,
        nom,
        lieu: e.location,
        cible,
        shell: ctx.shell("calendar").await?,
    }))
}

/// Les fichiers que la note affiche ou cite, s'ils existent toujours.
async fn fichiers_de(db: &SqlitePool, ctx: &Ctx, note: i64) -> AppResult<Vec<(i64, String)>> {
    let texte = cle::lire_note(db, note).await?.unwrap_or_default().1;
    let mut fichiers = Vec::new();
    for id in contenu::attachments(&texte).into_iter().take(NOTES_MAX) {
        let nom: Option<String> = sqlx::query_scalar(
            "SELECT name FROM files WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
        )
        .bind(id)
        .bind(ctx.user.id)
        .fetch_optional(db)
        .await?;
        fichiers.extend(nom.map(|nom| (id, nom)));
    }
    Ok(fichiers)
}

/// Les sujets de l'espace, d'après l'agenda et les corrections du compte.
async fn choix(
    db: &SqlitePool,
    ctx: &Ctx,
    sujets: &Sujets,
    e: &Evenement,
    actuel: Option<&str>,
) -> AppResult<Vec<(String, bool)>> {
    let titres: Vec<String> = sqlx::query_scalar(
        "SELECT title FROM agenda_items WHERE user_id = ? AND space_id = ?
         GROUP BY title ORDER BY MAX(starts_at) DESC LIMIT ?",
    )
    .bind(ctx.user.id)
    .bind(e.space_id)
    .bind(LUS)
    .fetch_all(db)
    .await?;
    let actuel = actuel.map(fold);
    let connus = titres
        .iter()
        .filter_map(|t| sujets.de(e.space_id, &nom(t, e.ecole)));
    let corriges = sujets.0.iter();
    let corriges = corriges.filter(|((espace, _), s)| *espace == e.space_id && !s.is_empty());
    let mut noms: BTreeMap<String, String> = BTreeMap::new();
    // Son propre nom en premier : on peut toujours y revenir.
    for sujet in std::iter::once(ical::titre_d_avant(&e.nom()).to_string())
        .filter(|n| n != SANS_TITRE)
        .chain(corriges.map(|(_, s)| s.clone()))
        .chain(connus)
    {
        if noms.len() < SUJETS_MAX {
            noms.entry(fold(&sujet)).or_insert(sujet);
        }
    }
    Ok(noms
        .into_iter()
        .map(|(cle, sujet)| (sujet, Some(cle) == actuel))
        .collect())
}

#[derive(Deserialize)]
pub struct SujetForm {
    #[serde(default)]
    sujet: String,
    /// « Aucun sujet ».
    aucun: Option<String>,
}

/// `POST /moment/sujet` : corrige le sujet, pour ce moment et tous ceux du même
/// nom dans cet espace, passés et à venir.
pub async fn sujet(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(cible): Query<Cible>,
    axum::Form(form): axum::Form<SujetForm>,
) -> AppResult<Response> {
    let db = &state.db;
    let e = trouver(db, &ctx, &cible).await?;
    let affiche = e.nom();
    let nom = ical::titre_d_avant(&affiche);
    let sujet = super::court_ou_vide(&form.sujet);
    let retour = see_other(&adresse(e.space_id, e.starts_at, &e.title, e.autre()));
    if sujet.is_empty() && form.aucun.is_none() {
        return Ok(retour);
    }
    let mut tx = db.begin().await?;
    // Le choix fait sous « Cours annulé : Maths » s'en va aussi : il passerait avant.
    sqlx::query("DELETE FROM moment_sujets WHERE user_id = ? AND space_id = ? AND nom IN (?, ?)")
        .bind(ctx.user.id)
        .bind(e.space_id)
        .bind(fold(nom))
        .bind(fold(&affiche))
        .execute(&mut *tx)
        .await?;
    if fold(&sujet) != fold(nom) {
        sqlx::query(
            "INSERT INTO moment_sujets (user_id, space_id, nom, sujet) VALUES (?, ?, ?, ?)",
        )
        .bind(ctx.user.id)
        .bind(e.space_id)
        .bind(fold(nom))
        .bind(&sujet)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    ctx.flash_ok(if sujet.is_empty() {
        format!("« {nom} » n'a plus de sujet. Survol s'en souviendra.")
    } else {
        format!("Sujet : {sujet}. Survol s'en souviendra pour « {nom} ».")
    })
    .await?;
    Ok(retour)
}

/// Les liens et les corrections du compte, pour l'export (`moments.csv`) :
/// (espace, événement, début, note, tâche).
pub(crate) type LienExporte = (i64, String, i64, Option<i64>, Option<String>);

pub(crate) async fn liens_du_compte(db: &SqlitePool, user: i64) -> sqlx::Result<Vec<LienExporte>> {
    sqlx::query_as(
        "SELECT COALESCE(n.space_id, t.space_id), l.titre, l.debut, l.note_id, t.title
         FROM moment_liens l
         LEFT JOIN notes n ON n.id = l.note_id
         LEFT JOIN tasks t ON t.id = l.task_id
         WHERE l.user_id = ?1
           AND COALESCE(n.space_id, t.space_id) IN (SELECT space_id FROM space_access WHERE user_id = ?1)
         ORDER BY l.debut, l.id",
    )
    .bind(user)
    .fetch_all(db)
    .await
}

/// (espace, nom, sujet), « aucun » étant vide.
pub(crate) async fn corrections_du_compte(
    db: &SqlitePool,
    user: i64,
) -> sqlx::Result<Vec<(i64, String, String)>> {
    sqlx::query_as(
        "SELECT space_id, nom, sujet FROM moment_sujets WHERE user_id = ? ORDER BY space_id, nom",
    )
    .bind(user)
    .fetch_all(db)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jour(annee: i32, mois: u32, jour: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(annee, mois, jour).unwrap()
    }

    fn evenement(titre: &str, ecole: bool) -> Evenement {
        let debut = time::day_start(jour(2027, 1, 12)) + 14 * 3600;
        Evenement {
            space_id: 1,
            title: titre.into(),
            location: "12 rue des Tanneurs".into(),
            starts_at: debut,
            ends_at: debut + 5400,
            all_day: false,
            event_id: None,
            auteur: None,
            ecole,
            fil: 1,
        }
    }

    #[test]
    fn la_note_d_un_cours_se_reconnait_a_son_titre() {
        let titre = super::super::titre_de_note("Bloc 2 – SQL", jour(2027, 3, 1));
        assert_eq!(lire_titre(&titre), Some(("Bloc 2 – SQL", jour(2027, 3, 1))));
        assert_eq!(
            lire_titre("CEJM – 24 Décembre 2026"),
            Some(("CEJM", jour(2026, 12, 24)))
        );
        // Renommée, ou une date qui n'existe pas.
        for titre in [
            "CEJM : le RGPD",
            "CEJM – fiches",
            "CEJM – 24 décembre",
            "CEJM – 31 février 2027",
            "CEJM – 24 décembre 2026 (relu)",
        ] {
            assert_eq!(lire_titre(titre), None, "{titre}");
        }
    }

    #[test]
    fn le_nom_garde_le_client_et_laisse_la_salle() {
        assert_eq!(nom("RESEAUX - MARTIN P. - A03", true), "RESEAUX");
        assert_eq!(nom("RESEAUX - MARTIN P. - A03", false), "RESEAUX");
        assert_eq!(nom("CEJM - MARTIN P.", true), "CEJM");
        assert_eq!(nom("Point  - Maison Brun", false), "Point - Maison Brun");
        assert_eq!(nom("Escalade", false), "Escalade");
    }

    #[test]
    fn une_correction_reunit_et_aucun_isole() {
        let sujets = Sujets(HashMap::from([
            ((1, "point client".into()), "Maison Brun".into()),
            ((1, "appel mme brun".into()), "maison brun".into()),
            ((1, "dejeuner".into()), String::new()),
        ]));
        assert!(sujets.meme(1, "Point client")("Appel Mme Brun"));
        assert!(sujets.meme(1, "Maison Brun")("Point client"));
        assert!(!sujets.meme(1, "Point client")("Escalade"));
        // « Aucun » : pas même avec lui-même. Ailleurs, la correction ne vaut pas.
        assert!(!sujets.meme(1, "Déjeuner")("Déjeuner"));
        assert!(sujets.meme(2, "Déjeuner")("DEJEUNER"));
        assert!(!sujets.meme(1, SANS_TITRE)(SANS_TITRE));
    }

    #[test]
    fn chaque_tache_a_sa_place() {
        let (j, p) = (jour(2027, 1, 12), Some(jour(2027, 1, 14)));
        let a = |due, done| place(due, done, true, j, p);
        assert_eq!(a(Some(j), false), Some(true));
        assert_eq!(a(Some(j), true), Some(true));
        assert_eq!(a(Some(jour(2027, 1, 7)), false), Some(true));
        assert_eq!(a(Some(jour(2027, 1, 7)), true), None);
        assert_eq!(a(p, false), Some(false));
        assert_eq!(a(Some(jour(2027, 1, 19)), false), None);
        assert_eq!(a(None, false), Some(false));
        assert_eq!(a(None, true), None);
        assert_eq!(place(None, true, false, j, p), Some(false));
        assert_eq!(
            place(Some(jour(2027, 1, 19)), false, true, j, None),
            Some(false)
        );
    }

    #[test]
    fn la_note_preparee_se_relit_a_partir_de_pendant() {
        let avant = Derniere {
            id: 7,
            titre: "Point client – 29 décembre 2026".into(),
            quand: "mardi 29 décembre 2026".into(),
            extrait: "Deux verts : *sapin* ou [olive]".into(),
        };
        let e = evenement("Point client", false);
        let texte = note_preparee(&e, Some(&avant), false, &["Apporter les nuanciers"]);
        assert_eq!(
            texte,
            "Mardi 12 janvier 2027, 14:00 – 15:30\n\nLieu : 12 rue des Tanneurs\n\n## Avant\n\n\
             **La dernière fois, mardi 29 décembre 2026 :** Deux verts : \\*sapin\\* ou \\[olive\\] \
             [Ouvrir la note](/notes/7)\n\n**À faire pour ce jour :**\n\n- Apporter les nuanciers\n\
             \n## Pendant\n\n## À faire"
        );
        // Rien d'écrit pendant : l'extrait est vide, pas la préparation.
        assert_eq!(debut_de_note(&texte), "");
        assert!(pendant_vide(&texte) && pendant_vide("## Pendant"));
        assert!(pendant_vide("## Pendant\n## À faire\n\n- Le devis"));
        let ecrite = texte
            .replace("## Pendant\n", "## Pendant\n\nVert **sapin** retenu.\n")
            .replace("## À faire", "## À faire\n\nEnvoyer le devis\n");
        assert_eq!(
            debut_de_note(&ecrite),
            "Vert sapin retenu. Envoyer le devis"
        );
        assert!(!pendant_vide(&ecrite) && !pendant_vide("Une note libre"));
        assert_eq!(debut_de_note("Une note libre"), "Une note libre");
        assert_eq!(debut_de_note("## Pendant\n\nSeul"), "Seul");
        let long = debut_de_note(&"é".repeat(1000));
        assert_eq!(long.chars().count(), EXTRAIT_MAX + 1);

        let premiere = note_preparee(&evenement("Notaire", false), None, true, &[]);
        assert!(premiere.contains("C'est la première fois"));
        assert!(!premiere.contains("pour ce jour"));
    }
}
