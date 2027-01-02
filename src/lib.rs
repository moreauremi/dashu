//! dashu : espace de travail personnel (dashboard, notes Markdown, emploi du temps).
//!
//! Un dossier par module, chacun avec ses routes, ses handlers et ses
//! requêtes SQL. Ce fichier assemble le tout : état partagé et routeur.

pub mod abonnement;
pub mod administration;
pub mod annonces;
pub mod annuaire;
pub mod api;
pub mod appli;
pub mod assets;
pub mod auth;
pub mod calendar;
pub mod candidatures;
pub mod commands;
pub mod config;
pub mod courrier;
pub mod dashboard;
pub mod db;
#[cfg(feature = "demo")]
pub mod demo;
#[cfg(unix)]
pub mod descripteurs;
pub mod ecole;
pub mod empreintes;
pub mod essai;
pub mod export;
pub mod files;
pub mod folders;
pub mod instance;
pub mod journal;
pub mod mcp;
pub mod memoire;
pub mod messagerie;
pub mod minuteur;
pub mod mots;
pub mod noms;
pub mod notes;
pub mod oauth;
pub mod onelife;
pub mod organisations;
pub mod parrainage;
pub mod plus;
pub mod portfolio;
pub mod profil;
pub mod push;
pub mod registry;
pub mod reinit;
pub mod rejoindre;
pub mod restart;
pub mod reunion;
pub mod revisions;
pub mod settings;
pub mod setup;
pub mod signalements;
pub mod spaces;
pub mod tabbar;
pub mod tableaux;
pub mod tasks;
pub mod time;
pub mod tools;
pub mod trash;
pub mod validation;
pub mod verrou;
pub mod web;

/// Vrai dans le binaire de la démo statique (feature `demo`) : les gabarits
/// ajoutent le bandeau et `demo.js`.
pub const DEMO: bool = cfg!(feature = "demo");

/// Options de compilation que `dashu version --options` liste (et que la
/// carte Instance › Modules lira) : nom, et si ce binaire les porte.
pub const OPTIONS: [(&str, bool); 1] = [("vecteurs", cfg!(feature = "vecteurs"))];

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{DefaultBodyLimit, MatchedPath, Request};
use axum::http::{Extensions, HeaderMap, StatusCode, Version, header};
use axum::middleware::{from_fn, from_fn_with_state};
use axum::routing::{delete, get, post, put};
use sqlx::SqlitePool;
use tower::Layer as _;
use tower_governor::GovernorLayer;
use tower_governor::governor::GovernorConfigBuilder;
use tower_http::CompressionLevel;
use tower_http::compression::CompressionLayer;
use tower_http::compression::predicate::{DefaultPredicate, NotForContentType, Predicate};
use tower_http::trace::TraceLayer;
use tower_sessions::cookie::{Key, SameSite};
use tower_sessions::{Expiry, SessionManagerLayer};

use auth::google::GoogleOidc;
use auth::microsoft::MicrosoftOidc;
use config::Config;

/// État partagé par tous les handlers. Peu coûteux à cloner (des `Arc`).
#[derive(Clone)]
pub struct AppState {
    pub db: SqlitePool,
    pub config: Arc<Config>,
    /// Client HTTP sortant (téléchargement des flux iCal).
    pub http: reqwest::Client,
    /// `None` si la connexion Google n'est pas configurée.
    pub google: Option<Arc<GoogleOidc>>,
    /// `None` si la connexion Microsoft des écoles n'est pas configurée.
    pub microsoft: Option<Arc<MicrosoftOidc>>,
    /// Envois de fichiers dont un morceau est en train d'arriver.
    pub uploads_busy: files::Busy,
    /// Empreinte en cours des envois en plusieurs morceaux.
    pub empreintes: files::Empreintes,
    /// Tenu pendant la copie d'un fichier arrivé vers le service de conversion :
    /// une à la fois (`tools::Copie::Ensuite`).
    pub copies: Arc<tokio::sync::Mutex<()>>,
    /// Sessions des notes ouvertes en direct (voir `notes::live`).
    pub live: Arc<notes::live::Live>,
    /// Pages de la messagerie ouvertes, par compte (`messagerie::live`).
    pub messages: Arc<messagerie::live::Live>,
    /// Tableaux ouverts en direct (`tableaux::live`).
    pub tableaux: Arc<tableaux::live::Live>,
    /// Un envoi à Google Agenda à la fois : deux envois simultanés créeraient
    /// deux fois le même événement (voir `calendar::google`).
    pub google_push: Arc<tokio::sync::Mutex<()>>,
    /// Vrai dès qu'un compte existe ; avant, tout mène au premier lancement
    /// (`setup`).
    pub installed: Arc<std::sync::atomic::AtomicBool>,
    /// Code d'installation de ce démarrage (voir `setup::new_code`).
    pub setup_code: Arc<str>,
    /// Relance demandée après un changement des réglages de l'instance.
    pub restart: Arc<restart::Restart>,
    /// Le pilote du portfolio (module Portfolio), `None` s'il n'est pas réglé.
    pub portfolio: Option<Arc<portfolio::pilot::Pilot>>,
    /// Le service de la mémoire de Claude (outil « Mémoire »), `None` s'il
    /// n'est pas réglé (`MEMOIRE_URL` et `MEMOIRE_TOKEN`).
    pub memoire: Option<Arc<memoire::client::Memoire>>,
    /// Comptes dont l'export des données est en cours (un à la fois).
    pub exports: export::Running,
    /// Tenu pendant l'envoi d'une annonce par courriel : un seul à la fois.
    pub envoi_annonce: Arc<tokio::sync::Mutex<()>>,
    /// Démarrage de ce processus (page `administration`).
    pub demarre_le: i64,
    /// Tenu par tout ce qui change un abonnement chez Stripe (payer, se
    /// rétracter, webhook, suppression de compte) : une chose à la fois.
    /// raccourci : un seul verrou pour tous les comptes, un par compte si les
    /// paiements deviennent assez nombreux pour s'attendre.
    pub paiement: Arc<tokio::sync::Mutex<()>>,
    /// Appareils connectés : dernière note de chaque session.
    pub devices_seen: settings::appareils::Seen,
    /// Notifications web : clés VAPID, client des envois.
    pub push: Arc<push::Push>,
    /// Essais de mot de passe sur `/login`, par compte et par adresse IP.
    pub connexions: Arc<auth::ratelimit::Connexions>,
    /// Demandes de « Mot de passe oublié » : mêmes limites, comptées à part.
    pub oublis: Arc<auth::ratelimit::Connexions>,
    /// Appels de l'API, par compte (voir `api::debit`).
    pub debit_api: Arc<governor::DefaultKeyedRateLimiter<i64>>,
    /// Recherches de la barre, par compte (voir `commands::recherche::debit`).
    pub debit_recherche: Arc<governor::DefaultKeyedRateLimiter<i64>>,
    /// Agendas lus à la demande, par compte (voir `calendar::ajout::debit`).
    pub debit_flux: Arc<governor::DefaultKeyedRateLimiter<i64>>,
    /// Résumés de réunion, par compte (voir `reunion::debit`).
    pub debit_resume: Arc<governor::DefaultKeyedRateLimiter<i64>>,
    /// L'app iPhone : billets de l'éditeur, limites par adresse IP.
    pub porte: Arc<appli::Porte>,
    /// Les courriels (`SMTP_*`) ; sans `SMTP_HOST`, chaque envoi dit pourquoi
    /// il ne part pas.
    pub courrier: Arc<courrier::Courrier>,
}

