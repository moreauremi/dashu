//! Module Portfolio (SPEC, « Module Portfolio ») : le widget du dashboard, la
//! page « Synthèses » et trois commandes, au-dessus du pilote du portfolio
//! (remim.me). dashu n'y met aucune logique du portfolio : il montre ce que
//! le pilote répond et lui transmet les actions ([`pilot`]).
//!
//! Réservé à l'administrateur de l'instance, et seulement si le pilote est
//! réglé (`PORTFOLIO_URL` et `PORTFOLIO_TOKEN`, ou Réglages › Instance) : sinon
//! toutes ses adresses répondent 404 et rien n'en est proposé.
//!
//! Le brouillon en cours vit dans la session (clé [`WORK`]) : le pilote n'a
//! pas de route pour le relire.

pub mod pilot;

use std::sync::Arc;

use askama::Template;
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::response::Response;
use chrono::{NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};
use tower_sessions::Session;

use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::dashboard::layout::SizeQuery;
use crate::settings::instance::is_admin;
use crate::time;
use crate::web::{self, AppError, AppResult, see_other};
use pilot::{Actualite, Brouillon, Pilot, PilotError};

pub use pilot::UNREACHABLE;

/// Clé de la session : le travail en cours sur la page « Synthèses ».
const WORK: &str = "portfolio";
/// Adresse de la page « Synthèses » (sans l'espace).
pub const PAGE: &str = "/portfolio/syntheses";
/// Au-delà, un sujet est en retard (même règle que `rappel-syntheses.mjs`).
pub const MAX_DAYS: i64 = 21;
/// Avis et passage à reformuler : 4 000 caractères au plus (contrat du pilote).
const MAX_TEXT: usize = 4000;
/// Texte d'une synthèse : large, le pilote fait sa propre vérification.
const MAX_DRAFT: usize = 40_000;

/// Le pilote, si ce compte peut s'en servir : réglé sur ce serveur, et le
/// compte est l'administrateur de l'instance.
pub async fn for_user(state: &AppState, user_id: i64) -> AppResult<Option<Arc<Pilot>>> {
    match &state.portfolio {
        Some(pilot) if is_admin(&state.db, user_id).await? => Ok(Some(pilot.clone())),
        _ => Ok(None),
    }
}

/// Le pilote, sinon 404 : rien ne dit que le module existe.
async fn enter(state: &AppState, ctx: &Ctx) -> AppResult<Arc<Pilot>> {
    for_user(state, ctx.user.id)
        .await?
        .ok_or(AppError::NotFound)
}

// ---------------------------------------------------------------------
// Mise en forme de ce que répond le pilote
// ---------------------------------------------------------------------

/// `20261207-070412-4f2a9c1` → « 7 déc. 07:04 ».
fn version_label(version: &str) -> Option<String> {
    let stamp = NaiveDateTime::parse_from_str(version.get(..15)?, "%Y%m%d-%H%M%S").ok()?;
    Some(format!(
        "{} {}",
        time::day_month_short(stamp.date()),
        stamp.format("%H:%M")
    ))
}

/// `Mon 2026-12-07 07:09:31 CET` (format de systemd) → date et heure.
fn systemd_time(text: &str) -> Option<NaiveDateTime> {
    let mut words = text.split_whitespace();
    let first = words.next()?;
    // Le jour de la semaine est facultatif.
    let date = if first.contains('-') {
        first
    } else {
        words.next()?
    };
    let clock = words.next()?;
    NaiveDateTime::parse_from_str(&format!("{date} {clock}"), "%Y-%m-%d %H:%M:%S").ok()
}

/// Quand a eu lieu la dernière collecte : « aujourd'hui 07:09 », « lundi
/// 07:09 » dans la semaine, sinon « 30 nov. ».
fn past_label(when: NaiveDateTime, today: NaiveDate) -> String {
    let days = (today - when.date()).num_days();
    match days {
        0 => format!("aujourd'hui {}", when.format("%H:%M")),
        1..=6 => format!(
            "{} {}",
            time::weekday(chrono::Datelike::weekday(&when.date())),
            when.format("%H:%M")
        ),
        _ => time::day_month_short(when.date()),
    }
}

