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
    assert!(page.body.contains("<h2"));
    assert!(!page.body.contains("<h3"));
    // 9 questions au plus, chacune repliable.
    let questions = page.body.matches("<summary>").count();
    assert_eq!(questions, page.body.matches("<details data-u>").count());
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
        // Ce que les écrans ne disent plus qu'en une phrase.
        "commune à ses membres et suit la durée",
        "eux seuls peuvent supprimer",
        "s'efface après 24\u{a0}h",
        "iOS 16.4 ou plus",
        "pendant 30 jours, l'appareil est déconnecté",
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

/// « ? » ouvre l'Aide en fenêtre : le lien caché mène à /aide (que app.js intercepte) ; chaque touche du registre
/// est dans la section des touches, et app.js la connaît.
#[tokio::test]
async fn l_aide_liste_les_touches_du_clavier() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let accueil = alice.get("/").await.body;
    assert!(
        accueil.contains(r##"<a href="/aide" data-key="?" data-aide hx-boost="false" hidden>"##)
    );
    let aide = alice.get("/aide").await.body;
    let touches = between(&aide, r#"<h2 id="clavier""#, "</section>").unwrap();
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

/// La fenêtre d'aide et la page /aide ont un seul contenu : le fragment (requête htmx) porte les touches et les
/// questions de la page, plus la place des commandes (que app.js remplit depuis le catalogue) ; la page, elle, reste
/// publique, sans session, et ne porte que les touches et les questions.
#[tokio::test]
async fn la_fenetre_et_la_page_partagent_le_contenu() {
    let app = TestApp::new().await;
    let mut visiteur = app.client();
    let page = visiteur.get("/aide").await;
    assert_eq!(page.status, StatusCode::OK, "publique, sans session");
    let fenetre = visiteur.get_fragment("/aide").await;
    assert_eq!(fenetre.status, StatusCode::OK);
    assert!(!fenetre.body.contains("<html") && !fenetre.body.contains("<title>"));
    assert!(
        fenetre.body.contains("data-aide-liste"),
        "la place des commandes"
    );
    assert!(!page.body.contains("data-aide-liste"));
    // Les mêmes blocs, mot pour mot : les touches, puis « Pour commencer » et les questions.
    for (debut, fin) in [
        (r#"<h2 id="clavier""#, "</section>"),
        (
            r#"<h2 id="aide-demarrer""#,
            "Qui contacter si ça ne marche pas",
        ),
    ] {
        let dans_la_page = between(&page.body, debut, fin).unwrap();
        assert_eq!(dans_la_page, between(&fenetre.body, debut, fin).unwrap());
        assert!(dans_la_page.len() > 200, "{debut}");
    }
    assert_eq!(
        fenetre.body.matches("<details data-u>").count(),
        page.body.matches("<details data-u>").count()
    );
    // Chaque réponse porte Vary : une adresse, deux contenus, jamais mélangés dans le cache du navigateur.
    assert!(page.header("vary").contains("hx-request"));
    assert!(fenetre.header("vary").contains("hx-request"));
}
