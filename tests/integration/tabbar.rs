//! Barre de raccourcis du téléphone : choix par défaut, réglage, limites.

use crate::common::{ALICE, BOB, TestApp, between};
use axum::http::StatusCode;

/// Libellés des entrées de la barre, dans l'ordre de la page.
fn tabbar(body: &str) -> Vec<String> {
    let nav = between(body, r#"class="tabbar glass""#, "</nav>").expect("barre de raccourcis");
    nav.split(r#"class="tab""#)
        .skip(1)
        .filter_map(|item| between(item, r#"<span class="lb">"#, "</span>"))
        .map(str::to_string)
        .collect()
}

#[tokio::test]
async fn quatre_raccourcis_par_defaut() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/notes").await;
    assert_eq!(tabbar(&page.body), ["Accueil", "Notes", "Agenda", "Tâches"]);
    // La page courante est signalée ; « Commandes », choisi, ouvre la barre de commandes.
    assert!(
        page.body
            .contains(r#"<a class="tab" href="/e/perso/notes" aria-current="page">"#)
    );
    alice
        .post(
            "/settings/tabs",
            &[("tab_dashboard", "on"), ("tab_search", "on")],
        )
        .await;
    let page = alice.get("/notes").await;
    assert_eq!(tabbar(&page.body), ["Accueil", "Commandes"]);
    assert!(
        page.body
            .contains(r#"<button class="tab" type="button" data-cmd-open>"#)
    );
}

#[tokio::test]
async fn choix_enregistre_sur_le_compte() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    let saved = alice
        .post(
            "/settings/tabs",
            &[
                ("tab_settings", "on"),
                ("tab_calendar", "on"),
                ("tab_new-note", "on"),
            ],
        )
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER);
    let page = alice.follow(saved).await;
    // Sans champ `order`, l'ordre de la liste des raccourcis (comme avant).
    assert_eq!(tabbar(&page.body), ["Agenda", "Nouvelle note", "Réglages"]);
    assert!(page.body.contains("Raccourcis enregistrés"));
    // Les cases cochées reflètent le choix.
    assert!(page.body.contains(r#"name="tab_calendar" checked"#));
    assert!(!page.body.contains(r#"name="tab_notes" checked"#));

    // Le choix est propre au compte : Bob garde la barre par défaut.
    let mut bob = app.logged_in(BOB).await;
    assert_eq!(
        tabbar(&bob.get("/").await.body),
        ["Accueil", "Notes", "Agenda", "Tâches"]
    );
}

/// Lot 3 : l'ordre choisi (glisser ou flèches) est celui de la barre, et la page des réglages le relit.
#[tokio::test]
async fn l_ordre_choisi_est_enregistre_puis_relu() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    let saved = alice
        .post(
            "/settings/tabs",
            &[
                ("tab_settings", "on"),
                ("tab_calendar", "on"),
                ("tab_notes", "on"),
                ("order", "settings,notes,calendar"),
            ],
        )
        .await;
    let page = alice.follow(saved).await;
    assert_eq!(tabbar(&page.body), ["Réglages", "Notes", "Agenda"]);
    // La page des réglages liste « Dans la barre » dans cet ordre, puis « Plus · Toujours là ».
    let dans = between(&page.body, "data-tab-in", "data-tab-out").expect("liste de la barre");
    let (r, n, a) = (
        dans.find(r#"name="tab_settings""#).expect("réglages"),
        dans.find(r#"name="tab_notes""#).expect("notes"),
        dans.find(r#"name="tab_calendar""#).expect("agenda"),
    );
    assert!(r < n && n < a, "ordre enregistré : {r} {n} {a}");
    assert!(page.body.contains("data-tab-count>3</span> sur 4"));
}

/// `order` n'ajoute rien aux cases : une clé non cochée, inconnue ou répétée est ignorée, une case oubliée suit.
/// La page « Barre du bas » du téléphone revient sur elle-même, l'ordinateur sur Apparence.
#[tokio::test]
async fn l_ordre_ne_remplace_pas_les_cases() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/settings/barre").await;
    assert!(page.body.contains(r#"name="barre""#));

    let saved = alice
        .post(
            "/settings/tabs",
            &[
                ("tab_notes", "on"),
                ("tab_settings", "on"),
                ("order", "settings,files, settings ,licorne"),
                ("barre", "1"),
            ],
        )
        .await;
    assert_eq!(saved.location(), "/settings/barre");
    let page = alice.follow(saved).await;
    assert_eq!(tabbar(&page.body), ["Réglages", "Notes"]);

    let saved = alice.post("/settings/tabs", &[("tab_notes", "on")]).await;
    assert_eq!(saved.location(), "/settings/apparence");
}

/// « Messages » est affiché grisé (« bientôt ») mais le serveur n'en accepte aucune valeur.
#[tokio::test]
async fn messages_est_seulement_affiche() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    let page = alice.get("/settings/apparence").await;
    assert!(page.body.contains("bientôt"));
    assert!(!page.body.contains(r#"name="tab_messages""#), "pas de case");

    // Une valeur forgée est ignorée : « Notes » seule est enregistrée.
    let saved = alice
        .post(
            "/settings/tabs",
            &[
                ("tab_notes", "on"),
                ("tab_messages", "on"),
                ("order", "messages,notes"),
            ],
        )
        .await;
    let page = alice.follow(saved).await;
    assert_eq!(tabbar(&page.body), ["Notes"]);

    // Seul, il ne vaut pas un choix : refusé comme un choix vide.
    let refused = alice
        .post("/settings/tabs", &[("tab_messages", "on")])
        .await;
    let page = alice.follow(refused).await;
    assert!(page.body.contains("Choisis au moins un raccourci."));
    assert_eq!(tabbar(&page.body), ["Notes"]);
}

#[tokio::test]
async fn ni_vide_ni_plus_de_quatre() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    let five = [
        ("tab_dashboard", "on"),
        ("tab_notes", "on"),
        ("tab_calendar", "on"),
        ("tab_search", "on"),
        ("tab_settings", "on"),
    ];
    let refused = alice.post("/settings/tabs", &five).await;
    let page = alice.follow(refused).await;
    assert!(page.body.contains("4 raccourcis au plus."));
    assert_eq!(tabbar(&page.body).len(), 4);

    // Rien de coché, ou seulement des entrées inconnues : refusé aussi.
    let refused = alice.post("/settings/tabs", &[("tab_inconnu", "on")]).await;
    let page = alice.follow(refused).await;
    assert!(page.body.contains("Choisis au moins un raccourci."));
    assert_eq!(tabbar(&page.body), ["Accueil", "Notes", "Agenda", "Tâches"]);
}

#[tokio::test]
async fn reglage_protege_par_csrf() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let refused = alice
        .post_without_csrf("/settings/tabs", &[("tab_settings", "on")])
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
}

/// Un module se met dans la barre quand il est allumé ; éteint, il n'est ni
/// proposé ni affiché, et son choix revient avec lui.
#[tokio::test]
async fn un_module_entre_dans_la_barre_une_fois_allume() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/settings/apparence").await;
    assert!(!page.body.contains(r#"name="tab_minuteur""#));

    alice
        .post("/settings/modules/minuteur", &[("actif", "1")])
        .await;
    let page = alice.get("/settings/apparence").await;
    assert!(page.body.contains(r#"name="tab_minuteur""#));
    alice
        .post(
            "/settings/tabs",
            &[("tab_notes", "on"), ("tab_minuteur", "on")],
        )
        .await;
    assert_eq!(
        tabbar(&alice.get("/notes").await.body),
        ["Notes", "Minuteur"]
    );
    alice.post("/settings/modules/minuteur", &[]).await;
    assert_eq!(tabbar(&alice.get("/notes").await.body), ["Notes"]);
}