/// La prochaine collecte : « lundi 14 déc. ».
fn next_label(when: NaiveDateTime) -> String {
    format!(
        "{} {}",
        time::weekday(chrono::Datelike::weekday(&when.date())),
        time::day_month_short(when.date())
    )
}

/// Un sujet, tel que le widget et la page le montrent.
pub struct TopicRow {
    pub id: String,
    pub name: String,
    pub to_process: i64,
    /// « synthèse 17 nov. » ou « aucune synthèse ».
    pub last: String,
    /// Aucune synthèse, ou la dernière a plus de 21 jours.
    pub late: bool,
}

fn topic_rows(etat: &pilot::Etat, today: NaiveDate) -> Vec<TopicRow> {
    etat.sujets
        .iter()
        .map(|s| {
            let last = s
                .derniere_synthese
                .as_deref()
                .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
            TopicRow {
                id: s.id.clone(),
                name: s.nom.clone(),
                to_process: s.a_traiter,
                last: match last {
                    Some(date) => format!("synthèse {}", time::day_month_short(date)),
                    None => "aucune synthèse".into(),
                },
                late: last.is_none_or(|date| (today - date).num_days() > MAX_DAYS),
            }
        })
        .collect()
}

// ---------------------------------------------------------------------
// Widget « Portfolio »
// ---------------------------------------------------------------------

#[derive(Template)]
#[template(path = "dashboard/_portfolio.html")]
struct Widget {
    /// `None` : « Portfolio injoignable », avec ce message.
    state: Result<WidgetState, String>,
    compact: bool,
}

struct WidgetState {
    /// « En ligne · version du 7 déc. 07:04 », ou « Aucune version en ligne ».
    site: String,
    online: bool,
    /// « Veille : lundi 07:09 ✓ · prochaine lundi 14 déc. »
    collect: String,
    collect_ok: bool,
    topics: Vec<TopicRow>,
    to_process: i64,
    /// « 412 visites (30 j) », ou pourquoi elles manquent.
    visits: String,
}

/// `GET /widgets/portfolio?w=2&h=2`
pub async fn widget(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(size): Query<SizeQuery>,
) -> AppResult<Response> {
    let pilot = enter(&state, &ctx).await?;
    let today = time::paris_date(time::now());
    let state = match pilot.overview().await {
        Ok(overview) => Ok(widget_state(&overview, today)),
        Err(PilotError::Unreachable) => Err(UNREACHABLE.to_string()),
        Err(error) => Err(format!("{UNREACHABLE} : {}", error.message())),
    };
    Ok(web::html(Widget {
        state,
        // Une rangée (100 px) : le résumé, la liste et le bouton n'y tiennent pas.
        compact: size.get().is_some_and(|(_, h)| h == 1),
    }))
}

fn widget_state(overview: &pilot::Overview, today: NaiveDate) -> WidgetState {
    let etat = &overview.etat;
    let version = etat.site.version.as_deref();
    let (site, online) = match version {
        Some(v) => (
            match version_label(v) {
                Some(label) => format!("En ligne · version du {label}"),
                None => format!("En ligne · version {v}"),
            },
            true,
        ),
        None => ("Aucune version en ligne".into(), false),
    };
    let collecte = &etat.collecte;
    let collect_ok = collecte.resultat.as_deref() == Some("success");
    let mut collect = match collecte.derniere.as_deref().and_then(systemd_time) {
        Some(when) => format!(
            "Veille : {} {}",
            past_label(when, today),
            if collect_ok { "✓" } else { "✗" }
        ),
        None => "Veille : aucune collecte".into(),
    };
    if let Some(next) = collecte.prochaine.as_deref().and_then(systemd_time) {
        collect.push_str(&format!(" · prochaine {}", next_label(next)));
    }
    let topics = topic_rows(etat, today);
    let visits = match &overview.visites {
        Ok(v) => format!(
            "{} visite{} (30 j)",
            v.total,
            if v.total > 1 { "s" } else { "" }
        ),
        Err(PilotError::Refused { status: 503, .. }) => {
            "Visites : GoatCounter non configuré".into()
        }
        Err(_) => "Visites indisponibles".into(),
    };
    WidgetState {
        site,
        online,
        collect,
        collect_ok: collect_ok || collecte.derniere.is_none(),
        to_process: topics.iter().map(|t| t.to_process).sum(),
        topics,
        visits,
    }
}

