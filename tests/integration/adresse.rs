//! L'espace dans l'adresse : `/e/<slug>/…`, l'espace de l'onglet sur chaque
//! requête htmx, et les redirections qui le gardent (SPEC, espaces et
//! outils, C).

use crate::common::{ALICE, BOB, TestApp};
use axum::http::StatusCode;

/// Crée une note dans l'espace actif, avec ce titre ; renvoie son adresse.
async fn note(client: &mut crate::common::Client, title: &str) -> String {
    let created = client.post("/notes", &[]).await;
    let path = created.location().to_string();
    client
        .post(&path, &[("title", title), ("body_md", "contenu")])
        .await;
    path
}

#[tokio::test]
async fn une_adresse_ouvre_son_espace() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.post("/space", &[("slug", "ecole")]).await;
    note(&mut alice, "Cours de réseau").await;
    alice.post("/space", &[("slug", "entreprise")]).await;

    // La session est sur Entreprise ; l'adresse demande École.
    let page = alice.get("/e/ecole/files?type=notes").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body
            .contains("<title>Fichiers · École · Survol</title>")
    );
    assert!(page.body.contains("Cours de réseau"));
    // Les liens de la page gardent l'espace, et htmx le joint à ses requêtes.
    assert!(page.body.contains("href=\"/e/ecole/files\""));
    assert!(page.body.contains("href=\"/e/ecole/\""));
    assert!(page.body.contains("\"X-Espace\":\"ecole\""));
    // L'adresse devient le dernier espace utilisé.
    assert!(
        alice
            .get("/files?type=notes")
            .await
            .body
            .contains("Fichiers · École")
    );

    // Le dashboard, avec ou sans barre finale.
    for path in ["/e/entreprise/", "/e/entreprise"] {
        let page = alice.get(path).await;
        assert!(page.body.contains("<title>Accueil · Entreprise"), "{path}");
    }

    // Un espace inconnu, ou celui d'un autre compte : introuvable.
    let mut bob = app.logged_in(BOB).await;
    bob.post(
        "/settings/spaces",
        &[("name", "Sport"), ("color", "teal"), ("icon", "dumbbell")],
    )
    .await;
    assert_eq!(
        alice.get("/e/sport/files?type=notes").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(alice.get("/e/inconnu/").await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        bob.get("/e/sport/files?type=notes").await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn chaque_onglet_garde_son_espace() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    alice
        .post(
            "/tasks",
            &[("title", "Rendre le TP"), ("space_id", &ecole.to_string())],
        )
        .await;
    // Un autre onglet est passé sur Entreprise : c'est la session.
    alice.post("/space", &[("slug", "entreprise")]).await;

    // Le widget de l'onglet resté sur École suit son en-tête.
    let widget = alice
        .with_header("x-espace", "ecole")
        .get_fragment("/widgets/tasks")
        .await;
    assert!(widget.body.contains("Rendre le TP"));
    let widget = alice.get_fragment("/widgets/tasks").await;
    assert!(!widget.body.contains("Rendre le TP"));
    // Un en-tête qui ne désigne aucun espace du compte est ignoré.
    let widget = alice
        .with_header("x-espace", "sport")
        .get_fragment("/widgets/tasks")
        .await;
    assert_eq!(widget.status, StatusCode::OK);

    // Un lien sans préfixe suivi par htmx : l'historique garde l'espace.
    let page = alice
        .with_header("x-espace", "ecole")
        .get_boosted("/files?type=notes")
        .await;
    assert_eq!(page.header("hx-push-url"), "/e/ecole/files?type=notes");
    // Page inchangée (304, ETag) : l'historique garde aussi l'espace. La page
    // ci-dessus a consommé un message flash : on part de la suivante.
    let page = alice
        .with_header("x-espace", "ecole")
        .get_boosted("/files?type=notes")
        .await;
    let etag = page.header("etag").to_string();
    assert!(!etag.is_empty());
    let encore = alice
        .with_header("x-espace", "ecole")
        .with_header("if-none-match", &etag)
        .get_boosted("/files?type=notes")
        .await;
    assert_eq!(encore.status, StatusCode::NOT_MODIFIED);
    assert_eq!(encore.header("hx-push-url"), "/e/ecole/files?type=notes");
}

#[tokio::test]
async fn les_redirections_gardent_l_espace() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.post("/space", &[("slug", "ecole")]).await;
    let path = note(&mut alice, "Brouillon").await;

    // Supprimer la note depuis un onglet sur École : retour aux notes d'École.
    let deleted = alice
        .with_header("x-espace", "ecole")
        .post(&format!("{path}/delete"), &[])
        .await;
    assert_eq!(deleted.location(), "/e/ecole/files?type=notes");
    // Sans espace d'onglet (formulaire classique), l'adresse ne change pas.
    let path = note(&mut alice, "Autre").await;
    let deleted = alice.post(&format!("{path}/delete"), &[]).await;
    assert_eq!(deleted.location(), "/files?type=notes");

    // Changer d'espace : l'adresse du nouvel espace, même page.
    let switched = alice
        .post("/space", &[("slug", "entreprise"), ("next", "/files")])
        .await;
    assert_eq!(switched.location(), "/e/entreprise/files");
    let switched = alice
        .post("/space", &[("slug", "perso"), ("next", "/notes/12")])
        .await;
    assert_eq!(switched.location(), "/e/perso/files?type=notes");
    let switched = alice
        .post("/space", &[("slug", "perso"), ("next", "/settings")])
        .await;
    assert_eq!(switched.location(), "/settings");
}

#[tokio::test]
async fn une_note_s_ouvre_dans_son_espace() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.post("/space", &[("slug", "ecole")]).await;
    let path = note(&mut alice, "Cours de réseau").await;
    alice.post("/space", &[("slug", "perso")]).await;

    // Depuis Perso, la vue d'ensemble : sur place, marquée École.
    let here = alice.get(&path).await;
    assert_eq!(here.status, StatusCode::OK);
    assert!(here.body.contains("Cours de réseau"));
    assert!(here.body.contains("\"X-Espace\":\"perso\""));
    // Depuis un autre espace (ou /open), à l'adresse de son espace.
    let opened = alice.get(&format!("/e/entreprise{path}")).await;
    assert_eq!(opened.location(), format!("/e/ecole{path}"));
    let page = alice.follow(opened).await;
    assert!(page.body.contains("data-accent=\"blue\""));
    assert!(page.body.contains("Cours de réseau"));
}

/// Un fichier d'un autre espace s'ouvre sur place depuis Perso, avec sa
/// pastille ; le rappel « Perso » au-dessus du titre est alors masqué.
#[tokio::test]
async fn un_fichier_s_ouvre_depuis_perso() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let start = alice.start_upload_in("cours.txt", 5, ecole).await;
    assert_eq!(start.status, StatusCode::CREATED, "{}", start.body);
    let done = alice.put_chunk(&start.body, 0, b"cours", true).await;
    assert_eq!(done.status, StatusCode::CREATED, "{}", done.body);
    let id: i64 = sqlx::query_scalar("SELECT id FROM files WHERE name = 'cours.txt'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    alice.post("/space", &[("slug", "perso")]).await;

    let page = alice.get(&format!("/files/{id}")).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("class=\"space-of\""));
    assert!(page.body.contains("École"));
    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    assert!(css.contains(".main:has(.file-view-head .space-of) > .space-kicker"));
}
