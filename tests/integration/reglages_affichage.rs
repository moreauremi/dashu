//! Réglages d'affichage (SPEC, « Réglages en menus », lot 2) : réduire les
//! animations, écran de lancement, largeur et police des notes, correcteur.

use crate::common::{ALICE, API_TOKEN, TestApp, between};
use axum::http::{Method, StatusCode};
use serde_json::json;

/// L'ouverture de `#app`, où l'habillage pose l'affichage du compte.
fn app_tag(body: &str) -> String {
    between(body, "<div id=\"app\"", ">")
        .expect("#app")
        .to_string()
}

async fn row(app: &TestApp) -> (bool, bool, String, String, bool) {
    sqlx::query_as(
        "SELECT reduce_motion, launch_screen, note_width, note_font, spellcheck
         FROM users WHERE email = ?",
    )
    .bind(ALICE)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn par_defaut_rien_ne_change() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    assert_eq!(
        row(&app).await,
        (false, true, "normal".into(), "sans".into(), true)
    );
    let page = alice.get("/").await;
    let tag = app_tag(&page.body);
    assert!(!tag.contains("data-motion"));
    assert!(!tag.contains("data-note-width") && !tag.contains("data-note-font"));
    assert!(tag.contains("hx-swap=\"innerHTML transition:true\""));
    assert!(page.body.contains("data-splash"));

    let settings = alice.get("/settings/apparence").await;
    let card = between(&settings.body, "id=\"affichage\"", "</section>").expect("carte");
    assert!(card.contains("name=\"launch_screen\" checked"));
    // « Réduire les animations » s'enregistre seul, dans « À toi ».
    assert!(!card.contains("reduce_motion"));
    let animations = between(&settings.body, "id=\"perso-animations\"", ">").expect("case");
    assert!(!animations.contains("checked"));
    assert!(card.contains("name=\"spellcheck\" checked"));
    assert!(card.contains("value=\"normal\" checked"));
    assert!(card.contains("value=\"sans\" checked"));
}

#[tokio::test]
async fn les_reglages_s_enregistrent_et_changent_l_affichage() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let response = alice
        .post(
            "/settings/display",
            &[("note_width", "wide"), ("note_font", "serif")],
        )
        .await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    assert_eq!(response.location(), "/settings/apparence");
    let response = alice
        .post("/settings/display/animations", &[("reduce_motion", "on")])
        .await;
    assert_eq!(response.location(), "/settings/apparence");
    // Cases absentes : décochées.
    assert_eq!(
        row(&app).await,
        (true, false, "wide".into(), "serif".into(), false)
    );

    // L'habillage les porte, sur toutes les pages.
    let page = alice.get("/").await;
    let tag = app_tag(&page.body);
    assert!(tag.contains("data-motion=\"reduced\""));
    assert!(tag.contains("data-note-width=\"wide\""));
    assert!(tag.contains("data-note-font=\"serif\""));
    // Sans animation : pas de View Transition, pas d'écran de lancement.
    assert!(tag.contains("hx-swap=\"innerHTML\""));
    assert!(!page.body.contains("data-splash"));

    // L'éditeur lit le correcteur.
    let note = alice.post("/notes", &[]).await;
    let editor = alice.get(note.location()).await;
    assert!(editor.body.contains("data-spellcheck=\"off\""));
    assert!(
        editor
            .body
            .contains("spellcheck=\"false\" autocorrect=\"off\"")
    );

    // Écran de lancement seul : il revient ; mais réduire les animations
    // l'emporte sur lui. Enregistrer les notes ne touche pas aux animations.
    alice
        .post(
            "/settings/display",
            &[
                ("launch_screen", "on"),
                ("spellcheck", "on"),
                ("note_width", "normal"),
                ("note_font", "mono"),
            ],
        )
        .await;
    assert!(!alice.get("/").await.body.contains("data-splash"));
    assert!(row(&app).await.0, "les animations restent réduites");
    alice.post("/settings/display/animations", &[]).await;
    let page = alice.get("/").await;
    assert!(page.body.contains("data-splash"));
    assert!(app_tag(&page.body).contains("data-note-font=\"mono\""));
    let editor = alice.get(note.location()).await;
    assert!(editor.body.contains("data-spellcheck=\"on\""));
}

#[tokio::test]
async fn une_valeur_inconnue_est_refusee() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    for (width, font) in [("immense", "sans"), ("normal", "comic"), ("", "")] {
        let response = alice
            .post(
                "/settings/display",
                &[("note_width", width), ("note_font", font)],
            )
            .await;
        assert_eq!(response.status, StatusCode::BAD_REQUEST, "{width} {font}");
    }
    assert_eq!(
        row(&app).await,
        (false, true, "normal".into(), "sans".into(), true),
        "rien n'a changé"
    );
}

#[tokio::test]
async fn l_api_lit_et_change_l_affichage() {
    let app = TestApp::new().await;
    let t = Some(API_TOKEN);
    let (status, read) = app.api(Method::GET, "/api/v1/settings", None, t).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(read["reduce_motion"], false);
    assert_eq!(read["launch_screen"], true);
    assert_eq!(read["note_width"], "normal");
    assert_eq!(read["note_font"], "sans");
    assert_eq!(read["spellcheck"], true);

    // Seuls les champs donnés changent.
    let (status, changed) = app
        .api(
            Method::PATCH,
            "/api/v1/settings",
            Some(json!({ "note_font": "mono", "spellcheck": false })),
            t,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    assert_eq!(changed["note_font"], "mono");
    assert_eq!(changed["spellcheck"], false);
    assert_eq!(changed["note_width"], "normal");
    assert_eq!(changed["launch_screen"], true);

    // Une valeur inconnue : refusée, et rien d'autre ne change.
    let (status, _) = app
        .api(
            Method::PATCH,
            "/api/v1/settings",
            Some(json!({ "theme": "dark", "note_width": "immense" })),
            t,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, read) = app.api(Method::GET, "/api/v1/settings", None, t).await;
    assert_eq!(read["theme"], "system");
    assert_eq!(read["note_width"], "normal");
}