// ---------------------------------------------------------------------
// Page « Synthèses »
// ---------------------------------------------------------------------

/// Le travail en cours, gardé dans la session.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Work {
    /// Avis et actualités cochées, gardés si la préparation échoue.
    #[serde(default)]
    avis: String,
    #[serde(default)]
    picked: Vec<String>,
    #[serde(default)]
    brouillon: Option<Brouillon>,
    /// Dernière proposition de reformulation.
    #[serde(default)]
    proposition: Option<Proposition>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Proposition {
    /// Le passage d'origine, en caractères [debut, fin) du texte.
    debut: usize,
    fin: usize,
    original: String,
    texte: String,
}

async fn load_work(session: &Session) -> AppResult<Work> {
    Ok(session.get::<Work>(WORK).await?.unwrap_or_default())
}

async fn save_work(session: &Session, work: &Work) -> AppResult<()> {
    session.insert(WORK, work).await?;
    Ok(())
}

struct NewsRow {
    n: i64,
    id: String,
    title: String,
    source: String,
    date: String,
    /// Lien de l'article, seulement s'il est en http(s).
    url: Option<String>,
    summary: String,
    picked: bool,
}

#[derive(Template)]
#[template(path = "portfolio/syntheses.html")]
struct SynthesesPage {
    shell: Shell,
    /// Le pilote n'a pas répondu : le message, et rien d'autre.
    unreachable: Option<String>,
    topics: Vec<TopicRow>,
    /// Le sujet choisi.
    topic: Option<TopicRow>,
    news: Result<Vec<NewsRow>, String>,
    avis: String,
    brouillon: Option<Brouillon>,
    /// Nom du sujet du brouillon.
    brouillon_topic: String,
    proposition: Option<String>,
    max_text: usize,
}

#[derive(Deserialize, Default)]
pub struct PageQuery {
    sujet: Option<String>,
}

/// Adresse de la page sur un sujet. Le module vaut pour tous les espaces,
/// comme l'onglet Outils : pas d'espace dans l'adresse.
fn page_url(_ctx: &Ctx, sujet: &str) -> String {
    let mut url = PAGE.to_string();
    if pilot::segment(sujet).is_ok() {
        url.push_str("?sujet=");
        url.push_str(sujet);
    }
    url
}

