//! Réglages : thème, espaces (gérés par `crate::spaces`), raccourcis du
//! téléphone, mot de passe, compte Google lié, sources iCal, connexions.
//!
//! Rangés en menus (SPEC, « Réglages en menus ») : une page par menu,
//! `/settings/<menu>`, qui ne charge que ce qu'elle montre. `/settings` est la
//! liste des menus sur téléphone ; sur ordinateur, le menu et Compte.

pub mod agenda;
pub mod appareils;
pub mod connexions;
pub mod display;
pub mod donnees;
pub mod instance;
pub mod modules;
pub mod palette;
pub mod profile;
pub mod space_tools;
pub mod suppression;

use std::collections::HashMap;

use askama::Template;
use axum::extract::{Path, State};
use axum::response::Response;
use serde::Deserialize;

use crate::AppState;
use crate::auth::password;
use crate::auth::ratelimit;
use crate::auth::session::{Ctx, EPOCH, SIGNED_IN_AT, Shell};
use crate::calendar::{ajout, sync};
use crate::messagerie::accord::Ouverture;
use crate::notes::cle::cle;
use crate::registry::{self, Shown};
use crate::spaces::{self, nom_vu_par_un_autre};
use crate::tabbar::{self, Tab};
use crate::time;
use crate::web::{self, AppError, AppResult, local_path, see_other};

pub(crate) const SOURCE_NAME_MAX_CHARS: usize = 60;

/// Un menu de Réglages : son adresse (`/settings/<slug>`), son nom, ce qu'on
/// y trouve (montré sur téléphone), son icône.
pub struct Menu {
    pub slug: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub icon: &'static str,
}

/// Les menus, dans l'ordre. Instance n'apparaît que pour l'administrateur.
pub const MENUS: &[Menu] = &[
    Menu {
        slug: "compte",
        label: "Compte",
        hint: "Profil, mot de passe, Google, appareils",
        icon: "user",
    },
    Menu {
        slug: "apparence",
        label: "Personnaliser",
        hint: "Thème, taille, ta couleur, raccourcis",
        icon: "sun",
    },
    Menu {
        slug: "espaces",
        label: "Espaces",
        hint: "Espaces, outils, invitations, ouverture",
        icon: "home",
    },
    Menu {
        slug: "modules",
        label: "Outils",
        hint: "Allumer ou éteindre tes outils",
        icon: "tools",
    },
    Menu {
        slug: "agenda",
        label: "Agenda et tâches",
        hint: "Agendas reçus par lien, Google Agenda",
        icon: "calendar",
    },
    Menu {
        slug: "notifications",
        label: "Notifications",
        hint: "Rappels sur tes appareils",
        icon: "bell",
    },
    Menu {
        slug: "connexions",
        label: "Connexions",
        hint: "Claude, API et jetons d'accès",
        icon: "link",
    },
    Menu {
        slug: "donnees",
        label: "Données",
        hint: "Stockage, export, corbeille",
        icon: "archive",
    },
    Menu {
        slug: "abonnement",
        label: "Abonnement",
        hint: "Essai, palier, paiement",
        icon: "tag",
    },
    Menu {
        slug: "instance",
        label: "Instance",
        hint: "Adresse, Google, adresses autorisées",
        icon: "tools",
    },
];

/// « Barre du bas » du téléphone : une sous-page de Personnaliser, hors du menu.
const BARRE: &str = "barre";
const BARRE_HREF: &str = "/settings/barre";

/// Le menu montré par `/settings` sur ordinateur.
const HOME: &str = "compte";

/// Une ligne du menu : le menu, et un nombre à signaler (invitations en
/// attente sur Espaces), 0 sinon.
struct MenuEntry {
    menu: &'static Menu,
    badge: usize,
}

struct SourceRow {
    id: i64,
    name: String,
    /// Domaine seul : le chemin de l'URL porte un jeton d'accès et reste caché.
    masked_url: String,
    space_name: String,
    space_color: String,
    status: String,
    error: Option<String>,
    /// Partagé avec les membres de son espace (`calendar::groupe`).
    partagee: bool,
}

