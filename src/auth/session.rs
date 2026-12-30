//! Contexte d'une requête authentifiée.
//!
//! [`Ctx`] est l'extracteur que prennent tous les handlers protégés : il
//! garantit qu'un utilisateur est connecté et charge ce dont chaque page a
//! besoin (utilisateur, espaces, espace actif, jeton CSRF). Un handler qui ne
//! le demande pas n'a accès à aucune donnée utilisateur ; toutes les requêtes
//! SQL filtrent ensuite sur `ctx.user.id`.

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use tower_sessions::cookie::time::Duration;
use tower_sessions::{Expiry, Session};

use crate::AppState;
use crate::appli::editeur::{self, Editeur};
use crate::auth::partage;
use crate::dashboard::jour::rail;
use crate::messagerie::accord::Ouverture;
use crate::registry::{self, Tool};
use crate::settings::palette::Palette;
use crate::spaces::{self, Space, SpaceTag, url};
use crate::tabbar::{self, Tab};
use crate::web::{self, AppError, AppResult, csrf};

/// Clés du contenu de la session (stocké côté serveur, dans SQLite).
pub const USER_ID: &str = "uid";
/// Génération des sessions du compte au moment de la connexion (voir
/// `settings::appareils`) : si `users.session_epoch` a changé depuis, la
/// session ne vaut plus rien. Absente (session d'avant) : 0.
pub const EPOCH: &str = "epoch";
pub const ACTIVE_SPACE: &str = "space";
/// Heure de la connexion (secondes Unix) : une action sensible sans mot de
/// passe à taper (compte Google seul) demande une connexion récente.
pub const SIGNED_IN_AT: &str = "signed_in_at";
const FLASH: &str = "flash";
/// Page demandée sans être connecté : la connexion y ramène.
pub const AFTER_LOGIN: &str = "after_login";

/// Écriture refusée depuis un onglet ouvert sur un espace disparu.
const STALE_TAB: &str = "Cet espace n'est plus accessible : rien n'a été enregistré.";

/// Durée d'une session connectée : 30 jours glissants (repoussés à chaque visite).
pub const LOGGED_IN_DAYS: i64 = 30;
/// Une session anonyme ne sert qu'à porter le jeton CSRF du formulaire de
/// connexion : elle expire vite pour ne pas remplir la table.
pub const ANONYMOUS_HOURS: i64 = 1;

#[derive(Debug, Clone)]
pub struct User {
    pub id: i64,
    pub email: String,
    /// `dark`, `light`, ou `None` pour suivre le réglage du système.
    pub theme: Option<String>,
    /// Clé du thème (`settings::palette::PALETTES`).
    pub palette: String,
    pub has_password: bool,
    pub google_linked: bool,
    /// Raccourcis du téléphone (voir [`crate::tabbar`]), `None` = par défaut.
    pub mobile_tabs: Option<String>,
    pub first_name: String,
    pub last_name: String,
    /// Fond de l'avatar par défaut : un accent (voir `spaces::COLORS`).
    pub avatar_color: String,
    pub has_avatar: bool,
    pub avatar_version: i64,
    /// `small`, `large`, ou `None` pour la taille normale.
    pub ui_size: Option<String>,
    pub sidebar_floating: bool,
    /// Rail du jour replié ou ouvert ; `None` : selon la page.
    pub rail_replie: Option<bool>,
    /// « Espace du moment » à l'ouverture : l'espace des jours sans cours,
    /// `None` si le réglage est désactivé.
    pub moment_space: Option<i64>,
    /// Affichage (voir `settings::display`) : pas d'animation, écran de
    /// lancement, largeur et police des notes, correcteur.
    pub reduce_motion: bool,
    pub launch_screen: bool,
    pub note_width: String,
    pub note_font: String,
    pub spellcheck: bool,
    /// Agenda et tâches (voir `settings::agenda`) : quand une tâche cochée
    /// disparaît, heures de la grille (`None` : automatique), semaine.
    pub done_tasks: String,
    pub cal_start_hour: Option<i64>,
    pub cal_end_hour: Option<i64>,
    pub cal_week: String,
    /// Jours de garde de la corbeille de ses espaces : 7, 30 ou 90.
    pub trash_days: i64,
    /// Génération des sessions du compte (voir [`EPOCH`]).
    pub session_epoch: i64,
    /// « Pour commencer » (Accueil) n'a pas été fermé, ni l'ancienne visite vue.
    pub visite_a_voir: bool,
    /// Organisation (école) du compte, `None` sans organisation. Relue en
    /// base à chaque requête, jamais gardée dans la session : une sortie ou
    /// une clôture vaut dès la requête suivante.
    pub organisation_id: Option<i64>,
    /// Administrateur d'école : jamais administrateur d'installation.
    pub org_admin: bool,
    /// Son organisation est fermée : la session ne vaut plus rien.
    pub organisation_fermee: bool,
}

