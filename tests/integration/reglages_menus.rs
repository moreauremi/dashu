//! Réglages en menus (SPEC, « Réglages en menus », lot 1) : une page par
//! menu, chaque carte dans le sien, chaque formulaire revient à son menu.

use crate::common::{ALICE, BOB, PASSWORD, TestApp};
use axum::http::StatusCode;

/// Chaque carte de Réglages (un repère de son HTML) et le menu qui la porte.
const CARDS: &[(&str, &str)] = &[
    ("id=\"profil\"", "compte"),
    ("id=\"s-password\"", "compte"),
    ("id=\"s-google\"", "compte"),
    ("id=\"s-theme\"", "apparence"),
    ("id=\"raccourcis\"", "apparence"),
    ("id=\"espaces\"", "espaces"),
    ("id=\"ouverture\"", "espaces"),
    ("id=\"agendas\"", "agenda"),
    ("id=\"cet-appareil\"", "notifications"),
    ("id=\"rappels\"", "notifications"),
    ("id=\"connexions\"", "connexions"),
    ("id=\"corbeille\"", "donnees"),
    ("id=\"instance\"", "instance"),
];

const MENUS: &[&str] = &[
    "compte",
    "apparence",
    "espaces",
    "agenda",
    "notifications",
    "connexions",
    "donnees",
    "instance",
];

/// Alice, administratrice (le plus ancien compte), connectée.
async fn admin(app: &TestApp) -> crate::common::Client {
    dashu::instance::ensure_admin(&app.state.db).await.unwrap();
    app.logged_in(ALICE).await
}

#[tokio::test]
async fn chaque_carte_est_dans_son_menu_et_seulement_la() {
    let app = TestApp::new().await;
    let mut alice = admin(&app).await;

    for menu in MENUS {
        let page = alice.get(&format!("/settings/{menu}")).await;
        assert_eq!(page.status, StatusCode::OK, "{menu}");
        // Le menu est là, le menu courant marqué.
        for other in MENUS {
            assert!(
                page.body.contains(&format!("href=\"/settings/{other}\"")),
                "lien vers {other} sur {menu}"
            );
        }
        assert!(
            page.body
                .contains(&format!("href=\"/settings/{menu}\" aria-current=\"page\"")),
            "{menu} marqué"
        );
        for (marker, home) in CARDS {
            assert_eq!(
                page.body.contains(marker),
                home == menu,
                "carte {marker} sur la page {menu}"
            );
        }
    }
}

#[tokio::test]
async fn l_accueil_liste_les_menus_et_montre_compte() {
    let app = TestApp::new().await;
    let mut alice = admin(&app).await;
    let page = alice.get("/settings").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("settings-layout is-index"));
    assert!(
        page.body
            .contains("Profil, mot de passe, Google, appareils")
    );
    assert!(
        page.body.contains("id=\"profil\""),
        "Compte, sur ordinateur"
    );
    assert!(!page.body.contains("id=\"espaces\""));
    // Une sous-page a « Réglages » au-dessus de son titre, pour revenir.
    let page = alice.get("/settings/apparence").await;
    assert!(!page.body.contains("is-index"));
    assert!(
        page.body
            .contains("<a class=\"crumb\" href=\"/settings\">Réglages</a>")
    );
    assert!(page.body.contains("<h1>Apparence</h1>"));
    assert!(page.body.contains("<title>Apparence · Réglages"));
}

#[tokio::test]
async fn instance_et_menu_inconnu() {
    let app = TestApp::new().await;
    let mut alice = admin(&app).await;
    assert_eq!(alice.get("/settings/instance").await.status, StatusCode::OK);
    assert_eq!(
        alice.get("/settings/inconnu").await.status,
        StatusCode::NOT_FOUND
    );

    // Bob n'administre rien : ni le menu, ni la page.
    let mut bob = app.logged_in(BOB).await;
    let page = bob.get("/settings").await;
    assert!(!page.body.contains("href=\"/settings/instance\""));
    assert!(page.body.contains("href=\"/settings/donnees\""));
    assert_eq!(
        bob.get("/settings/instance").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn chaque_formulaire_revient_a_son_menu() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await.to_string();

    for (path, form, menu) in [
        (
            "/settings/profile",
            vec![("first_name", "Alice"), ("last_name", "")],
            "/settings/compte",
        ),
        (
            "/settings/password",
            vec![
                ("current", PASSWORD),
                ("new", "un nouveau mot de passe solide"),
                ("confirm", "un nouveau mot de passe solide"),
            ],
            "/settings/compte",
        ),
        (
            "/settings/theme",
            vec![("theme", "dark"), ("next", "/settings/apparence")],
            "/settings/apparence",
        ),
        (
            "/settings/tabs",
            vec![("tab_notes", "on")],
            "/settings/apparence",
        ),
        (
            "/settings/moment",
            vec![("space", ecole.as_str())],
            "/settings/espaces",
        ),
        (
            "/settings/calendars",
            vec![
                ("name", "Pronote"),
                ("url", "pas une adresse"),
                ("space_id", ecole.as_str()),
            ],
            "/settings/agenda",
        ),
    ] {
        let response = alice.post(path, &form).await;
        assert_eq!(response.status, StatusCode::SEE_OTHER, "{path}");
        assert_eq!(response.location(), menu, "{path}");
    }
    // Le formulaire du thème, sur Apparence, y revient.
    let page = alice.get("/settings/apparence").await;
    assert!(
        page.body
            .contains("name=\"next\" value=\"/settings/apparence\"")
    );
}

#[tokio::test]
async fn les_invitations_se_signalent_sur_espaces() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let page = bob.get("/settings").await;
    assert!(!page.body.contains("settings-badge"));

    let ecole = app.space_id(ALICE, "ecole").await;
    let response = alice
        .post(
            &format!("/settings/spaces/{ecole}/invitations"),
            &[("email", BOB)],
        )
        .await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);

    let page = bob.get("/settings/compte").await;
    assert!(page.body.contains("settings-badge"));
    assert!(
        page.body
            .contains("1<span class=\"sr-only\"> invitation en attente</span>")
    );
    // Les invitations elles-mêmes sont dans Espaces.
    assert!(!page.body.contains("id=\"invitations\""));
    let page = bob.get("/settings/espaces").await;
    assert!(page.body.contains("id=\"invitations\""));
    assert!(page.body.contains("Accepter"));
}

#[tokio::test]
async fn les_liens_vers_reglages_menent_au_bon_menu() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    for path in ["/", "/e/ecole/", "/calendar", "/widgets/settings"] {
        let page = alice.get(path).await;
        assert!(
            !page.body.contains("/settings#"),
            "ancienne ancre de Réglages sur {path}"
        );
    }
    let page = alice.get("/").await;
    assert!(
        page.body.contains("href=\"/settings/compte\""),
        "lien du compte"
    );
    let widget = alice.get("/widgets/settings").await;
    assert!(widget.body.contains("/settings/agenda#agendas"));
    assert!(widget.body.contains("/settings/espaces"));
}