#[derive(Template)]
#[template(path = "settings/page.html")]
struct SettingsPage {
    shell: Shell,
    /// Le menu affiché (`Menu::slug`).
    section: &'static str,
    /// Son nom, pour le titre.
    menu_label: &'static str,
    /// `/settings` : sur téléphone, la liste des menus seule.
    index: bool,
    /// Les menus visibles par ce compte.
    menus: Vec<MenuEntry>,
    /// Administrateur d'une école : le menu « Gérer l'école » (`/ecole`) s'ajoute.
    ecole: bool,
    /// Le compte a l'outil 1Life : l'export dit que ses fiches n'y sont pas.
    onelife: bool,
    /// Le compte a des applications autorisées et des jetons (menu Connexions).
    connexions: bool,
    /// Écran de lancement gardé (menu Personnaliser).
    launch_screen: bool,
    /// Personnaliser : un compte d'école ; le nom de sa couleur (« violet ») ;
    /// celui que les autres lisent sur son curseur.
    compte_ecole: bool,
    ma_couleur: String,
    nom_curseur: String,
    /// Personnes de chaque espace partagé, propriétaire compris.
    personnes: HashMap<i64, i64>,
    /// « Le reste se règle sur place ».
    lieux: Vec<Lieu>,
    /// Agenda et tâches : règle des tâches cochées, semaine, heures de la
    /// grille proposées (voir `agenda`).
    done_tasks: String,
    cal_week: String,
    start_choices: Vec<agenda::HourChoice>,
    end_choices: Vec<agenda::HourChoice>,
    /// Compte : les appareils connectés.
    devices: Vec<appareils::Device>,
    /// Notifications : la clé publique VAPID (pour l'abonnement), les
    /// appareils abonnés, les rappels.
    vapid_public: String,
    push_devices: Vec<crate::push::SubscriptionRow>,
    reminders: Option<crate::push::Prefs>,
    /// Choix des rappels : heure des tâches, minutes avant un événement ou
    /// un cours.
    task_choices: Vec<agenda::HourChoice>,
    event_choices: Vec<agenda::HourChoice>,
    course_choices: Vec<agenda::HourChoice>,
    /// Données : stockage (`None` sans fichiers sur ce serveur) et durée de
    /// la corbeille.
    storage: Option<donnees::Storage>,
    trash_days: i64,
    has_password: bool,
    /// La carte « Mot de passe ».
    password_card: bool,
    /// Connexion assez récente pour poser un premier mot de passe.
    recent: bool,
    google_linked: bool,
    google_enabled: bool,
    /// Compte d'une école qui a Microsoft : `Some(lié)`. `None` sinon.
    microsoft_linked: Option<bool>,
    /// Google Agenda relié : l'adresse du compte, et la dernière erreur.
    google_calendar: Option<crate::calendar::google::Linked>,
    /// Événements pas encore arrivés dans Google Agenda.
    google_pending: i64,
    sources: Vec<SourceRow>,
    min_password: usize,
    /// Les raccourcis de la barre dans leur ordre, puis les autres ; l'indice est celui de `tabbar::ALL`.
    tab_choices: Vec<(&'static Tab, bool, usize)>,
    tab_max: usize,
    tab_messagerie: bool,
    tab_count: usize,
    first_name: String,
    last_name: String,
    /// Compte : le fournisseur qui a rempli prénom, nom ou photo (`profil::fournisseur`).
    fournisseur: Option<&'static str>,
    /// Compte : combien de personnes ce compte a parrainées (`parrainage`).
    parraines: i64,
    /// Nom d'utilisateur (`None` tant que le compte n'en a pas choisi) et
    /// réglage « me trouver par mon nom d'utilisateur ».
    username: Option<String>,
    trouvable: bool,
    /// « Montrer ma photo dans l'annuaire de mon école » (annuaire ouvert).
    annuaire_photo: bool,
    /// « Montrer quand j'ai lu un message » (messagerie ouverte).
    messages_lus: bool,
    /// Où en est le compte avec Messages (`messagerie::accord`).
    messages: Ouverture,
    /// Recevoir des demandes par `@nom` ; `None` : compte d'école.
    messages_demandes: Option<bool>,
    /// Messagerie éteinte pour tout le serveur : « Messages, bientôt » dans la barre.
    messages_bientot: bool,
    profile_max: usize,
    /// Couleur et icône présélectionnées pour un nouvel espace.
    new_color: &'static str,
    new_icon: &'static str,
    max_spaces: usize,
    /// « En alternance ? » : proposer l'espace Entreprise.
    entreprise: bool,
    /// Réglage « espace du moment » : l'espace des jours sans cours, 0 si
    /// le réglage est désactivé.
    moment_id: i64,
    /// Invitations reçues, en attente.
    invitations: Vec<InvitationRow>,
    /// Mention de partage de chaque espace (« Partagé par Alice »).
    shared: HashMap<i64, String>,
    /// Carte Connexions, déjà rendue (settings/_connexions.html).
    connexions_html: String,
    /// Carte Modules du compte (settings/_modules_compte.html), déjà rendue.
    modules_html: String,
    /// Carte Abonnement (settings/_abonnement.html), déjà rendue.
    abonnement_html: String,
    /// Carte Instance (settings/_instance.html), déjà rendue ; vide sauf
    /// pour l'administrateur.
    instance_html: String,
    /// Éléments dans la corbeille.
    trash_count: usize,
    /// Adresse de Perso : la corbeille s'ouvre sur tout ce qui a été supprimé.
    overview_slug: String,
    /// Outils de chaque espace en service : réglables, et affichés ou non.
    space_tools: HashMap<i64, Shown>,
}

/// Une ligne de « Le reste se règle sur place » : icône, nom, valeur du
/// moment, adresse.
type Lieu = (&'static str, &'static str, String, &'static str);

pub(crate) struct InvitationRow {
    pub(crate) id: i64,
    pub(crate) space_name: String,
    pub(crate) space_color: String,
    pub(crate) space_icon: String,
    /// Qui invite.
    pub(crate) from: String,
    pub(crate) from_id: i64,
    /// « 212 dates » : les agendas partagés du groupe, vide sans agenda.
    pub(crate) agenda: String,
}

/// Invitations reçues par un compte, en attente. Aussi pour l'API.
pub(crate) async fn received_invitations(
    db: &sqlx::SqlitePool,
    user: i64,
) -> AppResult<Vec<InvitationRow>> {
    let invitations = sqlx::query_as::<
        _,
        (
            i64,
            String,
            String,
            String,
            String,
            String,
            Option<String>,
            i64,
            i64,
        ),
    >(
        "SELECT i.id, s.name, s.color, s.icon, u.first_name, u.last_name, u.username, u.id,
                (SELECT count(*) FROM calendar_sources c JOIN calendar_events e ON e.source_id = c.id
                  WHERE c.space_id = s.id AND c.partagee = 1)
           FROM space_invitations i
           JOIN spaces s ON s.id = i.space_id
           JOIN users u ON u.id = i.invited_by
           WHERE i.user_id = ? ORDER BY i.id",
    )
    .bind(user)
    .fetch_all(db)
    .await?
    .into_iter()
    .map(
        |(id, space_name, space_color, space_icon, first, last, username, from_id, dates)| InvitationRow {
            id,
            space_name,
            space_color,
            space_icon,
            from: nom_vu_par_un_autre(&first, &last, username.as_deref()),
            from_id,
            agenda: match dates {
                0 => String::new(),
                n => crate::calendar::groupe::dates(n),
            },
        },
    )
    .collect();
    Ok(invitations)
}

/// `GET /settings` : la liste des menus sur téléphone ; sur ordinateur, le
/// menu et Compte.
pub async fn page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    render(ctx, &state, HOME, true).await
}

/// `GET /settings/{menu}` : la page d'un menu. Un menu inconnu, ou Instance
/// pour un compte qui n'est pas administrateur : 404.
pub async fn menu_page(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> AppResult<Response> {
    if slug == BARRE {
        return render(ctx, &state, BARRE, false).await;
    }
    let menu = MENUS
        .iter()
        .find(|m| m.slug == slug)
        .ok_or(AppError::NotFound)?;
    render(ctx, &state, menu.slug, false).await
}

async fn render(
    ctx: Ctx,
    state: &AppState,
    section: &'static str,
    index: bool,
) -> AppResult<Response> {
    let admin = instance::is_admin(&state.db, ctx.user.id).await?;
    if section == "instance" && !admin {
        return Err(AppError::NotFound);
    }
    // Connexions (jetons, connecteurs) : rien pour un compte d'organisation,
    // ni pour un compte Basic quand le paiement est allumé.
    let connexions = crate::abonnement::api_permise(state, ctx.user.id).await?;
    if section == "connexions" && !connexions {
        return Err(AppError::NotFound);
    }
    // Abonnement : pas pour un compte d'école, sauf options Premium.
    let abonnement = crate::abonnement::ecole(&state.db, ctx.user.id)
        .await?
        .concerne();
    if section == "abonnement" && !abonnement {
        return Err(AppError::NotFound);
    }
    // Toujours lues : leur nombre s'affiche sur le menu Espaces.
    let invitations = received_invitations(&state.db, ctx.user.id).await?;
    let signalements = if admin && ctx.signalement {
        crate::signalements::ouverts(&state.db).await? as usize
    } else {
        0
    };
    let menus = MENUS
        .iter()
        .filter(|m| m.slug != "instance" || admin)
        .filter(|m| m.slug != "connexions" || connexions)
        .filter(|m| m.slug != "abonnement" || abonnement)
        .map(|menu| MenuEntry {
            menu,
            badge: if menu.slug == "espaces" {
                invitations.len()
            } else if menu.slug == "instance" {
                signalements
            } else {
                0
            },
        })
        .collect();
    let menu_label = MENUS
        .iter()
        .find(|m| m.slug == section)
        .map_or("Barre du bas", |m| m.label);

    let mut page = SettingsPage {
        section,
        menu_label,
        index,
        menus,
        ecole: crate::ecole::require_org_admin(&ctx).is_ok(),
        onelife: ctx.tools.tool("1life").is_some(),
        launch_screen: ctx.user.launch_screen,
        compte_ecole: ctx.user.organisation_id.is_some(),
        ma_couleur: String::new(),
        nom_curseur: String::new(),
        personnes: HashMap::new(),
        lieux: Vec::new(),
        done_tasks: ctx.user.done_tasks.clone(),
        cal_week: ctx.user.cal_week.clone(),
        start_choices: Vec::new(),
        end_choices: Vec::new(),
        devices: Vec::new(),
        vapid_public: String::new(),
        push_devices: Vec::new(),
        reminders: None,
        task_choices: Vec::new(),
        event_choices: Vec::new(),
        course_choices: Vec::new(),
        storage: None,
        trash_days: ctx.user.trash_days,
        space_tools: HashMap::new(),
        first_name: String::new(),
        fournisseur: None,
        parraines: 0,
        last_name: String::new(),
        username: None,
        trouvable: true,
        annuaire_photo: false,
        messages_lus: true,
        messages: Ouverture::Absente,
        messages_demandes: None,
        messages_bientot: !state.config.messagerie,
        profile_max: profile::NAME_MAX_CHARS,
        tab_choices: Vec::new(),
        tab_max: if ctx.messages.is_some() {
            tabbar::MAX_SITE
        } else {
            tabbar::MAX
        },
        tab_messagerie: ctx.messages.is_some(),
        tab_count: 0,
        new_color: "",
        new_icon: "",
        max_spaces: spaces::MAX_SPACES,
        entreprise: spaces::proposer_entreprise(&ctx),
        moment_id: 0,
        invitations: Vec::new(),
        shared: HashMap::new(),
        connexions,
        connexions_html: String::new(),
        instance_html: String::new(),
        abonnement_html: String::new(),
        modules_html: String::new(),
        trash_count: 0,
        overview_slug: String::new(),
        has_password: ctx.user.has_password,
        password_card: ctx.user.has_password || premier_mot_de_passe_permis(state, &ctx).await?,
        recent: connecte_recemment(&ctx).await?,
        google_linked: ctx.user.google_linked,
        google_enabled: state.google.is_some(),
        microsoft_linked: crate::auth::microsoft::etat_liaison(state, &ctx.user).await?,
        google_calendar: None,
        google_pending: 0,
        sources: Vec::new(),
        min_password: password::MIN_LENGTH,
        shell: ctx.shell("settings").await?,
    };

    match section {
        "compte" => {
            page.devices = appareils::list(
                &state.db,
                ctx.user.id,
                appareils::current_id(&ctx.session).as_deref(),
            )
            .await?;
            page.first_name = ctx.user.first_name.clone();
            page.last_name = ctx.user.last_name.clone();
            page.fournisseur = crate::profil::fournisseur(&state.db, ctx.user.id).await?;
            page.parraines = crate::parrainage::compter(&state.db, ctx.user.id).await?;
            (page.username, page.trouvable, _) =
                crate::noms::reglages(&state.db, ctx.user.id).await?;
            page.annuaire_photo = crate::annuaire::photo_montree(&state.db, ctx.user.id).await?;
            page.messages_lus = crate::messagerie::lus_montres(&state.db, ctx.user.id).await?;
            page.messages = crate::messagerie::accord::ouverture(state, ctx.user.id).await?;
            if ctx.user.organisation_id.is_none() {
                let recevoir = crate::messagerie::demandes::recevoir(&state.db, ctx.user.id);
                page.messages_demandes = Some(recevoir.await? == Some(true));
            }
        }
        "apparence" => {
            page.ma_couleur = spaces::COLORS
                .iter()
                .find(|(key, _)| *key == ctx.user.avatar_color)
                .map(|(_, nom)| nom.to_lowercase())
                .unwrap_or_default();
            page.nom_curseur = crate::notes::live::nom_vu(state, &ctx).await?;
            page.personnes = sqlx::query_as::<_, (i64, i64)>(
                "SELECT space_id, count(*) + 1 FROM space_members
                  WHERE space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)
                  GROUP BY space_id",
            )
            .bind(ctx.user.id)
            .fetch_all(&state.db)
            .await?
            .into_iter()
            .collect();
            page.lieux = lieux(state, &ctx).await?;
        }
        BARRE => {
            let fichiers = !ctx.tools.is_cut("files");
            // Messages, toujours là avec la messagerie, n'est pas une case.
            let current: Vec<_> = tabbar::du_site(
                ctx.user.mobile_tabs.as_deref(),
                fichiers,
                ctx.messages.is_some(),
            )
            .into_iter()
            .filter(|tab| tab.key != "messages")
            .collect();
            page.tab_count = current.len();
            let index = |tab: &Tab| tabbar::ALL.iter().position(|t| t == tab).unwrap_or(0);
            page.tab_choices = current
                .iter()
                .map(|tab| (*tab, true, index(tab)))
                .chain(
                    tabbar::ALL
                        .iter()
                        .filter(|tab| !current.contains(tab) && tab.key != "messages")
                        // Fichiers tient lieu de Notes ; un module coupé ne se propose pas.
                        .filter(|tab| !fichiers || tab.key != "notes")
                        .filter(|tab| {
                            registry::tool_of_tab(tab.key).is_none_or(|id| !ctx.tools.is_cut(id))
                        })
                        .map(|tab| (tab, false, index(tab))),
                )
                .collect();
        }
        "espaces" => {
            page.invitations = invitations;
            page.shared = sharing_labels(state, &ctx).await?;
            for space in &ctx.spaces {
                page.space_tools.insert(
                    space.id,
                    registry::load(state, ctx.user.id, space.id).await?,
                );
            }
            (page.new_color, page.new_icon) = spaces::suggestion(&ctx.spaces);
            page.moment_id = ctx.user.moment_space.unwrap_or(0);
        }
        "agenda" => {
            let hour = |h: Option<i64>| h.and_then(|h| u32::try_from(h).ok());
            page.start_choices = agenda::hour_choices(
                0..=23,
                hour(ctx.user.cal_start_hour),
                crate::calendar::view::DEFAULT_FIRST_HOUR,
            );
            page.end_choices = agenda::hour_choices(
                1..=24,
                hour(ctx.user.cal_end_hour),
                crate::calendar::view::DEFAULT_LAST_HOUR,
            );
            page.sources = calendar_sources(state, &ctx).await?;
            page.google_calendar = crate::calendar::google::linked(state, ctx.user.id).await?;
            page.google_pending = sqlx::query_scalar!(
                r#"SELECT count(*) AS "n!: i64" FROM events WHERE user_id = ? AND google = 1 AND google_dirty > 0"#,
                ctx.user.id
            )
            .fetch_one(&state.db)
            .await?;
        }
        "notifications" => {
            page.vapid_public = crate::push::vapid(state)
                .await
                .map_err(AppError::Internal)?
                .public
                .clone();
            page.push_devices = crate::push::subscriptions(&state.db, ctx.user.id).await?;
            let prefs = crate::push::prefs(&state.db, ctx.user.id).await?;
            let choice = |value: String, label: String, selected: bool| agenda::HourChoice {
                value,
                label,
                selected,
            };
            page.task_choices = std::iter::once(choice(
                String::new(),
                "Coupé".into(),
                prefs.tasks_hour.is_none(),
            ))
            .chain(crate::push::TASK_HOURS.map(|h| {
                choice(
                    h.to_string(),
                    format!("À {h} h"),
                    prefs.tasks_hour == Some(h),
                )
            }))
            .collect();
            let delays = |current: i64| {
                crate::push::DELAYS
                    .iter()
                    .map(|&m| {
                        let label = if m == 0 {
                            "Coupé".to_string()
                        } else {
                            format!("{m} min avant")
                        };
                        choice(m.to_string(), label, current == m)
                    })
                    .collect::<Vec<_>>()
            };
            page.event_choices = delays(prefs.events);
            page.course_choices = delays(prefs.courses);
            page.reminders = Some(prefs);
        }
        "modules" => {
            page.modules_html = modules::CompteCard::render_html(state, ctx.user.id).await?;
        }
        "connexions" => {
            page.connexions_html =
                connexions::ConnexionsCard::render_html(state, ctx.user.id).await?;
        }
        "donnees" => {
            page.storage = donnees::storage(state, ctx.user.id).await?;
            page.trash_count = crate::trash::page::count(&state.db, ctx.user.id).await?;
            page.overview_slug = ctx
                .spaces
                .iter()
                .find(|s| s.is_overview())
                .unwrap_or(&ctx.active)
                .slug
                .clone();
        }
        "abonnement" => {
            page.abonnement_html = crate::abonnement::Carte::render_html(state, &ctx).await?;
        }
        "instance" => {
            page.instance_html = instance::InstanceCard::render_html(state, &ctx).await?;
            if admin {
                page.instance_html += &modules::ModulesCard::render_html(state)?;
            }
        }
        _ => {}
    }
    Ok(web::html(page))
}

/// Les sources iCal du compte, pour Agenda et tâches.
async fn calendar_sources(state: &AppState, ctx: &Ctx) -> AppResult<Vec<SourceRow>> {
    let now = time::now();
    let sources = sqlx::query!(
        r#"SELECT id AS "id!", space_id, name, ical_url, last_fetched_at, last_error,
                  partagee AS "partagee!: bool"
           FROM calendar_sources WHERE user_id = ? ORDER BY name"#,
        ctx.user.id
    )
    .fetch_all(&state.db)
    .await?
    .into_iter()
    .map(|s| {
        let space = ctx.space_by_id(s.space_id);
        SourceRow {
            id: s.id,
            name: s.name,
            masked_url: sync::mask_url(&cle().lien_d_agenda(s.id, &s.ical_url).unwrap_or_default()),
            space_name: space.map(|sp| sp.name.clone()).unwrap_or_default(),
            space_color: space.map(|sp| sp.color.clone()).unwrap_or_default(),
            status: crate::calendar::lecture(s.last_fetched_at, now),
            error: s
                .last_error
                .map(|e| crate::calendar::lecture_ratee(&e, s.last_fetched_at, now)),
            partagee: s.partagee,
        }
    })
    .collect();
    Ok(sources)
}

/// Mention de partage de chaque espace : qui partage un espace rejoint, avec
/// combien de personnes un espace à soi est partagé.
async fn sharing_labels(state: &AppState, ctx: &Ctx) -> AppResult<HashMap<i64, String>> {
    let mut shared = HashMap::new();
    for space in ctx.all_spaces().iter().filter(|s| !s.mine) {
        let (first, last, username): (String, String, Option<String>) =
            sqlx::query_as("SELECT first_name, last_name, username FROM users WHERE id = ?")
                .bind(space.owner_id)
                .fetch_one(&state.db)
                .await?;
        shared.insert(
            space.id,
            format!(
                "Partagé par {}",
                nom_vu_par_un_autre(&first, &last, username.as_deref())
            ),
        );
    }
    let counts = sqlx::query!(
        r#"SELECT m.space_id AS "space_id!", count(*) AS "n!: i64"
           FROM space_members m JOIN spaces s ON s.id = m.space_id
           WHERE s.user_id = ? GROUP BY m.space_id"#,
        ctx.user.id
    )
    .fetch_all(&state.db)
    .await?;
    for count in counts {
        let label = if count.n == 1 {
            "Partagé avec 1 personne".to_string()
        } else {
            format!("Partagé avec {} personnes", count.n)
        };
        shared.insert(count.space_id, label);
    }
    Ok(shared)
}

/// Personnaliser, « Le reste se règle sur place » : ce qui se règle ailleurs, et
/// sa valeur du moment.
async fn lieux(state: &AppState, ctx: &Ctx) -> AppResult<Vec<Lieu>> {
    let (db, user) = (&state.db, &ctx.user);
    let caches = crate::dashboard::layout::hidden(state, user.id).await?;
    let blocs = crate::dashboard::layout::load(db, user.id, ctx.active.id, &caches)
        .await?
        .len();
    let raccourcis: Vec<_> = tabbar::du_site(
        user.mobile_tabs.as_deref(),
        !ctx.tools.is_cut("files"),
        ctx.messages.is_some(),
    )
    .into_iter()
    .filter(|tab| tab.permis(ctx.messages.is_some()))
    .map(|tab| tab.label)
    .collect();
    let (allumes, outils) = modules::compte(state, user.id).await?;
    // Même condition que l'Accueil (`dashboard::page`).
    let sans_cours = user
        .moment_space
        .filter(|_| !ctx.tools.is_cut("calendar"))
        .and_then(|id| ctx.spaces.iter().find(|s| s.id == id));
    Ok(vec![
        (
            "dashboard",
            "Accueil",
            format!(
                "{blocs} bloc{} dans {} · bouton «\u{a0}Modifier\u{a0}», en haut de l'Accueil",
                if blocs > 1 { "s" } else { "" },
                ctx.active.name
            ),
            "/",
        ),
        (
            "more",
            "Barre du bas du téléphone",
            raccourcis.join(", "),
            BARRE_HREF,
        ),
        (
            "tools",
            "Outils",
            format!(
                "{allumes} allumé{} sur {outils} · par espace dans Espaces",
                if allumes > 1 { "s" } else { "" }
            ),
            "/settings/modules",
        ),
        (
            "notes",
            "Notes",
            format!(
                "Largeur {}, {}, correcteur {}",
                if user.note_width == "wide" {
                    "large"
                } else {
                    "normale"
                },
                match user.note_font.as_str() {
                    "serif" => "avec empattement",
                    "mono" => "chasse fixe",
                    _ => "sans empattement",
                },
                if user.spellcheck {
                    "allumé"
                } else {
                    "éteint"
                }
            ),
            "#affichage",
        ),
        (
            "clock",
            "Ouverture de l'app",
            match sans_cours {
                Some(espace) => format!(
                    "Sur l'espace du cours en cours\u{a0}; un jour sans cours, {}",
                    espace.name
                ),
                None => "Sur le dernier espace utilisé".into(),
            },
            "/settings/espaces#ouverture",
        ),
        (
            "camera",
            "Photo",
            if user.avatar_url().is_some() {
                "Ta photo".into()
            } else {
                format!("Aucune\u{a0}: tes initiales, {}", user.initials())
            },
            "/settings/compte#profil",
        ),
    ])
}

#[derive(Deserialize)]
pub struct ThemeForm {
    /// `dark`, `light` ou `system`.
    pub(crate) theme: String,
    pub(crate) next: Option<String>,
}

/// Valeur enregistrée pour un thème : `dark`, `light`, ou rien pour `system`.
pub(crate) fn parse_theme(raw: &str) -> Result<Option<&'static str>, String> {
    match raw {
        "dark" => Ok(Some("dark")),
        "light" => Ok(Some("light")),
        "system" => Ok(None),
        _ => Err("Thème inconnu.".into()),
    }
}