/// `GET /portfolio/syntheses?sujet=cybersecurite`
pub async fn page(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(query): Query<PageQuery>,
) -> AppResult<Response> {
    let pilot = enter(&state, &ctx).await?;
    let work = load_work(&ctx.session).await?;
    let today = time::paris_date(time::now());
    let overview = pilot.overview().await;
    let shell = ctx.shell("dashboard").await?;
    let overview = match overview {
        Ok(overview) => overview,
        Err(error) => {
            return Ok(web::html(SynthesesPage {
                shell,
                unreachable: Some(error.message()),
                topics: Vec::new(),
                topic: None,
                news: Ok(Vec::new()),
                avis: work.avis,
                brouillon_topic: String::new(),
                brouillon: work.brouillon,
                proposition: work.proposition.map(|p| p.texte),
                max_text: MAX_TEXT,
            }));
        }
    };
    let topics = topic_rows(&overview.etat, today);
    // Le sujet demandé, sinon celui du brouillon, sinon le premier.
    let wanted = query
        .sujet
        .or_else(|| work.brouillon.as_ref().map(|b| b.sujet.clone()));
    let index = wanted
        .and_then(|w| topics.iter().position(|t| t.id == w))
        .unwrap_or(0);
    let topic = (!topics.is_empty()).then(|| {
        let t = &topics[index];
        TopicRow {
            id: t.id.clone(),
            name: t.name.clone(),
            to_process: t.to_process,
            last: t.last.clone(),
            late: t.late,
        }
    });
    let news = match &topic {
        Some(topic) => pilot
            .to_process(&topic.id)
            .await
            .map(|list| news_rows(list, &work.picked))
            .map_err(|e| e.message()),
        None => Ok(Vec::new()),
    };
    let brouillon_topic = work
        .brouillon
        .as_ref()
        .and_then(|b| topics.iter().find(|t| t.id == b.sujet))
        .map(|t| t.name.clone())
        .unwrap_or_default();
    Ok(web::html(SynthesesPage {
        shell,
        unreachable: None,
        topics,
        topic,
        news,
        avis: work.avis,
        brouillon: work.brouillon,
        brouillon_topic,
        proposition: work.proposition.map(|p| p.texte),
        max_text: MAX_TEXT,
    }))
}

fn news_rows(list: Vec<Actualite>, picked: &[String]) -> Vec<NewsRow> {
    list.into_iter()
        .map(|a| NewsRow {
            picked: picked.contains(&a.id),
            n: a.n,
            date: NaiveDate::parse_from_str(&a.date, "%Y-%m-%d")
                .map(time::day_month_short)
                .unwrap_or(a.date),
            url: (a.url.starts_with("https://") || a.url.starts_with("http://")).then_some(a.url),
            id: a.id,
            title: a.titre,
            source: a.source,
            summary: a.resume,
        })
        .collect()
}

/// Les paires d'un formulaire, valeurs répétées comprises (cases cochées).
fn form_pairs(body: &Bytes) -> Vec<(String, String)> {
    form_urlencoded::parse(body)
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

fn field<'a>(pairs: &'a [(String, String)], key: &str) -> &'a str {
    pairs
        .iter()
        .find(|(k, _)| k == key)
        .map_or("", |(_, v)| v.as_str())
}

/// Le texte d'un champ `textarea` : fins de ligne du navigateur (`\r\n`)
/// ramenées à `\n`, comme dans la page.
fn textarea(value: &str) -> String {
    value.replace("\r\n", "\n")
}

/// Après une action : un message, puis retour à la page.
async fn back(ctx: &Ctx, sujet: &str, result: Result<String, String>) -> AppResult<Response> {
    match result {
        Ok(message) => ctx.flash_ok(message).await?,
        Err(message) => ctx.flash_error(message).await?,
    }
    Ok(see_other(&page_url(ctx, sujet)))
}

#[derive(Deserialize)]
pub struct TopicForm {
    #[serde(default)]
    sujet: String,
}

/// `POST /portfolio/collecte` : relance la collecte de la veille.
pub async fn collect(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<TopicForm>,
) -> AppResult<Response> {
    let pilot = enter(&state, &ctx).await?;
    let result = pilot
        .collect()
        .await
        .map(|()| {
            "Collecte relancée : les nouvelles actualités arrivent dans quelques minutes."
                .to_string()
        })
        .map_err(|e| e.message());
    tracing::info!(
        user_id = ctx.user.id,
        ok = result.is_ok(),
        "portfolio : collecte relancée"
    );
    back(&ctx, &form.sujet, result).await
}

#[derive(Deserialize)]
pub struct RemoveForm {
    sujet: String,
    id: String,
}

