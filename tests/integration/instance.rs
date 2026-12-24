//! Réglages › Instance (SPEC, « Installation simple », étape 5) : adresse,
//! Google et adresses autorisées, pour l'administrateur seulement ; une
//! valeur de l'environnement reste verrouillée.

use crate::common::{ALICE, API_TOKEN, BOB, PASSWORD, TestApp};
use axum::http::StatusCode;
use dashu::config::Env;
use dashu::instance;

async fn stored(app: &TestApp, key: &str) -> Option<String> {
    sqlx::query_scalar::<_, String>("SELECT value FROM instance_settings WHERE key = ?")
        .bind(key)
        .fetch_optional(&app.state.db)
        .await
        .unwrap()
}

async fn allowed(app: &TestApp) -> Vec<String> {
    sqlx::query_scalar::<_, String>("SELECT email FROM allowed_emails ORDER BY email")
        .fetch_all(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn seul_l_administrateur_voit_et_change_l_instance() {
    let app = TestApp::by_wizard().await;

    let mut alice = app.client();
    alice.login(ALICE, PASSWORD).await;
    let page = alice.get("/settings").await;
    assert!(
        page.body.contains("href=\"/settings/instance\""),
        "Alice est l'administratrice : le menu Instance"
    );
    let page = alice.get("/settings/instance").await;
    assert!(page.body.contains("id=\"instance\""));

    let mut bob = app.client();
    bob.login(BOB, PASSWORD).await;
    let page = bob.get("/settings").await;
    assert!(!page.body.contains("href=\"/settings/instance\""));
    assert!(!page.body.contains("id=\"instance\""));
    assert_eq!(
        bob.get("/settings/instance").await.status,
        StatusCode::NOT_FOUND
    );
    for (path, form) in [
        (
            "/settings/instance/address",
            vec![("base_url", "https://pirate.example")],
        ),
        (
            "/settings/instance/google",
            vec![("client_id", "x"), ("client_secret", "y")],
        ),
        ("/settings/instance/google/remove", vec![]),
        (
            "/settings/instance/emails",
            vec![("email", "intrus@example.test")],
        ),
        ("/settings/instance/emails/remove", vec![("email", ALICE)]),
    ] {
        let r = bob.post(path, &form).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{path}");
    }
    assert_eq!(stored(&app, "base_url").await, None);
    assert_eq!(
        allowed(&app).await,
        vec![ALICE.to_string(), BOB.to_string()]
    );
    assert!(!app.state.restart.asked());
}

#[tokio::test]
async fn adresse_google_et_adresses_se_changent_puis_dashu_se_relance() {
    let app = TestApp::by_wizard().await;
    let mut alice = app.client();
    alice.login(ALICE, PASSWORD).await;
    alice.get("/settings/instance").await;

    // L'adresse.
    let r = alice
        .post(
            "/settings/instance/address",
            &[("base_url", "https://dashu.exemple.fr/")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(r.location(), "/settings/instance");
    assert_eq!(
        stored(&app, "base_url").await.as_deref(),
        Some("https://dashu.exemple.fr")
    );
    assert!(app.state.restart.asked(), "un changement relance dashu");
    let page = alice.get("/settings/instance").await;
    assert!(
        page.body.contains("redémarre"),
        "message après l'enregistrement"
    );
    assert!(
        page.body
            .contains("https://dashu.exemple.fr/auth/google/callback")
    );

    // Google : le secret est chiffré et jamais réaffiché.
    alice
        .post(
            "/settings/instance/google",
            &[
                ("client_id", "client.apps.googleusercontent.com"),
                ("client_secret", "secret-google"),
            ],
        )
        .await;
    let sealed = stored(&app, "google_client_secret").await.unwrap();
    assert!(!sealed.contains("secret-google"));
    let page = alice.get("/settings/instance").await;
    assert!(page.body.contains("client.apps.googleusercontent.com"));
    assert!(!page.body.contains("secret-google"));

    // Une adresse de plus, une de moins.
    alice
        .post(
            "/settings/instance/emails",
            &[("email", " Carole@Example.test ")],
        )
        .await;
    alice
        .post("/settings/instance/emails/remove", &[("email", BOB)])
        .await;
    assert_eq!(
        allowed(&app).await,
        vec![ALICE.to_string(), "carole@example.test".to_string()]
    );

    // Après la relance : tout vient de la base, et Bob n'entre plus.
    let after = app.restarted(&[]).await;
    let config = &after.state.config;
    assert_eq!(config.base_url, "https://dashu.exemple.fr");
    assert_eq!(
        config.google.as_ref().unwrap().client_secret,
        "secret-google"
    );
    assert!(config.is_allowed("carole@example.test"));
    assert!(!config.is_allowed(BOB));
    let mut bob = after.client();
    let r = bob.login(BOB, PASSWORD).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);

    // Retirer Google : plus de bouton après la relance.
    let mut alice = after.client();
    alice.login(ALICE, PASSWORD).await;
    alice.get("/settings/instance").await;
    alice.post("/settings/instance/google/remove", &[]).await;
    assert_eq!(stored(&after, "google_client_id").await, None);
    let again = after.restarted(&[]).await;
    assert!(again.state.google.is_none());
}

#[tokio::test]
async fn garde_fous() {
    let app = TestApp::by_wizard().await;
    let mut alice = app.client();
    alice.login(ALICE, PASSWORD).await;
    alice.get("/settings/instance").await;

    // Saisies invalides : rien ne change, pas de relance.
    for (path, form, message) in [
        (
            "/settings/instance/address",
            vec![("base_url", "https://exemple.fr/chemin")],
            "Adresse invalide",
        ),
        (
            "/settings/instance/emails",
            vec![("email", "pas-une-adresse")],
            "Adresse e-mail invalide",
        ),
        (
            "/settings/instance/google",
            vec![("client_id", "seul"), ("client_secret", "")],
            "et le secret du client Google",
        ),
        (
            "/settings/instance/emails/remove",
            vec![("email", ALICE)],
            "ta propre adresse",
        ),
    ] {
        let r = alice.post(path, &form).await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{path}");
        let page = alice.get("/settings/instance").await;
        assert!(page.body.contains(message), "{message}");
    }
    assert!(!app.state.restart.asked());
    assert_eq!(
        allowed(&app).await,
        vec![ALICE.to_string(), BOB.to_string()]
    );

    // Bob retiré, Alice reste seule : sa propre adresse ne se retire pas,
    // et c'est de toute façon la dernière.
    alice
        .post("/settings/instance/emails/remove", &[("email", BOB)])
        .await;
    assert_eq!(allowed(&app).await, vec![ALICE.to_string()]);
    let page = alice.get("/settings/instance").await;
    assert!(page.body.contains("ton adresse"));
}

#[tokio::test]
async fn l_environnement_verrouille_ses_reglages() {
    // Comme le serveur de Rémi : adresse et comptes dans dashu.env.
    let app = TestApp::new().await;
    let mut alice = app.client();
    alice.login(ALICE, PASSWORD).await;
    let page = alice.get("/settings/instance").await;
    assert!(page.body.contains("id=\"instance\""));
    assert!(page.body.contains("Définie sur le serveur"));
    assert!(page.body.contains("Fixées sur le serveur"));
    assert!(
        page.body.contains("dashu-compte basculer"),
        "la carte dit comment gérer les adresses ici"
    );
    assert!(!page.body.contains("action=\"/settings/instance/address\""));

    let r = alice
        .post(
            "/settings/instance/address",
            &[("base_url", "https://autre.example")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let r = alice
        .post(
            "/settings/instance/emails",
            &[("email", "carole@example.test")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let page = alice.get("/settings/instance").await;
    assert!(page.body.contains("défini sur le serveur"));
    assert_eq!(stored(&app, "base_url").await, None);
    assert!(allowed(&app).await.is_empty());
    assert!(!app.state.restart.asked());
}

/// L'environnement que `dashu-compte basculer` donne à `dashu allowed-emails
/// from-env` : celui du service (dashu.env), sur la base de l'application.
fn server_env(app: &TestApp, allowed_emails: Option<&str>) -> Env {
    let config = &app.state.config;
    let key = crate::common::test_key_file(&config.database_url);
    let mut pairs = vec![
        ("DATABASE_URL", config.database_url.as_str()),
        ("SESSION_SECRET", config.session_secret.as_str()),
        ("API_TOKEN", API_TOKEN),
        ("API_USER_EMAIL", ALICE),
    ];
    pairs.push(("NOTES_KEY_FILE", key.as_str()));
    if let Some(emails) = allowed_emails {
        pairs.push(("ALLOWED_EMAILS", emails));
    }
    Env::from_pairs(pairs)
}

#[tokio::test]
async fn basculer_range_les_adresses_du_fichier_dans_la_base() {
    // Comme le serveur de Rémi : ALLOWED_EMAILS dans dashu.env, rien en base.
    let app = TestApp::new().await;
    assert!(app.state.config.from_env.allowed_emails);
    assert!(allowed(&app).await.is_empty());

    // Sans la variable, il n'y a rien à recopier : la base ne change pas.
    assert!(
        instance::import_from_env(&server_env(&app, None))
            .await
            .is_err()
    );
    assert!(allowed(&app).await.is_empty());

    // La liste est recopiée telle que dashu la lit : minuscules, sans espaces.
    let copied = instance::import_from_env(&server_env(
        &app,
        Some(" Alice@Example.test , bob@example.test,ancienne@example.test"),
    ))
    .await
    .unwrap();
    assert_eq!(copied, vec![ALICE, BOB, "ancienne@example.test"]);
    assert_eq!(
        allowed(&app).await,
        vec!["alice@example.test", "ancienne@example.test", BOB]
    );

    // Une seconde fois, la liste de la base est remplacée, pas complétée :
    // une adresse retirée du fichier entre-temps ne revient pas.
    instance::import_from_env(&server_env(
        &app,
        Some("alice@example.test,bob@example.test"),
    ))
    .await
    .unwrap();
    assert_eq!(allowed(&app).await, vec![ALICE, BOB]);

    // Une configuration que dashu refuserait (compte de l'API hors liste) ne
    // touche pas à la base.
    assert!(
        instance::import_from_env(&server_env(&app, Some("bob@example.test")))
            .await
            .is_err()
    );
    assert_eq!(allowed(&app).await, vec![ALICE, BOB]);

    // La variable retirée de dashu.env, dashu redémarre sur la base : la
    // carte n'est plus verrouillée, l'administratrice ajoute une adresse.
    let after = app.restarted(&[]).await;
    assert!(!after.state.config.from_env.allowed_emails);
    assert_eq!(after.state.config.allowed_emails, vec![ALICE, BOB]);
    let mut alice = after.client();
    alice.login(ALICE, PASSWORD).await;
    let page = alice.get("/settings/instance").await;
    assert!(!page.body.contains("Fixées sur le serveur"));
    assert!(page.body.contains("action=\"/settings/instance/emails\""));
    let r = alice
        .post(
            "/settings/instance/emails",
            &[("email", "carole@example.test")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert!(after.state.restart.asked(), "l'ajout relance dashu");
    assert_eq!(
        allowed(&after).await,
        vec![ALICE, BOB, "carole@example.test"]
    );
}

/// Le bloc d'un module dans la carte (de son titre au suivant).
fn bloc<'a>(page: &'a str, nom: &str) -> &'a str {
    let debut = page
        .find(&format!("<h3 class=\"module-name\">{nom}</h3>"))
        .unwrap_or_else(|| panic!("module absent de la carte : {nom}"));
    let reste = &page[debut + 1..];
    &page[debut..debut + 1 + reste.find("</li>").unwrap()]
}

#[tokio::test]
async fn la_carte_modules_montre_l_etat_reel_a_l_administrateur_seul() {
    let app = TestApp::with_downloader().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/settings/instance").await.body;
    assert!(page.contains("id=\"modules\""));

    // Réglé : installé. Non réglé : absent, avec la commande à taper.
    let telechargeur = bloc(&page, "Téléchargeur de liens");
    assert!(telechargeur.contains("Installé") && !telechargeur.contains("Pour l'installer"));
    let memoire = bloc(&page, "Mémoire (outil)");
    assert!(memoire.contains("Absent") && memoire.contains("dashu.env"));
    assert!(memoire.contains("Accès\u{a0}: Comptes autorisés"));
    let portfolio = bloc(&page, "Portfolio");
    assert!(portfolio.contains("Absent") && portfolio.contains("Accès\u{a0}: Administrateur"));
    assert!(bloc(&page, "1Life").contains("ANTHROPIC_API_KEY"));
    assert!(bloc(&page, "Connecteur Claude").contains("Accès\u{a0}: Tous les comptes"));
    assert!(bloc(&page, "Recherche par le sens").contains("Dans le service mémoire"));

    // Sans téléchargeur : absent, et la commande du README.
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/settings/instance").await.body;
    let telechargeur = bloc(&page, "Téléchargeur de liens");
    assert!(telechargeur.contains("Absent") && telechargeur.contains("dashu-telechargeur activer"));

    let mut bob = app.logged_in(BOB).await;
    assert_eq!(
        bob.get("/settings/instance").await.status,
        StatusCode::NOT_FOUND
    );
    assert!(!bob.get("/settings").await.body.contains("id=\"modules\""));
}