impl User {
    /// 404 pour un compte d'organisation : ce qui n'existe pas pour lui
    /// (jetons d'API, connecteurs).
    pub fn sans_organisation(&self) -> AppResult<()> {
        match self.organisation_id {
            Some(_) => Err(AppError::NotFound),
            None => Ok(()),
        }
    }

    /// « Prénom Nom », ou l'email tant que le profil est vide. Pour soi-même
    /// seulement : ce qu'un autre compte voit passe par `spaces::nom_du_compte`.
    pub fn display_name(&self) -> String {
        let name = format!("{} {}", self.first_name, self.last_name);
        match name.trim() {
            "" => self.email.clone(),
            name => name.to_string(),
        }
    }

    /// Initiales de l'avatar par défaut : celles du prénom et du nom, ou la
    /// première lettre de l'email.
    pub fn initials(&self) -> String {
        let first = |s: &str| s.trim().chars().next();
        let letters: String = [first(&self.first_name), first(&self.last_name)]
            .into_iter()
            .flatten()
            .collect();
        let letters = if letters.is_empty() {
            first(&self.email).map(String::from).unwrap_or_default()
        } else {
            letters
        };
        letters.to_uppercase()
    }

    /// Adresse de la photo de profil, avec sa version (cache d'un an).
    pub fn avatar_url(&self) -> Option<String> {
        self.has_avatar
            .then(|| format!("/profile/avatar?v={}", self.avatar_version))
    }
}

/// Message affiché une seule fois sur la page suivante (après une redirection).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Flash {
    /// `ok` ou `error`.
    pub kind: String,
    pub text: String,
    /// Lien affiché après le texte : adresse et libellé.
    #[serde(default)]
    pub link: Option<(String, String)>,
    /// Bouton « Annuler », à la place du lien : adresse du `POST`, et page où revenir.
    #[serde(default)]
    pub annuler: Option<(String, String)>,
}

pub struct Ctx {
    pub user: User,
    /// Espaces en service (sélecteur, choix d'un espace).
    pub spaces: Vec<Space>,
    /// Espaces archivés : ouverts seulement par leur adresse, restaurables.
    pub archived: Vec<Space>,
    /// L'espace actif vient de l'adresse (`/e/<slug>/…`).
    pub from_url: bool,
    pub active: Space,
    pub csrf: String,
    pub session: Session,
    /// Fin de l'essai d'un compte né d'une invitation (`essai`), et si elle est passée.
    pub essai: Option<i64>,
    pub lecture_seule: bool,
    /// Chemin + query de la requête, pour y revenir après un changement d'espace.
    pub path: String,
    /// Chargement complet de la page (adresse tapée, rechargement, ouverture
    /// de l'app), par opposition à une requête htmx : navigation, fragment.
    pub launch: bool,
    /// Conversions en cours (pages seulement, pas les fragments), et si l'une
    /// part d'un fichier de l'onglet Outils.
    pub jobs: (i64, bool, Option<i64>),
    /// Outils de l'espace actif : réglables et affichés (voir `registry`).
    pub tools: registry::Shown,
    /// L'annuaire « Mon école » est ouvert pour l'école de ce compte (voir
    /// `annuaire`). Faux sans école.
    pub annuaire: bool,
    /// La messagerie est ouverte à ce compte : messages non lus et invitations
    /// (0 pour un fragment). `None` : éteinte, ou compte sans école.
    pub messages: Option<i64>,
    /// Invitations à un espace, en attente de réponse (0 pour un fragment).
    pub invitations: i64,
    /// Signaler et bloquer sont en service (`SIGNALEMENT_ACTIF`).
    pub signalement: bool,
    /// Le rail du jour de cette page ; `None` pour un fragment, une page qui
    /// n'en a pas ou un compte neuf.
    pub rail: Option<rail::Cadre>,
}