/// `POST /portfolio/actualites/retirer` : retire une actualité hors sujet
/// (confirmée dans la page).
pub async fn remove_news(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<RemoveForm>,
) -> AppResult<Response> {
    let pilot = enter(&state, &ctx).await?;
    let result = pilot
        .remove_news(&form.sujet, &form.id)
        .await
        .map(|()| "Actualité retirée.".to_string())
        .map_err(|e| e.message());
    if result.is_ok() {
        let mut work = load_work(&ctx.session).await?;
        work.picked.retain(|id| *id != form.id);
        save_work(&ctx.session, &work).await?;
    }
    tracing::info!(
        user_id = ctx.user.id,
        ok = result.is_ok(),
        "portfolio : actualité retirée"
    );
    back(&ctx, &form.sujet, result).await
}

/// `POST /portfolio/brouillon` : sujet, actualités cochées (`ids`), avis →
/// le brouillon de l'IA du pilote.
pub async fn prepare(ctx: Ctx, State(state): State<AppState>, body: Bytes) -> AppResult<Response> {
    let pilot = enter(&state, &ctx).await?;
    let pairs = form_pairs(&body);
    let sujet = field(&pairs, "sujet").to_string();
    let avis = textarea(field(&pairs, "avis")).trim().to_string();
    let ids: Vec<String> = pairs
        .iter()
        .filter(|(k, _)| k == "ids")
        .map(|(_, v)| v.clone())
        .collect();
    let mut work = load_work(&ctx.session).await?;
    // Gardés pour la page, même si la préparation échoue.
    work.avis = avis.chars().take(MAX_TEXT).collect();
    work.picked = ids.clone();
    save_work(&ctx.session, &work).await?;

    if ids.is_empty() {
        return back(&ctx, &sujet, Err("Coche au moins une actualité.".into())).await;
    }
    if avis.chars().count() > MAX_TEXT {
        return back(
            &ctx,
            &sujet,
            Err(format!("Avis trop long ({MAX_TEXT} caractères au plus).")),
        )
        .await;
    }
    let draft = match pilot.draft(&sujet, &ids, &avis).await {
        Ok(draft) => draft,
        Err(error) => return back(&ctx, &sujet, Err(error.message())).await,
    };
    // Un brouillon précédent ne servira plus : le pilote l'oublie aussi.
    if let Some(old) = work.brouillon.take()
        && let Err(error) = pilot.abandon(old.id).await
    {
        tracing::info!(erreur = %error.message(), "portfolio : ancien brouillon non abandonné");
    }
    tracing::info!(
        user_id = ctx.user.id,
        brouillon = draft.id,
        "portfolio : brouillon préparé"
    );
    let message = format!(
        "Brouillon n° {} prêt : relis-le avant de publier.",
        draft.id
    );
    work = Work {
        brouillon: Some(draft),
        ..Work::default()
    };
    save_work(&ctx.session, &work).await?;
    back(&ctx, &sujet, Ok(message)).await
}

/// Le brouillon de la session, s'il porte ce numéro ; sinon un message (onglet
/// resté ouvert sur un brouillon déjà publié ou remplacé).
fn current(work: &Work, id: &str) -> Result<(), &'static str> {
    match &work.brouillon {
        Some(b) if b.id.to_string() == id => Ok(()),
        _ => Err("Ce brouillon n'est plus en cours (publié, abandonné ou remplacé)."),
    }
}

