//! L'onglet Notes n'existe plus : `/notes` mène à Fichiers, filtre « Notes »,
//! avec ses filtres et son espace ; le bandeau le dit une fois ; la barre du
//! téléphone montre Fichiers à la place de Notes, sans que l'API change ; là où
//! Fichiers est masqué ou coupé, les notes gardent leur liste.

use crate::common::{ALICE, API_TOKEN, BOB, Client, TestApp, between, note_id};
use axum::http::{Method, StatusCode};
use serde_json::json;

const BANDEAU: &str = "Tes notes sont ici maintenant";

async fn note(client: &mut Client, chemin: &str, titre: &str) -> i64 {
    let id = note_id(&client.post(chemin, &[]).await);
    client
        .post(
            &format!("/notes/{id}"),
            &[("title", titre), ("body_md", "zebre")],
        )
        .await;
    id
}

async fn dossier(app: &TestApp, client: &mut Client, slug: &str, nom: &str) -> i64 {
    let espace = app.space_id(ALICE, slug).await.to_string();
    client
        .post("/folders", &[("name", nom), ("space_id", &espace)])
        .await;
    sqlx::query_scalar("SELECT id FROM folders WHERE name = ?")
        .bind(nom)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn l_ancienne_adresse_garde_ses_filtres_et_son_espace() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let math = dossier(&app, &mut alice, "ecole", "Math").await;
    let dedans = note(
        &mut alice,
        &format!("/e/ecole/notes?dossier={math}"),
        "Dedans",
    )
    .await;
    note(&mut alice, "/e/ecole/notes", "Dehors").await;

    let vers = alice
        .get(&format!("/e/ecole/notes?dossier={math}&q=zebre&tag=a%26b"))
        .await;
    assert_eq!(vers.status, StatusCode::SEE_OTHER);
    assert_eq!(
        vers.location(),
        format!("/e/ecole/files?type=notes&q=zebre&tag=a%26b&dossier={math}")
    );
    // Un dossier d'un autre espace : Fichiers va dans le sien, filtres gardés.
    let ailleurs = alice
        .get(&format!("/e/entreprise/notes?dossier={math}&q=zebre"))
        .await;
    let ailleurs = alice.follow(ailleurs).await;
    assert_eq!(
        ailleurs.location(),
        format!("/e/ecole/files?dossier={math}&q=zebre&type=notes")
    );
    let page = alice.follow(ailleurs).await.body;
    assert!(page.contains(&format!("href=\"/notes/{dedans}\"")) && !page.contains("Dehors"));

    // Le dossier d'un autre compte : introuvable, comme dans Fichiers.
    let mut bob = app.logged_in(BOB).await;
    let vers = bob.get(&format!("/notes?dossier={math}")).await;
    assert_eq!(bob.follow(vers).await.status, StatusCode::NOT_FOUND);
    // Les autres adresses n'ont pas bougé.
    for chemin in ["/notes/new", "/notes/modeles", &format!("/notes/{dedans}")] {
        assert_eq!(alice.get(chemin).await.status, StatusCode::OK, "{chemin}");
    }
}

#[tokio::test]
async fn le_bandeau_se_montre_une_fois_a_qui_avait_des_notes() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    // Sans note, l'ancienne adresse n'annonce rien.
    let vers = alice.get("/notes").await;
    assert!(!alice.follow(vers).await.body.contains(BANDEAU));
    note(&mut alice, "/notes", "Une").await;
    // Fichiers ouvert directement non plus.
    assert!(!alice.get("/files?type=notes").await.body.contains(BANDEAU));

    let vers = alice.get("/notes").await;
    assert!(alice.follow(vers).await.body.contains(BANDEAU));
    assert!(!alice.get("/files?type=notes").await.body.contains(BANDEAU));
    // Une fois par compte : pas dans une autre session.
    let mut encore = app.logged_in(ALICE).await;
    let vers = encore.get("/notes").await;
    assert!(!encore.follow(vers).await.body.contains(BANDEAU));
    // La ligne qui le retient n'est pas un droit.
    let user = app.user_id(ALICE).await;
    let droits = dashu::registry::granted(&app.state.db, user).await.unwrap();
    assert!(droits.is_empty(), "{droits:?}");
}