/// Ce que le gabarit `layout.html` affiche autour de chaque page.
pub struct Shell {
    /// Numéro du compte (`data-compte`) : app.js ne relie les notifications de
    /// ce navigateur qu'au compte qui les a activées.
    pub compte: i64,
    /// Entrée de menu active : `dashboard`, `notes`, `calendar`, `settings`.
    pub nav: &'static str,
    pub email: String,
    /// « Prénom Nom », ou l'email si le profil est vide.
    pub name: String,
    /// Avatar : photo s'il y en a une, sinon initiales sur un fond coloré.
    pub initials: String,
    pub avatar_color: String,
    pub avatar_url: Option<String>,
    /// Taille de l'interface : `small`, `large`, ou vide (normale).
    pub ui_size: String,
    /// Barre latérale détachée (cachée à gauche) plutôt qu'ancrée.
    pub sidebar_floating: bool,
    /// `dark`, `light` ou chaîne vide (suivre le système).
    pub theme: String,
    pub palette: &'static Palette,
    pub spaces: Vec<Space>,
    /// Espaces archivés (Réglages).
    pub archived: Vec<Space>,
    pub active: Space,
    pub csrf: String,
    pub path: String,
    pub flash: Option<Flash>,
    /// Barre de raccourcis du téléphone, sans les outils masqués.
    pub tabs: Vec<&'static Tab>,
    /// Outils affichés dans l'espace actif (barre latérale).
    pub tools: Vec<&'static Tool>,
    /// Écran de lancement (logo sur fond noir) : seulement au chargement
    /// complet, jamais pendant une navigation htmx, ni si le compte l'a
    /// coupé ou a réduit les animations.
    pub launch: bool,
    /// Pas d'animation, réglé sur le compte (`data-motion` sur `#app`).
    pub reduce_motion: bool,
    /// Lancer la visite guidée (`data-tour`, app.js) : demandée depuis l'Aide.
    pub tour: bool,
    /// Largeur (`normal`, `wide`) et police (`sans`, `serif`, `mono`) des notes.
    pub note_width: String,
    pub note_font: String,
    /// Correcteur orthographique de l'éditeur de notes.
    pub spellcheck: bool,
    /// Début des adresses de l'espace actif : `/e/ecole`.
    pub base: String,
    /// Conversions en cours : l'indicateur de la barre latérale.
    /// Essai fini : le bandeau « lecture seule ».
    pub lecture_seule: bool,
    pub jobs_active: i64,
    /// Lien de l'indicateur : l'onglet Outils, ou les fichiers de l'espace
    /// de la conversion (voir `tools::jobs_link`).
    pub jobs_href: String,
    /// L'entrée « Mon école » (annuaire) de la barre latérale.
    pub has_ecole: bool,
    /// L'entrée « Messages » et sa pastille (voir [`Ctx::messages`]).
    pub messages: Option<i64>,
    /// Pastille de Réglages et de Plus (voir [`Ctx::invitations`]).
    pub invitations: i64,
    /// Les entrées « Signaler » et « Bloquer » (`SIGNALEMENT_ACTIF`).
    pub signalement: bool,
    /// Le rail du jour (voir [`Ctx::rail`]).
    pub rail: Option<rail::Cadre>,
    /// Session ouverte avec « Ordinateur partagé » : le rappel sous le nom, et
    /// `data-partage` (app.js).
    pub partage: bool,
}

impl Shell {
    /// Page de Réglages : les réglages sont communs à tous les espaces, donc
    /// pas d'île pour changer d'espace (ni de balayage, que l'île porte), et
    /// un accent neutre (le texte : blanc ou noir selon le thème) au lieu de
    /// la couleur de l'espace actif.
    pub fn is_settings(&self) -> bool {
        self.nav == "settings"
    }

    /// Couleur et icône proposées par « Nouvel espace », là où l'on change
    /// d'espace. `None` : le compte ne peut pas en créer.
    pub fn nouvel_espace(&self) -> Option<(&'static str, &'static str)> {
        (!self.lecture_seule && self.spaces.len() < crate::spaces::MAX_SPACES)
            .then(|| crate::spaces::suggestion(&self.spaces))
    }

    /// L'espace ouvert a des membres (ni Perso, ni un espace archivé).
    pub fn a_des_membres(&self) -> bool {
        !self.active.is_overview() && !self.active.archived
    }

    /// Qui voit ce qui est rangé dans cet espace du compte.
    pub fn vu_par(&self, espace: &i64) -> String {
        self.spaces
            .iter()
            .chain(&self.archived)
            .find(|s| s.id == *espace)
            .map(Space::vu_par)
            .unwrap_or_default()
    }

    /// Le compte peut inviter dans l'espace ouvert.
    pub fn peut_inviter(&self) -> bool {
        self.a_des_membres() && self.active.mine && !self.lecture_seule
    }

    /// L'outil est affiché dans l'espace actif.
    pub fn has_tool(&self, id: &str) -> bool {
        self.tools.iter().any(|t| t.id == id)
    }
}

impl Ctx {
    /// Prépare l'habillage d'une page entière. Consomme le message flash en
    /// attente : à n'appeler que pour une page, pas pour un fragment.
    /// Construit le gabarit commun des pages. `nav` : l'entrée de la barre
    /// latérale mise en avant (`"settings"` pour toutes les pages de Réglages,
    /// voir [`Shell::is_settings`]).
    pub async fn shell(&self, nav: &'static str) -> AppResult<Shell> {
        let flash = self.session.remove::<Flash>(FLASH).await?;
        // Une note est dans Fichiers : c'est son entrée qui s'allume.
        let fichiers = self.tools.is_shown("files");
        let nav = match nav {
            "notes" if fichiers => "files",
            "files" if self.tools.notes_seules() => "notes",
            nav => nav,
        };
        Ok(Shell {
            compte: self.user.id,
            nav,
            email: self.user.email.clone(),
            name: self.user.display_name(),
            initials: self.user.initials(),
            avatar_color: self.user.avatar_color.clone(),
            avatar_url: self.user.avatar_url(),
            ui_size: self.user.ui_size.clone().unwrap_or_default(),
            sidebar_floating: self.user.sidebar_floating,
            theme: self.user.theme.clone().unwrap_or_default(),
            palette: Palette::du_compte(&self.user.palette),
            spaces: self.spaces.clone(),
            archived: self.archived.clone(),
            base: format!("/e/{}", self.active.slug),
            active: self.active.clone(),
            csrf: self.csrf.clone(),
            path: self.path.clone(),
            flash,
            tabs: tabbar::du_site(
                self.user.mobile_tabs.as_deref(),
                fichiers,
                self.messages.is_some(),
            )
            .into_iter()
            .filter(|tab| {
                registry::tool_of_tab(tab.key).is_none_or(|id| self.tools.is_shown(id))
                    && tab.permis(self.messages.is_some())
            })
            .collect(),
            tools: self.tools.visible().collect(),
            launch: self.launch && self.user.launch_screen && !self.user.reduce_motion,
            reduce_motion: self.user.reduce_motion,
            tour: nav == "dashboard" && self.visite_demandee(),
            note_width: self.user.note_width.clone(),
            note_font: self.user.note_font.clone(),
            spellcheck: self.user.spellcheck,
            lecture_seule: self.lecture_seule,
            jobs_active: self.jobs.0,
            jobs_href: crate::tools::jobs_link(self.jobs.1, self.jobs.2, &self.all_spaces()),
            has_ecole: self.annuaire,
            messages: self.messages,
            invitations: self.invitations,
            signalement: self.signalement,
            rail: self.rail.clone(),
            partage: partage::est_partagee(&self.session).await?,
        })
    }