/// `POST /portfolio/brouillon/modifier` : titre et texte retouchés, puis
/// `faire` : `enregistrer`, `reformuler` (le passage sélectionné, `debut` et
/// `fin` en caractères, ou tout le texte), `remplacer` (par la proposition),
/// ou `publier` (vers la confirmation).
pub async fn edit(ctx: Ctx, State(state): State<AppState>, body: Bytes) -> AppResult<Response> {
    let pilot = enter(&state, &ctx).await?;
    let pairs = form_pairs(&body);
    let mut work = load_work(&ctx.session).await?;
    if let Err(message) = current(&work, field(&pairs, "id")) {
        return back(&ctx, "", Err(message.into())).await;
    }
    let titre: String = field(&pairs, "titre").trim().chars().take(300).collect();
    let texte = textarea(field(&pairs, "texte"));
    if texte.chars().count() > MAX_DRAFT {
        return back(&ctx, "", Err("Texte trop long : raccourcis-le.".into())).await;
    }
    let Some(draft) = work.brouillon.as_mut() else {
        return Err(AppError::NotFound);
    };
    draft.titre = titre;
    draft.texte = texte;
    let (id, sujet) = (draft.id, draft.sujet.clone());

    let result = match field(&pairs, "faire") {
        "reformuler" => {
            let text: Vec<char> = draft.texte.chars().collect();
            let number = |key| field(&pairs, key).parse::<usize>().ok();
            let (mut debut, mut fin) = (number("debut").unwrap_or(0), number("fin").unwrap_or(0));
            if debut >= fin || fin > text.len() {
                // Pas de sélection : tout le texte.
                (debut, fin) = (0, text.len());
            }
            let passage: String = text[debut..fin].iter().collect();
            if passage.trim().is_empty() {
                Err("Rien à reformuler : écris d'abord ce que tu en retiens.".to_string())
            } else if passage.chars().count() > MAX_TEXT {
                Err(format!(
                    "Passage trop long ({MAX_TEXT} caractères au plus) : sélectionne une partie du texte."
                ))
            } else {
                match pilot.rephrase(id, &passage).await {
                    Ok(proposition) => {
                        work.proposition = Some(Proposition {
                            debut,
                            fin,
                            original: passage,
                            texte: proposition,
                        });
                        Ok("Proposition prête, sous le texte.".to_string())
                    }
                    Err(error) => Err(error.message()),
                }
            }
        }
        "remplacer" => match work.proposition.take() {
            Some(p) => {
                let draft = work.brouillon.as_mut().expect("brouillon vérifié");
                let text: Vec<char> = draft.texte.chars().collect();
                let same = p.fin <= text.len()
                    && text[p.debut..p.fin].iter().collect::<String>() == p.original;
                if same {
                    let mut out: String = text[..p.debut].iter().collect();
                    out.push_str(&p.texte);
                    out.extend(&text[p.fin..]);
                    draft.texte = out;
                    Ok("Passage remplacé.".to_string())
                } else {
                    work.proposition = Some(p);
                    Err(
                        "Le texte a changé depuis la proposition : recopie-la à la main."
                            .to_string(),
                    )
                }
            }
            None => Err("Aucune proposition à reprendre.".to_string()),
        },
        "publier" => {
            save_work(&ctx.session, &work).await?;
            return Ok(see_other("/portfolio/brouillon/publier"));
        }
        _ => Ok("Brouillon enregistré.".to_string()),
    };
    save_work(&ctx.session, &work).await?;
    back(&ctx, &sujet, result).await
}

#[derive(Template)]
#[template(path = "portfolio/publier.html")]
struct PublishPage {
    shell: Shell,
    brouillon: Brouillon,
    /// « 01/12/2026 - titre » : le titre tel qu'il sera publié.
    published_title: String,
    back: String,
}

/// `GET /portfolio/brouillon/publier` : la confirmation avant de publier.
pub async fn publish_page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    enter(&state, &ctx).await?;
    let work = load_work(&ctx.session).await?;
    let Some(brouillon) = work.brouillon else {
        ctx.flash_error("Aucun brouillon en cours.").await?;
        return Ok(see_other(&page_url(&ctx, "")));
    };
    let today = time::paris_date(time::now());
    Ok(web::html(PublishPage {
        published_title: format!("{} - {}", today.format("%d/%m/%Y"), brouillon.titre),
        back: page_url(&ctx, &brouillon.sujet),
        brouillon,
        shell: ctx.shell("dashboard").await?,
    }))
}