fn barre(body: &str) -> Vec<String> {
    let nav = between(body, r#"class="tabbar glass""#, "</nav>").expect("barre");
    nav.split(r#"class="tab" href=""#)
        .skip(1)
        .filter_map(|item| item.split('"').next())
        .map(str::to_string)
        .collect()
}

#[tokio::test]
async fn la_barre_montre_fichiers_et_l_api_garde_notes() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let tabs = async || {
        app.api(Method::GET, "/api/v1/settings", None, Some(API_TOKEN))
            .await
            .1["mobile_tabs"]
            .clone()
    };
    // Par défaut : Fichiers sur le site, l'ancien choix pour l'app iPhone.
    assert_eq!(
        tabs().await,
        json!(["dashboard", "notes", "calendar", "tasks"])
    );
    let page = alice.get("/e/ecole/").await.body;
    assert_eq!(
        barre(&page),
        [
            "/e/ecole/",
            "/e/ecole/files",
            "/e/ecole/calendar?view=day",
            "/e/ecole/tasks"
        ]
    );
    // Une barre choisie : lue sans doublon, jamais réécrite.
    let (status, _) = app
        .api(
            Method::PATCH,
            "/api/v1/settings",
            Some(json!({ "mobile_tabs": ["notes", "tasks", "files"] })),
            Some(API_TOKEN),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let page = alice.get("/e/ecole/").await.body;
    assert_eq!(barre(&page), ["/e/ecole/files", "/e/ecole/tasks"]);
    let reglages = alice.get("/settings/barre").await.body;
    assert!(reglages.contains(r#"name="tab_files" checked"#));
    assert!(!reglages.contains(r#"name="tab_notes""#));
    assert_eq!(tabs().await, json!(["notes", "tasks", "files"]));
}

#[tokio::test]
async fn le_menu_n_a_plus_notes_et_ses_touches_menent_au_filtre() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/e/ecole/").await.body;
    assert!(!page.contains("data-tool=\"notes\""));
    assert!(page.contains(r#"<a href="/e/ecole/files?type=notes" data-key="g n" hidden></a>"#));
    // L'éditeur allume Fichiers.
    let id = note(&mut alice, "/e/ecole/notes", "Fiche").await;
    let page = alice.get(&format!("/notes/{id}")).await.body;
    let fichiers = between(&page, "href=\"/e/ecole/files\"", ">").unwrap();
    assert!(fichiers.contains("aria-current=\"page\""), "{fichiers}");

    // Notes coupé : ni touches, ni lien, et l'ancienne adresse répond 404.
    alice.post("/settings/modules/notes", &[]).await;
    let page = alice.get("/e/ecole/").await.body;
    assert!(!page.contains("data-key=\"g n\"") && !page.contains("type=notes"));
    assert_eq!(alice.get("/notes").await.status, StatusCode::NOT_FOUND);
}

/// Fichiers masqué dans l'espace, coupé pour le compte, ou pas installé : la
/// liste des notes reste, sans aucun fichier.
#[tokio::test]
async fn sans_fichiers_les_notes_gardent_leur_liste() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    dossier(&app, &mut alice, "ecole", "Math").await;
    alice.get("/e/ecole/").await;
    alice.upload("zebre.pdf", b"%PDF").await;
    let id = note(&mut alice, "/e/ecole/notes", "Fiche").await;

    // Fichiers affiché : un filtre ou une recherche garde l'envoi et les trois types.
    for adresse in [
        "/e/ecole/files",
        "/e/ecole/files?type=notes",
        "/e/ecole/files?q=zebre",
    ] {
        let page = alice.get(adresse).await.body;
        assert!(page.contains("data-upload-input"), "{adresse}");
        if adresse.contains('?') {
            assert!(page.contains("type=fichiers"), "{adresse}");
        }
    }

    for coupe in [
        format!("/settings/spaces/{ecole}/tools/files"),
        "/settings/modules/files".to_string(),
    ] {
        alice.post(&coupe, &[]).await;
        let accueil = alice.get("/e/ecole/").await.body;
        assert!(accueil.contains("href=\"/e/ecole/notes\""), "{coupe}");
        assert!(!accueil.contains("data-tool=\"files\""), "{coupe}");
        let vers = alice.get("/e/ecole/notes").await;
        let page = alice.follow(vers).await;
        assert_eq!(page.status, StatusCode::OK, "{coupe}");
        assert!(page.body.contains(&format!("href=\"/notes/{id}\"")));
        assert!(!page.body.contains("zebre.pdf") && !page.body.contains(BANDEAU));
        assert!(!page.body.contains("data-upload-input"), "{coupe}");
        for adresse in ["/e/ecole/files", "/e/ecole/files?q=zebre"] {
            let page = alice.get(adresse).await.body;
            assert!(page.contains("Fiche") && !page.contains("zebre.pdf"));
            // Ni envoi, ni choix entre notes et fichiers.
            assert!(!page.contains("data-upload-input"), "{adresse}");
            assert!(!page.contains("type=fichiers"), "{adresse}");
        }
    }
    // Coupé : le reste de Fichiers n'existe plus, et la page n'y mène pas.
    let page = alice.get("/e/ecole/files").await.body;
    assert!(!page.contains("action=\"/folders") && !page.contains("dossier=temporaire"));
    assert_eq!(
        alice.get("/files/trash").await.status,
        StatusCode::NOT_FOUND
    );
    // Notes coupé aussi : plus rien.
    alice.post("/settings/modules/notes", &[]).await;
    assert_eq!(
        alice.get("/e/ecole/files").await.status,
        StatusCode::NOT_FOUND
    );

    let app = TestApp::without_files().await;
    let mut alice = app.logged_in(ALICE).await;
    note(&mut alice, "/notes", "Seule").await;
    let page = alice.get("/files?type=notes").await.body;
    assert!(page.contains("Seule") && page.contains("pas activés"));
}

#[tokio::test]
async fn le_retour_d_une_note_mene_a_son_dossier() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let math = dossier(&app, &mut alice, "ecole", "Math").await;
    let id = note(
        &mut alice,
        &format!("/e/ecole/notes?dossier={math}"),
        "Fiche",
    )
    .await;
    let page = alice.get(&format!("/e/ecole/notes/{id}")).await.body;
    assert!(page.contains(&format!(
        "href=\"/e/ecole/files?dossier={math}\" data-retour"
    )));
    // Ouverte sur place depuis Perso : on y reste.
    let page = alice.get(&format!("/e/perso/notes/{id}")).await.body;
    assert!(page.contains("href=\"/files?dossier=racine\" data-retour"));
}