    /// « Revoir la visite » de l'Aide : `/?visite=1`.
    pub fn visite_demandee(&self) -> bool {
        self.path
            .split_once('?')
            .is_some_and(|(_, query)| query.split('&').any(|p| p == "visite=1"))
    }

    pub async fn flash_ok(&self, text: impl Into<String>) -> AppResult<()> {
        set_flash(&self.session, "ok", text).await
    }

    pub async fn flash_error(&self, text: impl Into<String>) -> AppResult<()> {
        set_flash(&self.session, "error", text).await
    }

    /// Message suivi d'un lien (`kind` : `ok` ou `error`).
    pub async fn flash_link(
        &self,
        kind: &str,
        text: &str,
        href: &str,
        label: &str,
    ) -> AppResult<()> {
        self.session
            .insert(
                FLASH,
                Flash {
                    kind: kind.into(),
                    text: text.into(),
                    link: Some((href.into(), label.into())),
                    annuler: None,
                },
            )
            .await?;
        Ok(())
    }

    /// Message d'une mise à la corbeille : « Annuler » (`POST` vers `action`) ramène l'élément, puis revient à `next`.
    pub async fn flash_annuler(&self, text: String, action: String, next: &str) -> AppResult<()> {
        self.session
            .insert(
                FLASH,
                Flash {
                    kind: "ok".into(),
                    text,
                    link: Some((
                        crate::trash::page::PLACE.into(),
                        "Ouvrir la corbeille".into(),
                    )),
                    annuler: Some((action, next.into())),
                },
            )
            .await?;
        Ok(())
    }

    /// Espace de l'utilisateur portant cet identifiant, archivé ou non.
    pub fn space_by_id(&self, id: i64) -> Option<&Space> {
        self.spaces
            .iter()
            .chain(&self.archived)
            .find(|s| s.id == id)
    }

    /// Tous les espaces, archivés compris.
    pub fn all_spaces(&self) -> Vec<Space> {
        self.spaces.iter().chain(&self.archived).cloned().collect()
    }

    /// Espace dont montrer le contenu : `None` pour tous (Perso, vue
    /// d'ensemble), sauf si `only` demande le seul contenu propre de Perso.
    pub fn scope(&self, only: bool) -> Option<i64> {
        (only || !self.active.is_overview()).then_some(self.active.id)
    }

    /// Pastille d'un élément dont l'espace n'est pas l'espace actif.
    pub fn tag_of(&self, space_id: i64) -> Option<SpaceTag> {
        if space_id == self.active.id {
            return None;
        }
        self.space_by_id(space_id).map(|s| SpaceTag {
            name: s.name.clone(),
            color: s.color.clone(),
        })
    }
}

pub async fn set_flash(session: &Session, kind: &str, text: impl Into<String>) -> AppResult<()> {
    session
        .insert(
            FLASH,
            Flash {
                kind: kind.into(),
                text: text.into(),
                link: None,
                annuler: None,
            },
        )
        .await?;
    Ok(())
}