/// Enregistre le thème sur le compte. Aussi pour l'API.
pub(crate) async fn store_theme(
    db: &sqlx::SqlitePool,
    user: i64,
    theme: Option<&str>,
) -> AppResult<()> {
    sqlx::query!("UPDATE users SET theme = ? WHERE id = ?", theme, user)
        .execute(db)
        .await?;
    Ok(())
}

/// `POST /settings/theme` : le thème est enregistré sur le compte, il suit
/// donc l'utilisateur d'un appareil à l'autre.
pub async fn set_theme(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<ThemeForm>,
) -> AppResult<Response> {
    let theme = parse_theme(&form.theme).map_err(AppError::BadRequest)?;
    store_theme(&state.db, ctx.user.id, theme).await?;
    Ok(see_other(local_path(form.next.as_deref())))
}

/// Enregistre les raccourcis du téléphone (valeur de `tabbar::encode`).
/// Aussi pour l'API.
pub(crate) async fn store_tabs(db: &sqlx::SqlitePool, user: i64, value: &str) -> AppResult<()> {
    sqlx::query!("UPDATE users SET mobile_tabs = ? WHERE id = ?", value, user)
        .execute(db)
        .await?;
    Ok(())
}

/// `POST /settings/tabs` : choix des raccourcis du téléphone. Une case
/// cochée arrive sous la forme `tab_<identifiant>=on` ; `order` (identifiants
/// séparés par des virgules) donne l'ordre, les cases cochées qu'il oublie
/// suivent dans l'ordre de la liste.
pub async fn set_tabs(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<HashMap<String, String>>,
) -> AppResult<Response> {
    let checked: Vec<&str> = form
        .keys()
        .filter_map(|name| name.strip_prefix("tab_"))
        .collect();
    let order = form.get("order").map_or("", String::as_str);
    let keys: Vec<&str> = order
        .split(',')
        .map(str::trim)
        .chain(tabbar::ALL.iter().map(|tab| tab.key))
        .filter(|key| checked.contains(key))
        // Messages n'est pas une case : avec la messagerie il est toujours là (`tabbar::du_site`).
        .filter(|key| *key != "messages")
        .collect();
    if ctx.messages.is_some() && keys.len() > tabbar::MAX_SITE {
        ctx.flash_error(format!("{} raccourcis au plus.", tabbar::MAX_SITE))
            .await?;
        return Ok(see_other(BARRE_HREF));
    }
    match tabbar::encode(&keys) {
        Ok(value) => {
            store_tabs(&state.db, ctx.user.id, &value).await?;
            ctx.flash_ok("Raccourcis enregistrés").await?;
        }
        Err(message) => ctx.flash_error(message).await?,
    }
    Ok(see_other(BARRE_HREF))
}