impl AppState {
    /// Cette adresse peut-elle se servir de Survol ? Jamais pour un compte
    /// suspendu (`signalements`) : jetons, connecteur, courriels et invitations
    /// passent par ici.
    pub async fn is_allowed(&self, email: &str) -> sqlx::Result<bool> {
        Ok(self.adresse_permise(email).await?
            && !signalements::adresse_suspendue(&self.db, email).await?)
    }

    /// Cette adresse a-t-elle le droit de se connecter ? Relu à chaque appel
    /// dans la base : un compte créé par le lien d'une école (`/rejoindre`) se
    /// connecte tout de suite, sans relancer dashu. Seule `ALLOWED_EMAILS`
    /// (variable d'environnement) fige la liste : celle du fichier fait foi.
    /// Pour les connexions et les sessions seulement : un compte suspendu se
    /// connecte encore, pour partir avec ses données (`PERMIS_SUSPENDU`).
    pub async fn adresse_permise(&self, email: &str) -> sqlx::Result<bool> {
        if self.config.from_env.allowed_emails {
            return Ok(self.config.is_allowed(email));
        }
        let email = email.trim().to_lowercase();
        sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM allowed_emails WHERE email = ?) AS "ok!: bool""#,
            email
        )
        .fetch_one(&self.db)
        .await
    }

    pub fn new(config: Config, db: SqlitePool) -> anyhow::Result<Self> {
        let google = match &config.google {
            Some(google) => Some(GoogleOidc::new(google, &config.base_url)?),
            None => None,
        };
        let microsoft = match &config.microsoft {
            Some(microsoft) => Some(MicrosoftOidc::new(microsoft, &config.base_url)?),
            None => None,
        };
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::limited(3))
            .user_agent(concat!("dashu/", env!("CARGO_PKG_VERSION")))
            .build()?;
        let portfolio = match &config.portfolio {
            Some(portfolio) => Some(Arc::new(portfolio::pilot::Pilot::new(portfolio)?)),
            None => None,
        };
        let memoire = match &config.memoire {
            Some(memoire) => Some(Arc::new(memoire::client::Memoire::new(memoire)?)),
            None => None,
        };
        let courrier = Arc::new(courrier::Courrier::new(config.smtp.as_ref())?);
        if config.signalement {
            mots::activer();
        }
        Ok(Self {
            portfolio,
            memoire,
            courrier,
            db,
            config: Arc::new(config),
            http,
            google,
            microsoft,
            uploads_busy: Default::default(),
            empreintes: Default::default(),
            copies: Arc::default(),
            live: Arc::default(),
            messages: Arc::default(),
            tableaux: Arc::default(),
            google_push: Arc::default(),
            installed: Arc::default(),
            setup_code: setup::new_code().into(),
            restart: Arc::default(),
            exports: Arc::default(),
            envoi_annonce: Arc::default(),
            demarre_le: time::now(),
            paiement: Arc::default(),
            devices_seen: Arc::default(),
            connexions: Arc::default(),
            oublis: Arc::default(),
            debit_api: Arc::new(api::debit()),
            debit_recherche: Arc::new(commands::recherche::debit()),
            debit_flux: Arc::new(calendar::ajout::debit()),
            debit_resume: Arc::new(reunion::debit()),
            porte: Arc::default(),
            push: Arc::new(push::Push::new()?),
        })
    }
}

