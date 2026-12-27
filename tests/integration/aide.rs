//! Page Aide (`/aide`) : publique, FAQ repliable, même adresse de contact que
//! la page Confidentialité, liée depuis le menu et la connexion.

use axum::http::StatusCode;

use crate::common::{ALICE, TestApp, between};

#[tokio::test]
async fn la_page_aide_est_publique_et_accessible() {
    let app = TestApp::new().await;
    let mut visiteur = app.client();
    let page = visiteur.get("/aide").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("<title>Aide · Survol</title>"));
    // Titres hiérarchisés : un h1 par affichage (celui de l'en-tête de verre du téléphone et celui de la page, dont le
    // CSS cache l'un ou l'autre : jamais les deux à l'écran), des h2, jamais de saut.
    assert_eq!(page.body.matches("<h1").count(), 2);
    assert!(page.body.contains("<h2>"));
    assert!(!page.body.contains("<h3"));
    // 9 questions au plus, chacune repliable.
    let questions = page.body.matches("<summary>").count();
    assert_eq!(questions, page.body.matches("<details>").count());
    assert!((1..=9).contains(&questions), "{questions} questions");
    for sujet in [
        "me connecter",
        "oublié mon mot de passe",
        "mon téléphone",
        "emploi du temps",
        "fichiers",
        "quitter l'école",
        "Ordinateur partagé",
        "Lecture seule pour les autres",
        "Copier dans mes fichiers",
    ] {
        assert!(page.body.contains(sujet), "{sujet}");
    }
    // La même adresse de contact que la confidentialité.
    let contact = visiteur.get("/confidentialite").await;
    assert!(contact.body.contains("mailto:support@survol.dev"));
    assert!(page.body.contains("mailto:support@survol.dev"));

    // Liée depuis la connexion, et depuis le menu une fois connecté.
    let login = visiteur.get("/login").await;
    assert!(login.body.contains("href=\"/aide\""));
    assert!(login.body.contains("href=\"/mot-de-passe-oublie\""));
    let mut alice = app.logged_in(ALICE).await;
    assert!(alice.get("/").await.body.contains("href=\"/aide\""));
}

/// « ? » ouvre l'Aide sur ses touches ; chaque touche du registre y est, et
/// app.js la connaît.
#[tokio::test]
async fn l_aide_liste_les_touches_du_clavier() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let accueil = alice.get("/").await.body;
    assert!(accueil.contains(r##"<a href="/aide#clavier" data-key="?" hidden>"##));
    let aide = alice.get("/aide").await.body;
    let touches = between(&aide, r#"<h2 id="clavier">"#, "</section>").unwrap();
    for touche in ["/", "N", "J", "?", "Échap"] {
        assert!(
            touches.contains(&format!("<kbd>{touche}</kbd>")),
            "{touche}"
        );
    }
    let app_js = include_str!("../../frontend/js/app.js");
    let lettres = between(app_js, "< 1000 && [", "]").unwrap();
    for tool in dashu::registry::TOOLS.iter().filter(|t| !t.key.is_empty()) {
        assert!(
            touches.contains(&format!("<kbd>{}</kbd>", tool.key.to_uppercase())),
            "{}",
            tool.id
        );
        let lettre = tool.key.strip_prefix("g ").expect("« g », puis une lettre");
        assert!(lettres.contains(&format!("\"{lettre}\"")), "{}", tool.id);
    }
}