#[derive(Deserialize)]
pub struct PasswordForm {
    current: Option<String>,
    new: String,
    confirm: String,
}

pub(crate) const ACTUEL_INCORRECT: &str = "Le mot de passe actuel est incorrect.";

pub(crate) fn longueur_permise(nouveau: &str) -> Result<(), String> {
    if nouveau.chars().count() < password::MIN_LENGTH {
        return Err(format!(
            "Le nouveau mot de passe doit faire au moins {} caractères.",
            password::MIN_LENGTH
        ));
    }
    Ok(())
}

/// Pose le mot de passe et coupe tout le reste, d'un bloc : les sessions sauf
/// `garder`, l'app iPhone, les applications autorisées. Rend la nouvelle
/// génération, à donner à ce qui reste connecté. Aussi pour l'app.
pub(crate) async fn poser_mot_de_passe(
    tx: &mut sqlx::SqliteConnection,
    user: i64,
    hash: &str,
    garder: &str,
) -> AppResult<i64> {
    sqlx::query!(
        "UPDATE users SET password_hash = ? WHERE id = ?",
        hash,
        user
    )
    .execute(&mut *tx)
    .await?;
    let epoch = appareils::couper_les_autres(&mut *tx, user, garder).await?;
    crate::oauth::retirer_autorisations(&mut *tx, user).await?;
    Ok(epoch)
}