/// Construit l'application complète : routes et middlewares.
pub fn build_router(state: AppState) -> Router {
    // --- Sessions : cookie signé, contenu stocké dans SQLite -------------
    let https = state.config.is_https();
    let sessions = SessionManagerLayer::new(db::Sessions::new(&state.db))
        // Le préfixe __Host- oblige le navigateur à n'accepter le cookie
        // qu'en HTTPS, pour ce seul domaine.
        .with_name(if https { "__Host-dashu" } else { "dashu" })
        .with_secure(https)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_expiry(Expiry::OnInactivity(
            tower_sessions::cookie::time::Duration::days(auth::session::LOGGED_IN_DAYS),
        ))
        .with_signed(Key::from(state.config.session_secret.as_bytes()));

    // --- Anti-bruteforce : les formulaires sensibles, `/login` à part ------
    let limiter_config = Arc::new(
        GovernorConfigBuilder::default()
            .period(Duration::from_secs(auth::ratelimit::REFILL_SECONDS))
            .burst_size(auth::ratelimit::BURST)
            .key_extractor(auth::ratelimit::ClientIp)
            .finish()
            .expect("configuration du limiteur valide"),
    );
    // Oublie régulièrement les adresses IP qui ne se sont plus présentées.
    let limiter = limiter_config.limiter().clone();
    let connexions = state.connexions.clone();
    let oublis = state.oublis.clone();
    let debit_api = state.debit_api.clone();
    let debit_recherche = state.debit_recherche.clone();
    let debit_flux = state.debit_flux.clone();
    let debit_resume = state.debit_resume.clone();
    let messages = state.messages.clone();
    let porte = state.porte.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(300));
        loop {
            tick.tick().await;
            limiter.retain_recent();
            connexions.retain_recent();
            oublis.retain_recent();
            debit_api.retain_recent();
            debit_recherche.retain_recent();
            debit_flux.retain_recent();
            debit_resume.retain_recent();
            messages.debit.retain_recent();
            messages.mentions.retain_recent();
            porte.retain_recent();
        }
    });
    let login_limit = || {
        GovernorLayer::new(limiter_config.clone()).error_handler(auth::ratelimit::too_many_requests)
    };
    // Liens de partage (pages publiques) : leur propre compteur, plus large
    // (20 d'un coup, puis un toutes les 3 s) ; sans quoi ouvrir un lien
    // entamerait les tentatives de connexion.
    let share_config = Arc::new(
        GovernorConfigBuilder::default()
            .period(Duration::from_secs(3))
            .burst_size(20)
            .key_extractor(auth::ratelimit::ClientIp)
            .finish()
            .expect("configuration du limiteur valide"),
    );
    let share_limiter = share_config.limiter().clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(300));
        loop {
            tick.tick().await;
            share_limiter.retain_recent();
        }
    });
    let share_limit =
        || GovernorLayer::new(share_config.clone()).error_handler(files::share::too_many_requests);
    // Lien d'inscription d'une école, liens à usage unique reçus par courriel
    // (impossibles à deviner) et allers-retours chez Google et Microsoft :
    // aucun mot de passe essayé, et tout un campus passe par la même
    // adresse IP publique, donc un compteur très large (100 d'un coup, puis
    // 2 par seconde). Le vrai frein est en base : plafonds par adresse, par
    // lien et global (voir `rejoindre`).
    let rejoindre_config = Arc::new(
        GovernorConfigBuilder::default()
            .period(Duration::from_millis(500))
            .burst_size(100)
            .key_extractor(auth::ratelimit::ClientIp)
            .finish()
            .expect("configuration du limiteur valide"),
    );
    let rejoindre_limiter = rejoindre_config.limiter().clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(300));
        loop {
            tick.tick().await;
            rejoindre_limiter.retain_recent();
        }
    });
    let rejoindre_limit = || {
        GovernorLayer::new(rejoindre_config.clone()).error_handler(files::share::too_many_requests)
    };
    // Validation des mises à jour : 10 requêtes par minute et par adresse IP
    // (dix d'abord, une de plus toutes les 6 s), pour les deux routes ensemble.
    let validation_config = Arc::new(
        GovernorConfigBuilder::default()
            .period(Duration::from_secs(6))
            .burst_size(10)
            .key_extractor(auth::ratelimit::ClientIp)
            .finish()
            .expect("configuration du limiteur valide"),
    );
    let validation_limiter = validation_config.limiter().clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(300));
        loop {
            tick.tick().await;
            validation_limiter.retain_recent();
        }
    });

    // --- Routes qui passent par la session et la protection CSRF ----------
    let app = Router::new()
        // Premier lancement, tant qu'aucun compte n'existe
        .route("/setup", get(setup::page).post(setup::finish))
        .route("/setup/code", post(setup::check_code).layer(login_limit()))
        // Authentification
        .route("/login", get(auth::login_page).post(auth::login))
        .route(
            "/auth/google",
            get(auth::google::start)
                .post(auth::google::start)
                .layer(rejoindre_limit()),
        )
        .route(
            "/auth/google/callback",
            get(auth::google::callback).layer(rejoindre_limit()),
        )
        .route(
            "/auth/microsoft",
            post(auth::microsoft::depart_connexion).layer(rejoindre_limit()),
        )
        .route(
            "/auth/microsoft/callback",
            get(auth::microsoft::retour).layer(rejoindre_limit()),
        )
        .route(
            "/auth/microsoft/creer",
            get(auth::microsoft::creer_page)
                .post(auth::microsoft::creer)
                .layer(rejoindre_limit()),
        )
        .route(
            "/auth/microsoft/consentement",
            get(auth::microsoft::consentement),
        )
        .route(
            "/rejoindre/{jeton}/microsoft",
            post(auth::microsoft::depart_rejoindre).layer(rejoindre_limit()),
        )
        .route("/logout", post(auth::logout))
        // Inscription par le lien d'une école
        .route(
            "/rejoindre/{jeton}",
            get(rejoindre::formulaire)
                .post(rejoindre::demander)
                .layer(rejoindre_limit()),
        )
        .route(
            "/inscription/confirmer",
            get(rejoindre::confirmer_page)
                .post(rejoindre::confirmer)
                .layer(rejoindre_limit()),
        )
        // Inscription par une invitation (voir `parrainage`)
        .route(
            "/invitation/confirmer",
            get(parrainage::confirmer_page)
                .merge(post(parrainage::confirmer).layer(rejoindre_limit())),
        )
        .route(
            "/invitation/google",
            post(parrainage::google).layer(rejoindre_limit()),
        )
        // Mot de passe oublié : un lien à usage unique par courriel
        .route(
            "/mot-de-passe-oublie",
            get(reinit::demande_page).post(reinit::demander),
        )
        .route(
            "/mot-de-passe/nouveau",
            get(reinit::nouveau_page).merge(post(reinit::nouveau).layer(rejoindre_limit())),
        )
        // L'app iPhone : la page qui l'autorise, et son éditeur de notes
        .route(
            "/app/connexion",
            get(appli::connexion::ouvrir).post(appli::connexion::accorder),
        )
        .route("/app/notes/{id}", get(appli::editeur::ouvrir))
        .route(
            "/app/tableaux/{id}",
            get(appli::editeur::ouvrir_tableau).fallback(web::error::not_found),
        )
        // Page « Autoriser Claude » (OAuth), avec la session du site
        .merge(oauth::routes_with_session())
        // Espaces
        .route("/space", post(spaces::switch))
        // Dashboard et ses widgets
        .route("/", get(dashboard::page))
        .route("/widgets/aujourdhui", get(dashboard::jour::page))
        .route(
            "/widgets/aujourdhui/note",
            post(dashboard::jour::moment::ouvrir_note),
        )
        .route(
            "/widgets/changements/{id}/vu",
            post(calendar::changements::marquer_vu),
        )
        .route("/widgets/courses", get(dashboard::courses))
        .route("/widgets/tasks", get(dashboard::tasks))
        .route("/widgets/tasks-overview", get(dashboard::tasks_overview))
        .route("/widgets/notes", get(dashboard::recent_notes))
        .route("/widgets/files", get(dashboard::recent_files))
        .route("/widgets/shares", get(dashboard::shares))
        .route(
            "/widgets/quick-note",
            get(dashboard::quick_note).post(dashboard::add_quick_note),
        )
        .route("/widgets/calendar", get(dashboard::calendar_widget))
        .route("/widgets/month", get(dashboard::month_widget))
        .route("/widgets/conversions", get(dashboard::conversions))
        .route("/widgets/settings", get(dashboard::quick_settings))
        .route("/widgets/portfolio", get(portfolio::widget))
        .route("/dashboard/grid", get(dashboard::grid))
        .route("/dashboard/layout", post(dashboard::save_layout))
        .route("/tasks", get(tasks::board).post(dashboard::add_task))
        .route("/tasks/quick", post(tasks::quick_add))
        .route("/tasks/{id}/toggle", post(dashboard::toggle_task))
        .route("/tasks/{id}/move", post(dashboard::move_task))
        .route("/tasks/{id}/status", post(tasks::move_to))
        .route("/tasks/{id}/delete", post(tasks::delete))
        .route("/tasks/{id}/items", post(tasks::add_item))
        .route("/tasks/{id}/items/{item}/toggle", post(tasks::toggle_item))
        .route("/tasks/{id}/items/{item}/delete", post(tasks::delete_item))
        .route(
            "/tasks/{id}",
            get(tasks::detail)
                .post(tasks::save)
                .delete(dashboard::delete_task),
        )
        // Notes
        .route("/notes", get(notes::list).post(notes::create))
        .route("/notes/new", get(notes::new_page))
        .route(
            "/notes/modeles",
            get(notes::modeles::page).post(notes::modeles::save),
        )
        .route("/notes/modeles/supprimer", post(notes::modeles::delete))
        .route("/notes/modeles/utiliser", post(notes::modeles::create))
        .route("/notes/{id}", get(notes::edit_page).post(notes::save))
        .route("/notes/{id}/live", get(notes::live::socket))
        .route("/notes/{id}/pin", post(notes::toggle_pin))
        .route("/notes/{id}/move", post(notes::move_to_space))
        .route("/notes/{id}/folder", post(notes::set_folder))
        .route("/notes/{id}/fermer", post(notes::fermer))
        .route("/notes/{id}/delete", post(notes::delete))
        .route("/notes/{id}/lecture-seule", post(verrou::note))
        .route("/notes/{id}/copier", post(notes::copier))
        .route(
            "/notes/{id}/tache",
            post(dashboard::jour::moment::tache_de_note),
        )
        .route("/notes/{id}/download.md", get(notes::export::markdown))
        .route("/notes/{id}/download.pdf", get(notes::export::pdf))
        .route("/notes/{id}/download.docx", get(notes::export::docx))
        .route("/notes/{id}/historique", get(notes::historique::liste))
        .route(
            "/notes/{id}/historique/{version}",
            get(notes::historique::voir).post(notes::historique::remettre),
        )
        .route("/notes/{id}/tags", post(notes::add_tag))
        .route("/notes/{id}/tags/{tag_id}", delete(notes::remove_tag))
        // Fichiers (un envoi lit le corps en continu, sans la limite de 2 Mo)
        .route("/files", get(files::list))
        .route("/files/uploads", post(files::start_upload))
        .route("/files/uploads/{id}", put(files::upload_chunk))
        .route("/files/memes-noms", post(files::arrivee::memes_noms))
        .route("/files/{id}", get(files::view))
        .route("/files/{id}/download", get(files::download))
        .route("/files/{id}/raw", get(files::raw))
        .route("/files/thumbs", get(files::thumbs))
        .route("/files/{id}/thumb", get(files::thumb))
        .route("/files/{id}/preview", get(files::preview))
        .route("/files/{id}/delete", post(files::delete))
        .route("/files/{id}/lecture-seule", post(verrou::fichier))
        .route("/files/{id}/copier", post(files::copier))
        .route("/files/{id}/note", post(files::to_note))
        .route("/files/{id}/move", post(files::move_to_space))
        .route("/files/{id}/keep", post(files::keep))
        .route("/files/{id}/rename", post(files::rename))
        .route(
            "/files/{id}/share",
            get(files::share::bloc).post(files::share::create),
        )
        .route(
            "/files/{id}/share/{link}/revoke",
            post(files::share::revoke),
        )
        .route("/files/{id}/tags", post(files::tags::add))
        .route("/files/{id}/tags/{tag_id}", delete(files::tags::remove))
        .route("/folders", post(folders::create))
        .route("/folders/{id}/rename", post(folders::rename))
        .route("/folders/{id}/delete", post(folders::delete))
        .route("/folders/{id}/move", post(folders::move_folder))
        .route("/destinations", get(folders::picker))
        // Outils : compression et conversions (le travail est fait par
        // dashu-worker), onglet Outils, suivi dans la barre latérale
        .route("/files/{id}/compress", post(tools::compress))
        .route("/files/{id}/convert", post(tools::convert))
        .route("/files/jobs", get(tools::jobs_fragment))
        .route("/files/jobs/{id}/replace", post(tools::replace_original))
        .route("/jobs/indicator", get(tools::indicator))
        .route("/tools", get(tools::page))
        // Onglet « Plus » du téléphone (remplace le tiroir de la barre latérale)
        .route("/plus", get(plus::page))
        // Téléchargeur de liens : réservé à DOWNLOADER_EMAIL (404 sinon)
        .route("/tools/download", post(tools::telechargeur::start))
        // Journal d'alternance : module que le compte allume (Réglages ›
        // Modules) ; coupé, le middleware répond 404 avant ces routes. Les
        // adresses fixes l'emportent sur `{jour}`.
        .route(
            "/journal",
            get(journal::home).fallback(web::error::not_found),
        )
        .route(
            "/journal/semaine",
            get(journal::week).fallback(web::error::not_found),
        )
        .route(
            "/journal/export.md",
            get(journal::export_md).fallback(web::error::not_found),
        )
        .route(
            "/journal/export.pdf",
            get(journal::export_pdf).fallback(web::error::not_found),
        )
        .route(
            "/journal/{jour}",
            get(journal::day)
                .post(journal::save)
                .fallback(web::error::not_found),
        )
        .route(
            "/journal/{jour}/supprimer",
            post(journal::delete).fallback(web::error::not_found),
        )
        // Candidatures : même moule que le Journal (le compte l'allume ; coupé,
        // le middleware répond 404 avant ces routes).
        .route(
            "/candidatures",
            get(candidatures::tableau)
                .post(candidatures::ajouter)
                .fallback(web::error::not_found),
        )
        .route(
            "/candidatures/{id}",
            get(candidatures::fiche)
                .post(candidatures::enregistrer)
                .fallback(web::error::not_found),
        )
        .route(
            "/candidatures/{id}/etape",
            post(candidatures::changer_etape).fallback(web::error::not_found),
        )
        .route(
            "/candidatures/{id}/supprimer",
            post(candidatures::supprimer).fallback(web::error::not_found),
        )
        .route(
            "/candidatures/{id}/relance",
            post(candidatures::relancer).fallback(web::error::not_found),
        )
        .route(
            "/candidatures/{id}/entretien",
            post(candidatures::creer_evenement).fallback(web::error::not_found),
        )
        .route(
            "/candidatures/{id}/fichiers",
            post(candidatures::joindre).fallback(web::error::not_found),
        )
        .route(
            "/candidatures/{id}/fichiers/{fichier}/retirer",
            post(candidatures::retirer).fallback(web::error::not_found),
        )
        // Minuteur de travail : même règle que le Journal (module que le compte
        // allume, 404 du middleware sinon). Les adresses fixes l'emportent sur
        // `{action}`.
        .route(
            "/minuteur",
            get(minuteur::home).fallback(web::error::not_found),
        )
        .route(
            "/minuteur/etat",
            get(minuteur::etat_json).fallback(web::error::not_found),
        )
        .route(
            "/minuteur/semaine",
            get(minuteur::semaine).fallback(web::error::not_found),
        )
        .route(
            "/minuteur/demarrer",
            post(minuteur::demarrer_form).fallback(web::error::not_found),
        )
        .route(
            "/minuteur/{action}",
            post(minuteur::action).fallback(web::error::not_found),
        )
        // Tableaux : même règle que Révisions, juste après.
        .route(
            "/tableaux",
            get(tableaux::pages::liste)
                .post(tableaux::pages::creer)
                .fallback(web::error::not_found),
        )
        .route(
            "/tableaux/{id}",
            get(tableaux::pages::tableau)
                .post(tableaux::pages::renommer)
                .fallback(web::error::not_found),
        )
        .route(
            "/tableaux/{id}/live",
            get(tableaux::live::socket).fallback(web::error::not_found),
        )
        .route(
            "/tableaux/{id}/export",
            get(tableaux::pages::exporter).fallback(web::error::not_found),
        )
        .route(
            "/tableaux/{id}/supprimer",
            post(tableaux::pages::supprimer).fallback(web::error::not_found),
        )
        // Révisions : module que le compte allume (Réglages › Modules) ; coupé,
        // le middleware répond 404 avant ces routes. Une autre méthode répond
        // 404 aussi. Les adresses fixes l'emportent sur `{id}`.
        .route(
            "/revisions",
            get(revisions::pages::home).fallback(web::error::not_found),
        )
        .route(
            "/revisions/seance",
            get(revisions::pages::seance_page).fallback(web::error::not_found),
        )
        .route(
            "/revisions/paquets",
            post(revisions::pages::creer_paquet).fallback(web::error::not_found),
        )
        .route(
            "/revisions/paquets/{id}",
            get(revisions::pages::paquet)
                .post(revisions::pages::renommer)
                .fallback(web::error::not_found),
        )
        .route(
            "/revisions/paquets/{id}/deplacer",
            post(revisions::pages::deplacer).fallback(web::error::not_found),
        )
        .route(
            "/revisions/paquets/{id}/supprimer",
            post(revisions::pages::supprimer).fallback(web::error::not_found),
        )
        .route(
            "/revisions/paquets/{id}/cartes",
            post(revisions::pages::ajouter_carte).fallback(web::error::not_found),
        )
        .route(
            "/revisions/paquets/{id}/importer",
            get(revisions::pages::importer_page)
                .post(revisions::pages::importer_envoi)
                .fallback(web::error::not_found),
        )
        .route(
            "/revisions/paquets/{id}/export.csv",
            get(revisions::pages::exporter).fallback(web::error::not_found),
        )
        .route(
            "/revisions/cartes/{id}",
            post(revisions::pages::modifier_carte).fallback(web::error::not_found),
        )
        .route(
            "/revisions/cartes/{id}/supprimer",
            post(revisions::pages::supprimer_carte).fallback(web::error::not_found),
        )
        .route(
            "/revisions/cartes/{id}/reponse",
            post(revisions::pages::repondre_page).fallback(web::error::not_found),
        )
        // 1Life : outil réservé, 404 pour tout compte non autorisé
        // Réunion : réservé et à l'essai, 404 sans autorisation (src/reunion.rs).
        .route(
            "/reunion",
            get(reunion::page).fallback(web::error::not_found),
        )
        .route(
            "/reunion/app/{nom}",
            get(reunion::app).fallback(web::error::not_found),
        )
        .route(
            "/reunion/moteur-1/{nom}",
            get(reunion::moteur).fallback(web::error::not_found),
        )
        .route(
            "/reunion/note",
            post(reunion::note).fallback(web::error::not_found),
        )
        .route(
            "/reunion/resume",
            post(reunion::resume).fallback(web::error::not_found),
        )
        .route("/1life", get(onelife::home).fallback(web::error::not_found))
        // 1Life › Clients : mêmes contrôles ; une autre méthode répond 404,
        // comme une adresse qui n'existe pas.
        .route(
            "/1life/clients",
            get(onelife::clients::list)
                .post(onelife::clients::create)
                .fallback(web::error::not_found),
        )
        .route(
            "/1life/clients/dossier",
            post(onelife::clients::choose).fallback(web::error::not_found),
        )
        .route(
            "/1life/clients/{id}",
            get(onelife::clients::show).fallback(web::error::not_found),
        )
        .route(
            "/1life/clients/{id}/infos",
            get(onelife::clients::infos)
                .post(onelife::clients::save_infos)
                .fallback(web::error::not_found),
        )
        .route(
            "/1life/clients/{id}/journees/new",
            get(onelife::clients::journees::new_page).fallback(web::error::not_found),
        )
        .route(
            "/1life/clients/{id}/journees",
            post(onelife::clients::journees::create).fallback(web::error::not_found),
        )
        .route(
            "/1life/clients/{id}/journees/{event}",
            get(onelife::clients::journees::edit_page)
                .post(onelife::clients::journees::update)
                .fallback(web::error::not_found),
        )
        .route(
            "/1life/clients/{id}/journees/{event}/delete",
            post(onelife::clients::journees::delete).fallback(web::error::not_found),
        )
        .route(
            "/1life/clients/{id}/identite",
            post(onelife::fields::save).fallback(web::error::not_found),
        )
        // 1Life › Réglages et Audit : mêmes contrôles.
        .route(
            "/1life/reglages",
            get(onelife::settings::page)
                .post(onelife::settings::save)
                .fallback(web::error::not_found),
        )
        .route(
            "/1life/reglages/modeles",
            post(onelife::settings::choose_folder).fallback(web::error::not_found),
        )
        .route(
            "/1life/audit",
            get(onelife::audit::list)
                .post(onelife::audit::create)
                .fallback(web::error::not_found),
        )
        .route(
            "/1life/audit/nouveau",
            get(onelife::audit::new_page).fallback(web::error::not_found),
        )
        .route(
            "/1life/audit/modeles",
            get(onelife::audit::help).fallback(web::error::not_found),
        )
        .route(
            "/1life/audit/{id}",
            get(onelife::audit::show).fallback(web::error::not_found),
        )
        .route(
            "/1life/audit/{id}/generer",
            post(onelife::audit::generate).fallback(web::error::not_found),
        )
        .route(
            "/1life/audit/{id}/generation",
            get(onelife::audit::status).fallback(web::error::not_found),
        )
        .route(
            "/1life/audit/{id}/points/{point}",
            post(onelife::audit::toggle_point).fallback(web::error::not_found),
        )
        .route(
            "/1life/audit/{id}/word",
            get(onelife::audit::word).fallback(web::error::not_found),
        )
        .route(
            "/1life/{module}",
            get(onelife::module).fallback(web::error::not_found),
        )
        // Mémoire de Claude : outil réservé en lecture seule, 404 pour tout
        // compte non autorisé ou si le service n'est pas réglé. Que des GET
        // (sauf /memoire/supprimer) : toute autre méthode répond 404, comme une
        // adresse inconnue.
        .route(
            "/memoire",
            get(memoire::pages::list).fallback(web::error::not_found),
        )
        .route(
            "/memoire/n/{slug}",
            get(memoire::pages::note).fallback(web::error::not_found),
        )
        .route(
            "/memoire/graphe",
            get(memoire::pages::graph).fallback(web::error::not_found),
        )
        .route(
            "/memoire/graphe.json",
            get(memoire::pages::graph_json).fallback(web::error::not_found),
        )
        .route(
            "/memoire/historique",
            get(memoire::pages::historique).fallback(web::error::not_found),
        )
        .route(
            "/memoire/runs",
            get(memoire::pages::runs).fallback(web::error::not_found),
        )
        .route(
            "/memoire/runs/{jour}/{nom}",
            get(memoire::pages::run).fallback(web::error::not_found),
        )
        .route(
            "/memoire/runs/{jour}/{nom}/fichiers/{fichier}",
            get(memoire::pages::run_file).fallback(web::error::not_found),
        )
        .route(
            "/memoire/quota",
            get(memoire::pages::quota).fallback(web::error::not_found),
        )
        .route(
            "/memoire/equipe",
            get(memoire::pages::equipe).fallback(web::error::not_found),
        )
        // « Supprimer ma mémoire » : comptes non administrateurs seulement.
        .route(
            "/memoire/supprimer",
            post(memoire::pages::supprimer).fallback(web::error::not_found),
        )
        .route(
            "/memoire/vault.zip",
            get(memoire::pages::vault_zip).fallback(web::error::not_found),
        )
        // Module Portfolio : administrateur seulement, 404 sinon
        .route(portfolio::PAGE, get(portfolio::page))
        .route("/portfolio/collecte", post(portfolio::collect))
        .route(
            "/portfolio/actualites/retirer",
            post(portfolio::remove_news),
        )
        .route("/portfolio/brouillon", post(portfolio::prepare))
        .route("/portfolio/brouillon/modifier", post(portfolio::edit))
        .route(
            "/portfolio/brouillon/publier",
            get(portfolio::publish_page).post(portfolio::publish),
        )
        .route("/portfolio/brouillon/abandonner", post(portfolio::abandon))
        // Agenda
        .route("/calendar", get(calendar::page))
        .route("/calendar/refresh", post(calendar::refresh))
        // La page d'un moment de l'agenda : sa note, ses tâches, son sujet.
        .route("/moment", get(dashboard::jour::moment::page))
        .route("/moment/tache", post(dashboard::jour::moment::tache))
        .route("/moment/coche", post(dashboard::jour::moment::coche))
        .route("/moment/sujet", post(dashboard::jour::moment::sujet))
        // Coller le lien de son emploi du temps, puis son nom et son espace.
        .route(
            "/calendar/ajouter",
            get(calendar::ajout::page).post(calendar::ajout::envoyer),
        )
        .route(
            "/calendar/sources/{id}",
            get(calendar::ajout::source).post(calendar::ajout::modifier),
        )
        // Le partager avec un espace, puis l'en retirer.
        .route(
            "/calendar/sources/{id}/partager",
            post(calendar::groupe::partager),
        )
        .route(
            "/calendar/sources/{id}/retirer",
            post(calendar::groupe::retirer),
        )
        // Événements créés dans dashu, copiés dans Google Agenda si relié.
        .route("/calendar/events/new", get(calendar::events::new_page))
        .route(
            "/calendar/events",
            // Recharger la page après une erreur du formulaire : un formulaire neuf, pas une erreur 405.
            get(|| async { web::see_other("/calendar/events/new") }).post(calendar::events::create),
        )
        .route(
            "/calendar/events/{id}",
            get(calendar::events::edit_page).post(calendar::events::update),
        )
        .route("/calendar/events/{id}/prive", post(calendar::events::prive))
        .route(
            "/calendar/events/{id}/delete",
            post(calendar::events::delete),
        )
        .route(
            "/settings/google-calendar/connect",
            get(calendar::google::connect),
        )
        .route(
            "/settings/google-calendar/disconnect",
            post(calendar::google::disconnect),
        )
        // Barre de commandes « / »
        .route("/cmd", post(commands::run))
        .route("/cmd/catalogue", get(commands::catalogue))
        .route("/cmd/suggest", get(commands::suggest))
        .route("/cmd/recherche", get(commands::recherche::page))
        // Réglages
        .route("/settings", get(settings::page))
        // Un menu de Réglages (compte, apparence, espaces…) ; les adresses
        // fixes de /settings/… (trash, spaces…) passent avant.
        .route("/settings/{menu}", get(settings::menu_page))
        .route("/settings/modules/{id}", post(settings::modules::set))
        .route("/settings/theme", post(settings::set_theme))
        .route("/settings/palette", post(settings::palette::set_palette))
        .route("/settings/profile", post(settings::profile::save_profile))
        .route(
            "/settings/profil/nom",
            post(settings::profile::save_username),
        )
        .route(
            "/settings/profil/trouvable",
            post(settings::profile::save_findable),
        )
        .route(
            "/settings/profil/couleur",
            post(settings::profile::save_couleur),
        )
        .route("/settings/avatar", post(settings::profile::upload_avatar))
        .route(
            "/settings/avatar/delete",
            post(settings::profile::delete_avatar),
        )
        .route("/profile/avatar", get(settings::profile::avatar))
        .route("/settings/size", post(settings::profile::set_size))
        .route("/settings/display", post(settings::display::save))
        .route(
            "/settings/display/animations",
            post(settings::display::animations),
        )
        .route(
            "/settings/display/origine",
            post(settings::display::origine),
        )
        .route("/settings/agenda/affichage", post(settings::agenda::save))
        .route(
            "/settings/donnees/corbeille",
            post(settings::donnees::save_trash),
        )
        .route("/settings/donnees/export.zip", get(export::download))
        // Suppression de compte : sur le site seulement (jamais l'API ni MCP).
        // Les POST redemandent le mot de passe : même limiteur que la connexion.
        .route(
            "/settings/donnees/supprimer",
            get(settings::suppression::own_page)
                .merge(post(settings::suppression::own_delete).layer(login_limit())),
        )
        .route(
            "/settings/instance/comptes/{id}/supprimer",
            get(settings::suppression::admin_page)
                .merge(post(settings::suppression::admin_delete).layer(login_limit())),
        )
        .route(
            "/settings/sessions/{id}/revoke",
            post(settings::appareils::revoke),
        )
        .route(
            "/settings/sessions/app/{id}/revoke",
            post(settings::appareils::revoke_app),
        )
        .route(
            "/settings/sessions/revoke-others",
            post(settings::appareils::revoke_others),
        )
        .route("/settings/notifications/abonnement", post(push::subscribe))
        .route(
            "/settings/notifications/desabonnement",
            post(push::unsubscribe),
        )
        .route("/settings/notifications/essai", post(push::test))
        .route(
            "/settings/notifications/rappels",
            post(push::save_reminders),
        )
        .route("/settings/notifications/cours", post(push::save_courses))
        .route("/settings/notifications/{id}/delete", post(push::remove))
        // Le service worker des notifications, à la racine (tout le site).
        .route("/sw.js", get(push::service_worker))
        .route("/settings/sidebar", post(settings::profile::set_sidebar))
        .route("/settings/rail", post(settings::profile::set_rail))
        .route("/visite", post(settings::profile::visite_vue))
        .route("/retour", post(settings::appareils::retour))
        .route("/profil/premiere", post(profil::premiere))
        .route("/ecole", get(ecole::page))
        .route("/inviter", get(parrainage::page).post(parrainage::inviter))
        .route("/mon-ecole", get(annuaire::page))
        .route("/mon-ecole/liste", get(annuaire::fragment))
        .route("/mon-ecole/photo/{id}", get(annuaire::photo))
        .route("/mon-ecole/inviter", post(annuaire::inviter))
        .route("/spaces/{id}", get(messagerie::espace))
        .route("/messages", get(messagerie::page))
        .route("/messages/{id}", get(messagerie::page_ouverte))
        .route("/messages/accord", post(messagerie::accord::accepter_envoi))
        .route("/messages/retrait", post(messagerie::accord::retirer_envoi))
        .route("/messages/ecrire/{user}", post(messagerie::ecrire_a))
        .route(
            "/messages/acces/files/{id}",
            get(messagerie::partage::page_fichier),
        )
        .route(
            "/messages/acces/files/{id}/image",
            get(messagerie::partage::image),
        )
        .route(
            "/messages/acces/files/{id}/raw",
            get(messagerie::partage::original),
        )
        .route(
            "/messages/acces/files/{id}/download",
            get(messagerie::partage::telecharger),
        )
        .route(
            "/messages/acces/files/{id}/messages",
            get(messagerie::partage::compter_fichier),
        )
        .route(
            "/messages/acces/files/{id}/retirer",
            post(messagerie::partage::retirer_fichier),
        )
        .route(
            "/messages/acces/notes/{id}",
            get(messagerie::partage::page_note),
        )
        .route(
            "/messages/acces/notes/{id}/messages",
            get(messagerie::partage::compter_note),
        )
        .route(
            "/messages/acces/notes/{id}/retirer",
            post(messagerie::partage::retirer_note),
        )
        // Hors de `routes()` : la lecture seule permet ce retrait par son chemin
        // entier (`essai::ecriture_permise`), qu'un `nest` raccourcit.
        .route(
            "/messages/api/messages/{id}/access/remove",
            post(messagerie::partage::retirer),
        )
        .nest("/messages/api", messagerie::routes())
        .merge(signalements::routes(state.config.signalement))
        // L'usage de Survol en nombres, pour l'administrateur.
        .route("/administration", get(administration::page))
        // Annonces à tous les comptes, et leur page d'administration.
        .route(annonces::PAGE, get(annonces::page).post(annonces::lue))
        .route(
            "/settings/instance/annonces",
            get(annonces::admin_page).post(annonces::publier),
        )
        .route(
            "/settings/instance/annonces/{id}/envoyer",
            post(annonces::envoyer),
        )
        .route(
            "/settings/profil/messages-demandes",
            post(messagerie::demandes::enregistrer),
        )
        .route(
            "/settings/profil/messages-lus",
            post(messagerie::enregistrer_lus),
        )
        .route(
            "/settings/profil/annuaire-photo",
            post(annuaire::enregistrer_photo),
        )
        .route("/profil/photo/retirer", post(profil::retirer_photo))
        .route(
            "/settings/password",
            post(settings::set_password).layer(login_limit()),
        )
        .route("/settings/reconnexion", post(auth::reconnecter))
        // Réglages › Instance, pour l'administrateur
        .route(
            "/settings/instance/address",
            post(settings::instance::set_address),
        )
        .route(
            "/settings/instance/google",
            post(settings::instance::set_google),
        )
        .route(
            "/settings/instance/google/remove",
            post(settings::instance::remove_google),
        )
        .route(
            "/settings/instance/portfolio",
            post(settings::instance::set_portfolio),
        )
        .route(
            "/settings/instance/portfolio/remove",
            post(settings::instance::remove_portfolio),
        )
        .route(
            "/settings/instance/emails",
            post(settings::instance::add_email),
        )
        .route(
            "/settings/instance/emails/remove",
            post(settings::instance::remove_email),
        )
        .route(
            "/settings/instance/exemple-invitation",
            post(settings::instance::exemple_invitation),
        )
        .route("/settings/tabs", post(settings::set_tabs))
        // Abonnement (src/abonnement.rs) : vers Stripe Checkout et le portail.
        .route("/settings/abonnement/payer", post(abonnement::payer))
        .route("/settings/abonnement/gerer", post(abonnement::gerer))
        .route(
            "/settings/abonnement/retracter",
            post(abonnement::retracter),
        )
        .route("/settings/google/unlink", post(settings::unlink_google))
        .route(
            "/settings/microsoft/lier",
            post(auth::microsoft::depart_liaison),
        )
        .route("/microsoft/lier", get(auth::microsoft::liaison_page))
        // Connexions : jetons d'accès du compte
        .route("/settings/tokens", post(settings::connexions::create))
        .route(
            "/settings/tokens/revoke-all",
            post(settings::connexions::revoke_all),
        )
        .route(
            "/settings/tokens/{id}/revoke",
            post(settings::connexions::revoke),
        )
        .route(
            "/settings/grants/{id}/revoke",
            post(settings::connexions::revoke_grant),
        )
        .route("/settings/spaces", post(spaces::create))
        .route("/settings/spaces/{id}", post(spaces::update))
        .route("/settings/spaces/{id}/couleur", post(spaces::update_color))
        .route("/settings/spaces/{id}/archive", post(spaces::archive))
        // Outils affichés dans un espace (registre : src/registry.rs)
        .route(
            "/settings/spaces/{id}/tools/{tool}",
            post(settings::space_tools::set),
        )
        .route("/settings/spaces/{id}/restore", post(spaces::restore))
        .route("/settings/moment", post(settings::set_moment))
        .route("/settings/spaces/{id}/members", get(spaces::members_page))
        .route("/settings/spaces/{id}/invitations", post(spaces::invite))
        .route("/settings/spaces/{id}/chercher", get(spaces::search))
        .route(
            "/settings/spaces/{id}/invitations/{inv}/cancel",
            post(spaces::cancel_invitation),
        )
        .route(
            "/settings/spaces/{id}/members/{user}/remove",
            post(spaces::remove),
        )
        .route("/settings/spaces/{id}/leave", post(spaces::leave))
        .route(
            "/settings/invitations/{inv}/accept",
            post(spaces::accept_invitation),
        )
        .route(
            "/settings/invitations/{inv}/decline",
            post(spaces::decline_invitation),
        )
        .route(
            "/settings/spaces/{id}/delete",
            get(spaces::delete_page).post(spaces::delete),
        )
        // Corbeille
        .route("/settings/trash", get(trash::page::old_address))
        .route("/settings/trash/empty", post(trash::page::empty))
        .route(
            "/settings/trash/{kind}/{id}/restore",
            post(trash::page::restore),
        )
        .route(
            "/settings/trash/{kind}/{id}/erase",
            post(trash::page::erase),
        )
        .route(
            "/settings/calendars/{id}/delete",
            post(settings::delete_calendar),
        )
        // Guide de style
        .route("/styleguide", get(web::styleguide::page))
        .route(
            "/session",
            get(auth::session_ouverte).post(auth::partage::geste),
        )
        .fallback(web::error::not_found)
        .layer(from_fn(web::csrf::protect))
        .layer(from_fn_with_state(state.clone(), auth::partage::tenir))
        .layer(sessions)
        .layer(from_fn(auth::partage::cookie_de_session))
        .layer(DefaultBodyLimit::max(2 * 1024 * 1024));

    // --- Routes sans session, puis middlewares communs --------------------
    // L'ordre des `.layer` se lit de bas en haut : la dernière ajoutée est la
    // première traversée par la requête.
    // L'API JSON est ajoutée après la couche des pages d'erreur : ses erreurs
    // restent en JSON, au lieu d'être transformées en pages HTML.
    let router = Router::new()
        .route("/health", get(health))
        .route("/confidentialite", get(web::privacy))
        .route("/cgu", get(web::cgu))
        .route("/mentions-legales", get(web::mentions_legales))
        .route("/aide", get(web::help))
        // Liens de partage : publics, sans session ni connexion.
        .route("/s/{token}", get(files::share::page).layer(share_limit()))
        .route(
            "/s/{token}/fichier",
            get(files::share::download).layer(share_limit()),
        )
        .route("/static/{*path}", get(assets::serve))
        .merge(app)
        .layer(from_fn(web::error::error_pages))
        .merge(api::router(state.config.signalement))
        // L'app iPhone : ses jetons, et ses routes sous `/api/app/v1`.
        .merge(appli::router(&state))
        // Validation des mises à jour : deux routes publiques (sans session
        // ni CSRF), leurs erreurs restent du texte lisible par la page.
        .merge(
            validation::routes::router().layer(
                GovernorLayer::new(validation_config)
                    .error_handler(validation::routes::too_many_requests),
            ),
        )
        // Webhook de Stripe : sans session ni CSRF (seule exemption), la
        // signature en tient lieu ; 404 quand le paiement est éteint.
        .route(
            "/stripe/webhook",
            post(abonnement::webhook).layer(DefaultBodyLimit::max(512 * 1024)),
        )
        // Connecteur Claude (MCP) : comme l'API, sans session ni CSRF.
        .merge(mcp::router())
        // OAuth : découverte, enregistrement, jetons (sans session ni cookie).
        .merge(oauth::router())
        // Sans compte, tout mène au premier lancement.
        .layer(from_fn_with_state(state.clone(), setup::guard))
        .layer(from_fn_with_state(
            state.clone(),
            web::headers::security_headers,
        ))
        .layer(from_fn(web::headers::etag))
        // gzip niveau 4, sans brotli : à 200 requêtes simultanées, chaque
        // encodeur brotli gardait environ 0,75 Mo, soit 150 Mo de mémoire en
        // plus et 25 % de processeur par requête (mesuré), pour des pages
        // 0 à 12 % plus petites seulement.
        .layer(
            CompressionLayer::new()
                .quality(CompressionLevel::Precise(4))
                .compress_when(
                    DefaultPredicate::new()
                        .and(NotForContentType::const_new("font/"))
                        .and(not_a_download),
                ),
        )
        // La route en modèle (`/notes/{id}`), jamais l'adresse réelle : un slug,
        // un nom de fichier ou un `?t=` porteraient une donnée dans les journaux.
        .layer(TraceLayer::new_for_http().make_span_with(|req: &Request| {
            let route = req
                .extensions()
                .get::<MatchedPath>()
                .map(MatchedPath::as_str);
            tracing::info_span!("http", method = %req.method(), route)
        }))
        .with_state(state);

    // L'espace dans l'adresse (`/e/<slug>/…`) : le préfixe doit être retiré
    // avant le routage, donc autour du routeur entier (une couche de
    // `Router::layer` ne s'applique qu'après le choix de la route).
    Router::new().fallback_service(from_fn(spaces::url::rewrite).layer(router))
}

/// Un fichier téléchargé n'est pas recompressé : souvent déjà compressé
/// (photo, vidéo, PDF), il coûterait du processeur pour rien sur un vieux
/// serveur, et garderait sa taille annoncée (`Content-Length`).
fn not_a_download(_: StatusCode, _: Version, headers: &HeaderMap, _: &Extensions) -> bool {
    !headers.contains_key(header::CONTENT_DISPOSITION)
}

/// `GET /health` : pour la supervision, sans authentification.
async fn health() -> &'static str {
    "ok"
}
