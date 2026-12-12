//! Habillage « Atelier », micro-interactions (static/js/atelier.js, app.css) :
//! les balises que le script et le CSS attendent dans les gabarits, et le
//! chargement du script.

mod common;

use axum::http::StatusCode;
use common::{ALICE, TestApp, between};

/// Le bouton d'ajout porte le + puis le ✓ : l'un se fond dans l'autre.
fn deux_icones(page: &str) {
    let button = between(page, "aria-label=\"Ajouter la ", "</button>").expect("bouton d'ajout");
    assert_eq!(button.matches("<svg").count(), 2, "{button}");
}

#[tokio::test]
async fn le_script_des_micro_interactions_est_charge() {
    let app = TestApp::new().await;
    let mut visitor = app.client();
    let page = visitor.get("/login").await;
    let src = between(&page.body, "src=\"/static/js/atelier.", "\"").expect("script atelier");
    let response = visitor.get(&format!("/static/js/atelier.{src}")).await;
    assert_eq!(response.status, StatusCode::OK);
    assert!(response.header("content-type").contains("javascript"));
    assert!(response.body.contains("window.dashuAtelier"));
}

#[tokio::test]
async fn les_taches_ont_leurs_balises() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    alice
        .post(
            "/tasks",
            &[("title", "Rendre le TP"), ("space_id", &ecole.to_string())],
        )
        .await;
    let id: i64 = sqlx::query_scalar("SELECT id FROM tasks")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    alice
        .post(&format!("/tasks/{id}/items"), &[("title", "Plan")])
        .await;

    // Widget du dashboard : le titre dans .task-text (le trait qui le barre).
    let widget = alice
        .with_header("x-espace", "ecole")
        .get_fragment("/widgets/tasks")
        .await;
    assert!(widget.body.contains(
        "<span class=\"task-title\"><span class=\"task-text\">Rendre le TP</span></span>"
    ));
    deux_icones(&widget.body);

    // Kanban : le titre de la carte, le bouton d'ajout, le lien « plus anciennes ».
    let board = alice.get("/e/ecole/tasks").await;
    assert!(
        board
            .body
            .contains("<span class=\"task-text\">Rendre le TP</span></a>")
    );
    deux_icones(&board.body);

    // Détail : le titre de la sous-tâche et le bouton d'ajout.
    let detail = alice.get(&format!("/tasks/{id}")).await;
    assert!(
        detail
            .body
            .contains("<span class=\"task-title\"><span class=\"task-text\">Plan</span></span>")
    );
    deux_icones(&detail.body);
}

#[tokio::test]
async fn les_liens_de_tete_de_carte_ont_leur_trait() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/e/ecole/").await;
    let links: Vec<_> = page.body.match_indices("class=\"card-link\"").collect();
    assert!(!links.is_empty());
    for (at, _) in links {
        let rest = &page.body[at..];
        let after = &rest[rest.find('>').unwrap() + 1..];
        assert!(after.starts_with("<span>"), "{}", &after[..40]);
    }
}

/// Les règles qui ne doivent plus exister, et celles dont le script dépend.
#[test]
fn le_css_des_micro_interactions() {
    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    // Le widget n'est plus masqué à chaque échange (il clignotait) ; le point
    // « en cours » ne boucle plus (la seule boucle est la silhouette).
    assert!(!css.contains(".widget-body.htmx-added"));
    assert!(!css.contains("live-ping"));
    // Ce que atelier.js pose : data-reveal, data-new, data-added, data-dissolve, data-still.
    for rule in [
        "[data-reveal] {",
        ":is(.task, .board-card)[data-new] {",
        "[data-added]",
        "input[data-dissolve] {",
        ".app[data-still]",
        ".task-text {",
        ".roll-out {",
    ] {
        assert!(css.contains(rule), "règle absente : {rule}");
    }
    // Chaque effet est coupé par les deux réglages « réduire les animations ».
    assert!(css.contains("@media (prefers-reduced-motion: reduce)"));
    assert!(css.contains(".app[data-motion=\"reduced\"] *"));
}

/// Page Tâches : le détail a sa tête de carte, et le titre de page est grand
/// (40 px au moins) avec l'interlettrage serré qui va avec.
#[tokio::test]
async fn la_page_taches_suit_le_langage_atelier() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    alice
        .post(
            "/tasks",
            &[("title", "Rendre le TP"), ("space_id", &ecole.to_string())],
        )
        .await;
    let id: i64 = sqlx::query_scalar("SELECT id FROM tasks")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let detail = alice.get(&format!("/tasks/{id}")).await;
    assert!(
        detail
            .body
            .contains("<header class=\"card-head\"><h2 id=\"details-title\">Détails</h2></header>")
    );

    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    let title = between(&css, "\n.page-head h1 {", "}").expect("titre de page");
    assert!(title.contains("clamp(40px") && title.contains("letter-spacing: -0.055em"));
    // Les colonnes sont numérotées comme les cartes du Dashboard.
    assert!(css.contains("counter-increment: col;"));
}

/// Page Notes : ligne de 44 px à flèche, actions au survol seulement, liens
/// du texte en pointillé, titre de l'éditeur en grand.
#[test]
fn les_notes_suivent_le_langage_atelier() {
    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    let row = between(&css, "\n.note-row {", "}").expect("ligne de note");
    assert!(row.contains("min-height: 44px"));
    assert!(css.contains(".note-row:hover::after {"));
    let actions = between(&css, "\n.note-actions {", "\n.note-group-title").expect("actions");
    assert!(actions.contains("@media (hover: hover)"));
    let link = between(&css, "\n.prose a {", "}").expect("lien du texte");
    assert!(link.contains("1px dotted"));
    let title = between(&css, "input.note-title[type=\"text\"] {", "}").expect("titre");
    assert!(title.contains("font-size: 48px") && title.contains("letter-spacing: -0.055em"));
}

/// Page Fichiers : lignes de 44 px, actions au survol seulement, titre d'un
/// fichier plafonné à 40 px, corbeille en carte à tête (« Éléments »).
#[tokio::test]
async fn les_fichiers_suivent_le_langage_atelier() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    let trash = alice.get("/files?dossier=corbeille").await;
    assert!(trash.body.contains("class=\"card trash-card\""));
    assert!(trash.body.contains(
        "<header class=\"card-head\"><h2 id=\"trash-title\">Éléments</h2><span class=\"chip-count\">0</span></header>"
    ));
    assert!(trash.body.contains("<p class=\"empty\">Rien ici.</p>"));

    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    let row = between(&css, "\n.file-row {", "}").expect("ligne de fichier");
    assert!(row.contains("min-height: 44px"));
    let actions = between(&css, "\n.file-actions {", "\n.crumbs").expect("actions");
    assert!(actions.contains("@media (hover: hover)"));
    let title = between(&css, "\n.file-view-title h1 {", "}").expect("titre du fichier");
    assert!(title.contains("clamp(28px, 4vw, 40px)"));
}