/// Un compte lié d'une école « Microsoft seul » ne se connecte jamais par mot de
/// passe : il n'a pas à en poser un.
async fn premier_mot_de_passe_permis(state: &AppState, ctx: &Ctx) -> AppResult<bool> {
    Ok(crate::auth::microsoft::regle_seul(&state.db, ctx.user.id).await? != Some(true))
}

/// Même preuve que pour supprimer un compte sans mot de passe.
async fn connecte_recemment(ctx: &Ctx) -> AppResult<bool> {
    let connecte_le = ctx.session.get::<i64>(SIGNED_IN_AT).await?;
    Ok(suppression::recently_signed_in(connecte_le, time::now()))
}

/// `POST /settings/password` : définit ou change le mot de passe.
pub async fn set_password(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<PasswordForm>,
) -> AppResult<Response> {
    let back = || see_other("/settings/compte");

    // Changer un mot de passe existant demande de le connaître : une session
    // laissée ouverte sur un poste ne suffit pas à prendre le compte.
    if ctx.user.has_password
        && !password::est_le_sien(&state.db, ctx.user.id, form.current.unwrap_or_default()).await?
    {
        ctx.flash_error(ACTUEL_INCORRECT).await?;
        return Ok(back());
    }
    if !ctx.user.has_password {
        if !premier_mot_de_passe_permis(&state, &ctx).await? {
            ctx.flash_error(crate::auth::microsoft::MOT_DE_PASSE_REFUSE)
                .await?;
            return Ok(back());
        }
        if !connecte_recemment(&ctx).await? {
            ctx.flash_error("Reconnecte-toi pour confirmer, puis recommence dans les 10 minutes : aucun mot de passe n'a été enregistré.")
                .await?;
            return Ok(back());
        }
    }
    if let Err(message) = longueur_permise(&form.new) {
        ctx.flash_error(message).await?;
        return Ok(back());
    }
    if form.new != form.confirm {
        ctx.flash_error("Les deux mots de passe ne correspondent pas.")
            .await?;
        return Ok(back());
    }

    let hash = password::hash(form.new).await?;
    let mut tx = state.db.begin().await?;
    // Un mot de passe changé coupe les autres appareils (Appareils
    // connectés) ; celui-ci reste connecté.
    let garder = appareils::current_id(&ctx.session).unwrap_or_default();
    let epoch = poser_mot_de_passe(&mut tx, ctx.user.id, &hash, &garder).await?;
    ctx.session.insert(EPOCH, epoch).await?;
    tx.commit().await?;
    ctx.flash_ok(if ctx.user.organisation_id.is_some() {
        "Mot de passe enregistré ; les autres appareils sont déconnectés"
    } else {
        "Mot de passe enregistré ; les autres appareils sont déconnectés, et les applications autorisées doivent redemander l'accès"
    })
        .await?;
    Ok(back())
}

