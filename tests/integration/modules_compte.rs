//! Réglages › Modules (plan « librairie de modules », étape 3) : chaque compte
//! coupe ou active les modules `Tous` pour tous ses espaces.

use crate::common::{ALICE, BOB, TestApp, between};
use axum::http::StatusCode;

/// Identifiants des outils de la barre latérale.
fn sidebar(body: &str) -> Vec<String> {
    let nav = between(body, r#"<div id="nav-tools""#, "</ul>").expect("outils de la barre");
    nav.split(r#"data-tool=""#)
        .skip(1)
        .filter_map(|item| item.split('"').next())
        .map(str::to_string)
        .collect()
}

async fn rows(app: &TestApp, email: &str) -> Vec<String> {
    let user = app.user_id(email).await;
    dashu::registry::granted(&app.state.db, user).await.unwrap()
}

#[tokio::test]
async fn couper_un_module_le_retire_partout_puis_le_reactive() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    let page = alice.get("/settings/modules").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains(r#"action="/settings/modules/notes""#));
    // À l'écran : des outils, et « Convertir » pour la page de conversion.
    assert!(page.body.contains(r#"id="s-modules-compte">Outils<"#));
    assert!(page.body.contains("<span>Convertir</span>"));
    assert!(!page.body.contains(">Modules<") && !page.body.contains(">Outils</span></a>"));
    // L'accueil n'a pas d'interrupteur ; les modules réservés non accordés non plus.
    for absent in ["dashboard", "1life", "memoire"] {
        assert!(!page.body.contains(&format!("/settings/modules/{absent}")));
    }

    let off = alice.post("/settings/modules/notes", &[]).await;
    assert_eq!(off.status, StatusCode::SEE_OTHER);
    assert_eq!(rows(&app, ALICE).await, ["notes"]);

    // Plus dans la barre latérale, ni dans le choix des outils d'un espace.
    let home = alice.get("/e/ecole/").await;
    assert!(!sidebar(&home.body).contains(&"notes".to_string()));
    let spaces = alice.get("/settings/espaces").await;
    assert!(!spaces.body.contains("/tools/notes"));
    assert!(spaces.body.contains("/tools/tasks"));
    // Ses routes répondent 404, dans tous les espaces.
    assert_eq!(
        alice.get("/e/ecole/notes").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        alice.get("/e/perso/notes").await.status,
        StatusCode::NOT_FOUND
    );
    let ecole = app.space_id(ALICE, "ecole").await;
    let masquer = alice
        .post(
            &format!("/settings/spaces/{ecole}/tools/notes"),
            &[("shown", "1")],
        )
        .await;
    assert_eq!(masquer.status, StatusCode::NOT_FOUND);
    // La page des modules montre l'interrupteur décoché.
    let page = alice.get("/settings/modules").await;
    let form = between(&page.body, r#"action="/settings/modules/notes""#, "</form>").unwrap();
    assert!(!form.contains("checked"));

    // Réactivé : tout revient, et la ligne disparaît.
    alice
        .post("/settings/modules/notes", &[("actif", "1")])
        .await;
    assert!(rows(&app, ALICE).await.is_empty());
    assert!(sidebar(&alice.get("/e/ecole/").await.body).contains(&"notes".to_string()));
    assert_eq!(alice.get("/e/ecole/notes").await.status, StatusCode::OK);
}

#[tokio::test]
async fn l_interrupteur_htmx_renvoie_la_carte_et_la_barre_laterale() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.get("/e/ecole/").await;
    alice.with_header("hx-request", "true");
    alice.with_header("x-espace", "ecole");
    let r = alice.post("/settings/modules/files", &[]).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains(r#"id="modules-compte""#));
    assert!(r.body.contains(r#"hx-swap-oob="true""#));
    assert!(!sidebar(&r.body).contains(&"files".to_string()));
}

#[tokio::test]
async fn un_compte_ne_touche_pas_aux_modules_d_un_autre() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    alice.post("/settings/modules/tasks", &[]).await;
    assert!(rows(&app, BOB).await.is_empty());
    assert_eq!(bob.get("/e/perso/tasks").await.status, StatusCode::OK);
    assert!(sidebar(&bob.get("/e/perso/").await.body).contains(&"tasks".to_string()));
    assert_eq!(
        alice.get("/e/perso/tasks").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn un_module_reserve_ne_s_accorde_pas_par_une_requete() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    for id in ["1life", "memoire", "dashboard", "inconnu"] {
        for form in [&[("actif", "1")][..], &[][..]] {
            let r = alice.post(&format!("/settings/modules/{id}"), form).await;
            assert_eq!(r.status, StatusCode::NOT_FOUND, "{id}");
        }
    }
    assert!(rows(&app, ALICE).await.is_empty());
    assert_eq!(alice.get("/1life").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn un_module_accorde_s_affiche_sans_interrupteur() {
    let app = TestApp::with_ai("http://127.0.0.1:1").await;
    dashu::registry::grant(&app.state.db, ALICE, "1life")
        .await
        .unwrap();
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/settings/modules").await;
    assert!(page.body.contains("Accordé par l'administrateur"));
    assert!(!page.body.contains("/settings/modules/1life"));
    // Toujours impossible de le retirer : la requête forgée est un 404.
    let r = alice.post("/settings/modules/1life", &[]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(rows(&app, ALICE).await, ["1life"]);
}

#[tokio::test]
async fn un_module_non_installe_n_est_pas_propose() {
    let app = TestApp::without_files().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/settings/modules").await;
    assert!(!page.body.contains("/settings/modules/files"));
    assert!(page.body.contains("/settings/modules/notes"));
    let r = alice.post("/settings/modules/files", &[]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert!(rows(&app, ALICE).await.is_empty());
}

#[tokio::test]
async fn sans_csrf_l_interrupteur_est_refuse() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let r = alice
        .post_without_csrf("/settings/modules/notes", &[])
        .await;
    assert_ne!(r.status, StatusCode::SEE_OTHER);
    assert!(rows(&app, ALICE).await.is_empty());
}