/// Tire au hasard (par SQLite) la couleur de l'avatar par défaut et la garde.
async fn draw_avatar_color(db: &sqlx::SqlitePool, user_id: i64) -> AppResult<String> {
    let draw: i64 = sqlx::query_scalar!(r#"SELECT abs(random() % 1000) AS "n!: i64""#)
        .fetch_one(db)
        .await?;
    let index = usize::try_from(draw).unwrap_or(0) % spaces::COLORS.len();
    let color = spaces::COLORS[index].0;
    sqlx::query!(
        "UPDATE users SET avatar_color = ? WHERE id = ? AND avatar_color = ''",
        color,
        user_id
    )
    .execute(db)
    .await?;
    Ok(color.to_string())
}

/// Après [`sign_in`] par Google ou Microsoft : l'heure à laquelle la personne
/// s'est vraiment connectée chez eux (`auth_time` du jeton vérifié), si elle y
/// est. Une session restée ouverte chez eux ne compte pas comme une connexion.
pub(crate) async fn dater(session: &Session, auth_time: Option<i64>) -> AppResult<()> {
    if let Some(le) = auth_time {
        session
            .insert(SIGNED_IN_AT, le.min(crate::time::now()))
            .await?;
    }
    Ok(())
}

/// Ouvre la session d'un utilisateur qui vient de s'authentifier. `partage` : il
/// a coché « Ordinateur partagé » pour cette connexion (voir `auth::partage`).
pub async fn sign_in(
    state: &AppState,
    session: &Session,
    user_id: i64,
    partage: bool,
) -> AppResult<()> {
    // Sur un ordinateur partagé, l'abonnement aux notifications part avec
    // l'ancienne session.
    if !partage
        && let Some(ancienne) = session.id()
        && session.get::<i64>(USER_ID).await? == Some(user_id)
    {
        crate::push::detacher(&state.db, &ancienne.to_string(), user_id).await?;
    }
    // Nouvel identifiant de session et nouveau jeton CSRF : un identifiant
    // connu avant la connexion (fixation de session) ne vaut plus rien.
    session.cycle_id().await?;
    // Une marque « ouverte par Microsoft » ne vaut que pour la connexion qui
    // la pose (après ce `sign_in`), jamais pour la suivante du navigateur.
    session
        .remove::<bool>(crate::auth::microsoft::PAR_MICROSOFT)
        .await?;
    // Une session ne porte jamais un compte et l'éditeur de l'app à la fois.
    session.remove::<Editeur>(editeur::SESSION).await?;
    session.insert(USER_ID, user_id).await?;
    // La génération des sessions du compte, que cette session garde.
    let epoch = sqlx::query_scalar!("SELECT session_epoch FROM users WHERE id = ?", user_id)
        .fetch_one(&state.db)
        .await?;
    session.insert(EPOCH, epoch).await?;
    session.insert(SIGNED_IN_AT, crate::time::now()).await?;
    session.remove::<String>(ACTIVE_SPACE).await?;
    csrf::rotate(session).await?;
    // Le choix de cette connexion, jamais celui de la précédente.
    if partage {
        session.insert(partage::PARTAGE, true).await?;
    } else {
        session.remove::<bool>(partage::PARTAGE).await?;
    }
    session.remove::<bool>(partage::COCHEE).await?;
    // Partagée : `partage::tenir` remplace cette durée.
    session.set_expiry(Some(Expiry::OnInactivity(Duration::days(LOGGED_IN_DAYS))));
    // Les espaces de départ existent dès la première connexion.
    spaces::ensure_defaults(&state.db, user_id).await?;
    Ok(())
}

/// Le compte d'une session qui vaut encore quelque chose (voir [`compte`]).
pub struct Compte {
    pub user: User,
    /// « Microsoft seul » (0056) : compte pas encore lié, ouvert par mot de
    /// passe ; il n'a droit qu'à la page de liaison.
    pub a_lier: bool,
}

/// Le compte connecté dans cette session, relu en base, ou `None` si elle ne
/// vaut plus rien : personne, compte supprimé, adresse retirée de
/// `ALLOWED_EMAILS`, organisation fermée, règle « Microsoft seul », ou
/// génération dépassée (« Déconnecter tous les autres appareils », mot de
/// passe changé).
///
/// Tout ce qui agit au nom d'une session passe par ici ([`Ctx`], OAuth, retours
/// de Google et de Microsoft) : lire [`USER_ID`] seul ne prouve rien.
///
/// Elle ouvre tout le site : elle ne doit jamais reconnaître une session d'une
/// portée plus étroite (`uid_app`, l'éditeur de l'app iPhone), qui a sa propre
/// clé et sa propre fonction (`appli::editeur::compte_app`).
pub async fn compte(state: &AppState, session: &Session) -> AppResult<Option<Compte>> {
    compte_ouvert(state, session, false).await
}

/// La session `id` ouvre-t-elle toujours tout le site à ce compte ? Pour un
/// canal en direct, plus long qu'une requête. Relue en base à chaque fois :
/// celle de la requête garde en mémoire ce qu'elle a lu à l'ouverture.
///
/// Sert aussi à la messagerie : ne jamais y accepter une session de portée plus
/// étroite, comme celle de l'éditeur de l'app (S1), limitée à une note.
pub async fn vaut_encore(
    state: &AppState,
    id: Option<tower_sessions::session::Id>,
    user: i64,
) -> bool {
    let store = std::sync::Arc::new(crate::db::session_store(&state.db));
    let session = Session::new(id, store, None);
    matches!(
        compte(state, &session).await,
        Ok(Some(compte)) if compte.user.id == user && !compte.a_lier
    )
}

/// Comme [`compte`], mais `suspendu_permis` laisse passer un compte suspendu
/// (`signalements`) : seul [`Ctx`] s'en sert, pour qu'il parte avec ses données
/// (`PERMIS_SUSPENDU`) ; tout le reste le traite comme une session coupée.
async fn compte_ouvert(
    state: &AppState,
    session: &Session,
    suspendu_permis: bool,
) -> AppResult<Option<Compte>> {
    let Some(user_id) = session.get::<i64>(USER_ID).await? else {
        return Ok(None);
    };
    let epoch = session.get::<i64>(EPOCH).await?.unwrap_or(0);
    let par_microsoft = session
        .get::<bool>(crate::auth::microsoft::PAR_MICROSOFT)
        .await?
        .unwrap_or(false);
    regles(state, user_id, epoch, par_microsoft, suspendu_permis).await
}

/// Les règles d'un compte, communes à la session du site ([`compte`]) et aux
/// jetons de l'app iPhone (`appli::jetons`) : autorisé, organisation ouverte,
/// génération des sessions (`epoch`), « Microsoft seul » (`par_microsoft` :
/// connexion faite par Microsoft).
pub(crate) async fn compte_permis(
    state: &AppState,
    user_id: i64,
    epoch: i64,
    par_microsoft: bool,
) -> AppResult<Option<Compte>> {
    regles(state, user_id, epoch, par_microsoft, false).await
}

/// Le corps de [`compte_permis`]. `suspendu_permis` (seule la session du site
/// de [`Ctx`] le pose, jamais l'app ni son éditeur) laisse passer un compte
/// suspendu, qui n'a ensuite que `PERMIS_SUSPENDU`.
async fn regles(
    state: &AppState,
    user_id: i64,
    epoch: i64,
    par_microsoft: bool,
    suspendu_permis: bool,
) -> AppResult<Option<Compte>> {
    let Some(user) = sqlx::query_as!(
        User,
        r#"SELECT id AS "id!", email, theme, palette,
                      password_hash IS NOT NULL AS "has_password!: bool",
                      google_sub IS NOT NULL AS "google_linked!: bool",
                      mobile_tabs, first_name, last_name, avatar_color,
                      avatar IS NOT NULL AS "has_avatar!: bool", avatar_version,
                      ui_size, sidebar_floating AS "sidebar_floating!: bool",
                      rail_replie AS "rail_replie: bool",
                      moment_space,
                      reduce_motion AS "reduce_motion!: bool",
                      launch_screen AS "launch_screen!: bool",
                      note_width, note_font,
                      spellcheck AS "spellcheck!: bool",
                      done_tasks, cal_start_hour, cal_end_hour, cal_week,
                      trash_days, session_epoch,
                      visite_vue_le IS NULL AS "visite_a_voir!: bool",
                      organisation_id, org_admin AS "org_admin!: bool",
                      coalesce((SELECT o.closed_at IS NOT NULL FROM organisations o
                                WHERE o.id = users.organisation_id), 0)
                          AS "organisation_fermee!: bool"
               FROM users WHERE id = ?"#,
        user_id
    )
    .fetch_optional(&state.db)
    .await?
    else {
        return Ok(None);
    };
    let permis = if suspendu_permis {
        state.adresse_permise(&user.email).await?
    } else {
        state.is_allowed(&user.email).await?
    };
    if user.organisation_fermee || epoch != user.session_epoch || !permis {
        return Ok(None);
    }
    let mut a_lier = false;
    if user.organisation_id.is_some()
        && !par_microsoft
        && let Some(lie) = crate::auth::microsoft::regle_seul(&state.db, user.id).await?
    {
        // Compte lié : seule une session ouverte par Microsoft vaut.
        if lie {
            return Ok(None);
        }
        a_lier = true;
    }
    Ok(Some(Compte { user, a_lier }))
}

impl FromRequestParts<AppState> for Ctx {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let session = Session::from_request_parts(parts, state)
            .await
            .map_err(IntoResponse::into_response)?;

        let internal = |e: AppError| e.into_response();

        // L'éditeur de l'app iPhone : seulement les routes de sa note.
        let de_l_app = session
            .get::<Editeur>(editeur::SESSION)
            .await
            .map_err(|e| internal(e.into()))?
            .is_some();
        let Compte { mut user, a_lier } = if de_l_app {
            editeur::admettre(state, &session, parts)
                .await
                .map_err(internal)??
        } else {
            let user_id = session
                .get::<i64>(USER_ID)
                .await
                .map_err(|e| internal(e.into()))?;
            if user_id.is_none() {
                remember_target(&session, parts).await;
                return Err(login_redirect(parts));
            }
            let Some(compte) = compte_ouvert(state, &session, true)
                .await
                .map_err(internal)?
            else {
                let _ = session.flush().await;
                return Err(login_redirect(parts));
            };
            compte
        };

        let suspendu = crate::signalements::suspendu(&state.db, user.id)
            .await
            .map_err(|e| internal(e.into()))?;

        // Essai fini (compte né d'une invitation) : lecture seule. Une
        // écriture est refusée ici, pour tout le site, sauf celles du compte.
        let essai = crate::essai::fin(&state.db, user.id)
            .await
            .map_err(|e| internal(e.into()))?;
        let lecture_seule =
            crate::essai::termine(state.config.stripe.is_some(), essai, crate::time::now());
        if lecture_seule
            && !matches!(parts.method, Method::GET | Method::HEAD)
            && !crate::essai::ecriture_permise(parts.uri.path())
        {
            return Err(AppError::LectureSeule.into_response());
        }

        // « Microsoft seul » : un compte pas encore lié n'a que la page de liaison.
        if a_lier && !suspendu && !crate::auth::microsoft::LIAISON_SEULE.contains(&parts.uri.path())
        {
            return Err(web::sortie(&parts.headers, "/microsoft/lier"));
        }

        // Compte suspendu : ses données et son départ, rien d'autre.
        if suspendu && !crate::signalements::PERMIS_SUSPENDU.contains(&parts.uri.path()) {
            return Err(web::sortie(&parts.headers, crate::signalements::SUSPENDU));
        }

        // Fond de l'avatar par défaut : tiré au hasard la première fois, puis gardé.
        if user.avatar_color.is_empty() {
            user.avatar_color = draw_avatar_color(&state.db, user.id)
                .await
                .map_err(internal)?;
        }

        let (archived, spaces): (Vec<Space>, Vec<Space>) = spaces::list(&state.db, user.id)
            .await
            .map_err(internal)?
            .into_iter()
            .partition(|s| s.archived);
        let wanted = session
            .get::<String>(ACTIVE_SPACE)
            .await
            .map_err(|e| internal(e.into()))?;
        // L'espace actif : celui de l'adresse (`/e/<slug>/…`, retenu comme
        // dernier espace utilisé), sinon celui de l'onglet (en-tête des
        // requêtes htmx), sinon celui de la session.
        let from_url = parts.extensions.get::<url::UrlSpace>().map(|s| s.0.clone());
        let from_tab = parts
            .headers
            .get(url::HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        // Un espace archivé s'ouvre par son adresse ; l'onglet ouvert dessus
        // (en-tête) et la session qui le retient y restent, sinon ses
        // fragments et ses écritures partiraient dans Perso.
        let by_slug = |slug: &str| spaces.iter().chain(&archived).find(|s| s.slug == slug);
        // L'onglet nomme un espace qui n'existe plus pour ce compte (supprimé,
        // quitté, membre retiré). Une page se rabat sur le dernier espace
        // utilisé, qu'elle montre ; une écriture est refusée, pour ne rien
        // ranger dans un autre espace sans le dire.
        let stale_tab = from_url.is_none()
            && from_tab
                .as_deref()
                .is_some_and(|slug| by_slug(slug).is_none());
        if stale_tab && !matches!(parts.method, Method::GET | Method::HEAD) {
            let _ = set_flash(&session, "error", STALE_TAB).await;
            // En HTML : la page d'erreur générique (`web::error`) ne réécrit
            // que les refus en texte brut, et perdrait l'en-tête.
            let body = format!(
                r#"<p class="frag-error" role="alert">{}</p>"#,
                web::escape(STALE_TAB)
            );
            let mut response = (StatusCode::CONFLICT, axum::response::Html(body)).into_response();
            response
                .headers_mut()
                .insert("hx-redirect", HeaderValue::from_static("/"));
            return Err(response);
        }
        let in_url = from_url.is_some();
        let active = if let Some(slug) = from_url {
            // Un espace inconnu (ou d'un autre compte) dans l'adresse : 404.
            // Un espace archivé s'ouvre par son adresse.
            let Some(space) = by_slug(&slug).cloned() else {
                // Ancienne adresse de l'espace Entreprise (0049) : le compte
                // qui a `entreprise` et plus de `taff` est renvoyé, même
                // méthode, sur la même page.
                if slug == "taff" && by_slug("entreprise").is_some() {
                    let tail = parts.uri.path_and_query().map_or("/", |p| p.as_str());
                    return Err(axum::response::Redirect::permanent(&format!(
                        "/e/entreprise{tail}"
                    ))
                    .into_response());
                }
                return Err(AppError::NotFound.into_response());
            };
            if wanted.as_deref() != Some(slug.as_str()) {
                session
                    .insert(ACTIVE_SPACE, &slug)
                    .await
                    .map_err(|e| internal(e.into()))?;
            }
            space
        } else {
            from_tab
                .as_deref()
                .and_then(by_slug)
                .or_else(|| wanted.as_deref().and_then(by_slug))
                .or_else(|| spaces.first())
                .cloned()
                .ok_or_else(|| {
                    internal(AppError::Internal(anyhow::anyhow!(
                        "utilisateur sans espace"
                    )))
                })?
        };

        // `spaces::url::rewrite` préfixe ses redirections avec cet espace.
        if let Some(resolved) = parts.extensions.get::<url::ResolvedSpace>() {
            resolved.set(&active.slug);
        }

        let tools = registry::load(state, user.id, active.id)
            .await
            .map_err(internal)?;
        // Module coupé (Réglages › Modules) : aucune de ses adresses n'existe
        // pour ce compte, pages, fragments et écritures comprises.
        // Fichiers coupé, sa page reste la liste des notes (`Shown::notes_seules`).
        let notes = parts.uri.path() == "/files" && tools.notes_seules();
        if !notes && registry::module_of_path(parts.uri.path()).is_some_and(|id| tools.is_cut(id)) {
            return Err(AppError::NotFound.into_response());
        }

        let csrf = csrf::token(&session).await.map_err(internal)?;
        let annuaire = match user.organisation_id {
            Some(ecole) => crate::annuaire::ouvert(&state.db, ecole)
                .await
                .map_err(|e| internal(e.into()))?,
            None => false,
        };
        // L'entrée se montre aussi à qui n'a pas encore répondu : elle ouvre la
        // page de l'accord. Refusé, elle disparaît (Réglages › Compte la rend).
        let messages = match crate::messagerie::accord::ouverture(state, user.id)
            .await
            .map_err(|e| internal(e.into()))?
        {
            Ouverture::Absente | Ouverture::Retiree(_) => None,
            _ if web::is_fragment_request(&parts.headers) => Some(0),
            Ouverture::AAccepter(_) | Ouverture::Ouverte(_) => Some(
                crate::messagerie::non_lus(state, user.id)
                    .await
                    .map_err(|e| internal(e.into()))?,
            ),
        };
        let invitations: i64 = if web::is_fragment_request(&parts.headers) {
            0
        } else {
            sqlx::query_scalar("SELECT count(*) FROM space_invitations WHERE user_id = ?")
                .bind(user.id)
                .fetch_one(&state.db)
                .await
                .map_err(|e| internal(e.into()))?
        };
        let path = parts
            .uri
            .path_and_query()
            .map(|p| p.as_str().to_string())
            .unwrap_or_else(|| "/".into());
        // htmx joint HX-Request à tout ce qu'il demande (navigation hx-boost,
        // retour arrière, fragment) : sans cet en-tête, la page se lance.
        let launch = !parts.headers.contains_key("hx-request");
        // Les conversions en cours ne servent qu'à l'habillage d'une page.
        let jobs = if state.config.work_dir.is_some()
            && !tools.is_cut("files")
            && !web::is_fragment_request(&parts.headers)
        {
            crate::tools::active_jobs(&state.db, user.id)
                .await
                .map_err(internal)?
        } else {
            (0, false, None)
        };

        // Le cadre du rail ne sert qu'à une page entière.
        let rail = match rail::cadre(
            parts.uri.path(),
            parts.uri.query(),
            &tools,
            user.rail_replie,
        ) {
            Some(cadre)
                if !web::is_fragment_request(&parts.headers)
                    && !rail::compte_neuf(&state.db, &user)
                        .await
                        .map_err(internal)? =>
            {
                Some(cadre)
            }
            _ => None,
        };

        // Appareils connectés : la session de cette requête est notée (au
        // plus toutes les cinq minutes). Celle de l'éditeur ne l'est pas : son
        // iPhone est déjà dans la liste.
        if !de_l_app && let Some(id) = session.id() {
            let user_agent = parts
                .headers
                .get(axum::http::header::USER_AGENT)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            let visite = web::est_une_visite(parts);
            crate::settings::appareils::touch(state, &id.to_string(), user.id, user_agent, visite)
                .await;
        }

        Ok(Self {
            user,
            spaces,
            archived,
            from_url: in_url,
            active,
            csrf,
            session,
            path,
            launch,
            jobs,
            tools,
            essai,
            lecture_seule,
            annuaire,
            messages,
            invitations,
            signalement: state.config.signalement,
            rail,
        })
    }
}

/// Renvoie vers la page de connexion.
///
/// Pour un fragment htmx, une redirection classique insérerait la page de
/// connexion au milieu d'un widget : on répond donc 401 avec l'en-tête
/// `HX-Redirect`, que htmx traduit en vraie navigation.
/// Garde la page qu'on voulait ouvrir (une page entière, pas un fragment ni
/// une écriture, ni le canal d'une note en direct), avec son espace, pour y
/// revenir après la connexion.
async fn remember_target(session: &Session, parts: &Parts) {
    if parts.method != Method::GET
        || web::is_fragment_request(&parts.headers)
        || parts.headers.contains_key(axum::http::header::UPGRADE)
    {
        return;
    }
    let path = parts
        .uri
        .path_and_query()
        .map(|p| p.as_str())
        .unwrap_or("/");
    // L'adresse a perdu son préfixe d'espace avant le routage : on le remet.
    let path = match parts.extensions.get::<url::UrlSpace>() {
        Some(space) => url::prefixed(&space.0, path),
        None => path.to_string(),
    };
    if path == "/" || path.len() > 2000 {
        return;
    }
    let _ = session.insert(AFTER_LOGIN, path).await;
}

fn login_redirect(parts: &Parts) -> Response {
    web::sortie(&parts.headers, "/login")
}