/// `POST /settings/google/unlink`
pub async fn unlink_google(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    // Sans mot de passe, Google est le seul moyen d'entrer : on ne le retire pas.
    if !ctx.user.has_password {
        ctx.flash_error("Définis d'abord un mot de passe, sinon tu ne pourrais plus te connecter.")
            .await?;
        return Ok(see_other("/settings/compte"));
    }
    sqlx::query!(
        "UPDATE users SET google_sub = NULL WHERE id = ?",
        ctx.user.id
    )
    .execute(&state.db)
    .await?;
    ctx.flash_ok("Compte Google délié").await?;
    Ok(see_other("/settings/compte"))
}

#[derive(Deserialize)]
pub struct CalendarForm {
    pub(crate) name: String,
    pub(crate) url: String,
    pub(crate) space_id: i64,
}

/// Ajoute une source iCal à un espace (déjà vérifié), après les mêmes
/// vérifications que Réglages : un nom, une adresse HTTPS publique, le plafond
/// d'agendas du compte. Rend
/// son identifiant, son nom et son adresse, ou le refus à montrer. Aussi
/// pour l'API.
pub(crate) async fn add_source(
    db: &sqlx::SqlitePool,
    user: i64,
    space: i64,
    raw_name: &str,
    raw_url: &str,
) -> AppResult<Result<(i64, String, String), String>> {
    let name: String = raw_name
        .trim()
        .chars()
        .take(SOURCE_NAME_MAX_CHARS)
        .collect();
    if name.is_empty() {
        return Ok(Err("Donne un nom à cet agenda.".into()));
    }
    let url = match sync::validate_url(raw_url) {
        Ok(url) => url,
        Err(message) => return Ok(Err(message.into())),
    };
    let now = time::now();
    // Compté dans la même requête : deux ajouts en même temps tiennent le plafond.
    let mut tx = db.begin().await?;
    let ajout = sqlx::query(
        "INSERT INTO calendar_sources (id, user_id, space_id, name, ical_url, created_at)
         SELECT (SELECT dernier + 1 FROM calendar_numero), ?1, ?2, ?3, '', ?4
          WHERE (SELECT count(*) FROM calendar_sources WHERE user_id = ?1) < ?5",
    )
    .bind(user)
    .bind(space)
    .bind(&name)
    .bind(now)
    .bind(ajout::SOURCES_MAX)
    .execute(&mut *tx)
    .await?;
    if ajout.rows_affected() == 0 {
        return Ok(Err(ajout::complet()));
    }
    let id = ajout.last_insert_rowid();
    crate::calendar::liens::poser(&mut tx, id, &url).await?;
    tx.commit().await?;
    Ok(Ok((id, name, url)))
}