#[derive(Deserialize)]
pub struct DraftForm {
    id: String,
}

/// `POST /portfolio/brouillon/publier` : publie le brouillon de la session
/// (après la page de confirmation).
pub async fn publish(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<DraftForm>,
) -> AppResult<Response> {
    let pilot = enter(&state, &ctx).await?;
    let work = load_work(&ctx.session).await?;
    if let Err(message) = current(&work, &form.id) {
        return back(&ctx, "", Err(message.into())).await;
    }
    let draft = work.brouillon.clone().expect("brouillon vérifié");
    match pilot
        .publish_draft(draft.id, &draft.titre, &draft.texte)
        .await
    {
        Ok(()) => {
            tracing::info!(
                user_id = ctx.user.id,
                brouillon = draft.id,
                "portfolio : synthèse publiée"
            );
            save_work(&ctx.session, &Work::default()).await?;
            back(
                &ctx,
                &draft.sujet,
                Ok(
                    "Synthèse publiée : en ligne sur remim.me/veille dans une minute environ."
                        .into(),
                ),
            )
            .await
        }
        Err(error) => back(&ctx, &draft.sujet, Err(error.with_output())).await,
    }
}

/// `POST /portfolio/brouillon/abandonner` (confirmé dans la page).
pub async fn abandon(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<DraftForm>,
) -> AppResult<Response> {
    let pilot = enter(&state, &ctx).await?;
    let mut work = load_work(&ctx.session).await?;
    if let Err(message) = current(&work, &form.id) {
        return back(&ctx, "", Err(message.into())).await;
    }
    let draft = work.brouillon.take().expect("brouillon vérifié");
    let result = match pilot.abandon(draft.id).await {
        // Déjà publié ou abandonné ailleurs (Hermès) : on l'oublie aussi.
        Ok(()) | Err(PilotError::Refused { status: 404, .. }) => {
            save_work(&ctx.session, &Work::default()).await?;
            Ok("Brouillon abandonné.".to_string())
        }
        Err(error) => Err(error.message()),
    };
    back(&ctx, &draft.sujet, result).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> NaiveDate {
        NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn version_et_heures_de_systemd() {
        assert_eq!(
            version_label("20261207-070412-4f2a9c1").as_deref(),
            Some("7 déc. 07:04")
        );
        assert_eq!(version_label("pas-une-version"), None);
        let when = systemd_time("Mon 2026-12-07 07:09:31 CET").unwrap();
        assert_eq!(past_label(when, date("2026-12-07")), "aujourd'hui 07:09");
        assert_eq!(past_label(when, date("2026-12-08")), "lundi 07:09");
        assert_eq!(past_label(when, date("2026-12-20")), "7 déc.");
        let next = systemd_time("Mon 2026-12-14 07:00:00 CET").unwrap();
        assert_eq!(next_label(next), "lundi 14 déc.");
        assert!(systemd_time("n/a").is_none());
    }

    #[test]
    fn regle_des_21_jours() {
        let etat: pilot::Etat = serde_json::from_value(serde_json::json!({
            "sujets": [
                { "id": "a", "nom": "A", "derniereSynthese": "2026-11-17", "aTraiter": 14 },
                { "id": "b", "nom": "B", "derniereSynthese": null, "aTraiter": 18 },
                { "id": "c", "nom": "C", "derniereSynthese": "2026-11-09", "aTraiter": 3 }
            ]
        }))
        .unwrap();
        let rows = topic_rows(&etat, date("2026-12-01"));
        assert_eq!(rows[0].last, "synthèse 17 nov.");
        assert!(!rows[0].late, "14 jours");
        assert_eq!(rows[1].last, "aucune synthèse");
        assert!(rows[1].late);
        assert!(rows[2].late, "22 jours");
        let rows = topic_rows(&etat, date("2026-11-30"));
        assert!(!rows[2].late, "21 jours pile");
    }
}