/// `/add agenda` : ajoute une source iCal et la synchronise aussitôt. Le site passe par
/// `calendar::ajout`, qui lit le lien avant de l'enregistrer.
pub async fn add_calendar(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<CalendarForm>,
) -> AppResult<Response> {
    let back = || see_other("/settings/agenda");
    let Some(space) = ctx.space_by_id(form.space_id) else {
        return Err(AppError::NotFound);
    };
    if let Err(attente) = ratelimit::passer(&state.debit_flux, &ctx.user.id) {
        ctx.flash_error(format!(
            "Trop d'essais d'affilée. Réessaie dans {attente}\u{a0}s."
        ))
        .await?;
        return Ok(back());
    }
    let (id, name, url) =
        match add_source(&state.db, ctx.user.id, space.id, &form.name, &form.url).await? {
            Ok(added) => added,
            Err(message) => {
                ctx.flash_error(message).await?;
                return Ok(back());
            }
        };

    match sync::sync_source(&state, id, &url).await {
        Ok(count) => {
            let imported = match count {
                0 => "aucun événement importé".to_string(),
                1 => "1 événement importé".to_string(),
                n => format!("{n} événements importés"),
            };
            ctx.flash_ok(format!("Agenda « {name} » ajouté : {imported}"))
                .await?
        }
        Err(error) => {
            ctx.flash_error(format!(
                "Agenda « {name} » ajouté, mais Survol n'a pas pu le lire ({error}). Nouvel essai dans l'heure."
            ))
            .await?;
        }
    }
    Ok(back())
}

/// `POST /settings/calendars/{id}/delete` : supprime la source et son cache.
pub async fn delete_calendar(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let deleted = sqlx::query!(
        "DELETE FROM calendar_sources WHERE id = ? AND user_id = ?",
        id,
        ctx.user.id
    )
    .execute(&state.db)
    .await?
    .rows_affected();
    if deleted == 0 {
        return Err(AppError::NotFound);
    }
    ctx.flash_ok("Agenda supprimé").await?;
    Ok(see_other("/settings/agenda"))
}

#[derive(Deserialize)]
pub struct MomentForm {
    /// Identifiant de l'espace des jours sans cours ; vide pour désactiver.
    space: String,
}

/// Enregistre l'espace « moment » (déjà vérifié), ou le désactive. Aussi
/// pour l'API.
pub(crate) async fn store_moment(
    db: &sqlx::SqlitePool,
    user: i64,
    space: Option<i64>,
) -> AppResult<()> {
    sqlx::query!(
        "UPDATE users SET moment_space = ? WHERE id = ?",
        space,
        user
    )
    .execute(db)
    .await?;
    Ok(())
}

/// `POST /settings/moment` : réglage « espace du moment » à l'ouverture.
pub async fn set_moment(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<MomentForm>,
) -> AppResult<Response> {
    let space = match form.space.trim() {
        "" => None,
        id => {
            let id: i64 = id.parse().map_err(|_| AppError::NotFound)?;
            // Un espace en service de l'utilisateur.
            Some(
                ctx.spaces
                    .iter()
                    .find(|s| s.id == id)
                    .ok_or(AppError::NotFound)?
                    .id,
            )
        }
    };
    store_moment(&state.db, ctx.user.id, space).await?;
    ctx.flash_ok(match space {
        Some(_) => "L'app s'ouvrira sur l'espace du moment",
        None => "L'app s'ouvrira sur le dernier espace utilisé",
    })
    .await?;
    Ok(see_other("/settings/espaces"))
}
