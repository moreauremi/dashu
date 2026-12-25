//! Modèles de notes (SPEC, « Modèles de notes ») : trois modèles d'origine,
//! des modèles par compte, `#cours` et `#date` remplacés, note rapide
//! et `/add note %modèle` dans la barre de commandes.

use crate::commandes::course_now;
use crate::common::{ALICE, BOB, TestApp, command_node, hx_location};
use axum::http::StatusCode;

fn date() -> String {
    dashu::time::paris_date(dashu::time::now())
        .format("%d/%m/%Y")
        .to_string()
}

async fn note(app: &TestApp, id: &str) -> (String, String) {
    let id: i64 = id.trim_start_matches("/notes/").parse().unwrap();
    // Titre et texte chiffrés en base : lus déchiffrés.
    app.note_text(id).await
}

async fn count(app: &TestApp, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn les_trois_modeles_d_origine_sont_proposes() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let list = alice.get("/notes/modeles").await;
    for name in ["Cours", "Réunion", "Fiche E5"] {
        assert!(
            list.body
                .contains(&format!("name=\"name\" value=\"{name}\"")),
            "{name}"
        );
    }
    let fichiers = alice.get("/files?type=notes").await;
    assert!(fichiers.body.contains("href=\"/notes/modeles\""));
    let page = alice.get("/notes/modeles").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("## Contexte"));
    assert!(page.body.contains("## Preuves"));

    // Le titre est la première ligne, `#date` est remplacé, le reste est le texte.
    let created = alice
        .post("/notes/modeles/utiliser", &[("name", "Réunion")])
        .await;
    let (title, body) = note(&app, created.location()).await;
    assert_eq!(title, format!("Réunion du {}", date()));
    assert!(body.starts_with("## Participants"), "{body}");
    assert!(!body.contains("#date"));

    // Un nom inconnu : 404, rien n'est créé.
    let before = count(&app, "SELECT COUNT(*) FROM notes").await;
    let unknown = alice
        .post("/notes/modeles/utiliser", &[("name", "Inconnu")])
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    assert_eq!(count(&app, "SELECT COUNT(*) FROM notes").await, before);
}

#[tokio::test]
async fn le_modele_cours_demande_un_cours_en_cours() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let refused = alice
        .post("/notes/modeles/utiliser", &[("name", "Cours")])
        .await;
    assert_eq!(refused.location(), "/files?type=notes");
    assert!(
        alice
            .get("/files?type=notes")
            .await
            .body
            .contains("Aucun cours en ce moment")
    );
    assert_eq!(count(&app, "SELECT COUNT(*) FROM notes").await, 0);

    course_now(&app, "MATHS - DUPONT J. - Salle 12").await;
    let created = alice
        .post("/notes/modeles/utiliser", &[("name", "Cours")])
        .await;
    let (title, body) = note(&app, created.location()).await;
    assert_eq!(title, format!("MATHS du {}", date()));
    for section in ["## Notions", "## À retenir", "## Questions"] {
        assert!(body.contains(section), "{section}");
    }
}

#[tokio::test]
async fn les_modeles_du_compte_remplacent_ceux_d_origine() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;

    alice
        .post(
            "/notes/modeles",
            &[
                ("name", "TP réseau"),
                ("body_md", "# TP du #date\r\n\r\nÉtapes"),
            ],
        )
        .await;
    // Même nom, majuscules différentes : le modèle est remplacé, pas doublé.
    alice
        .post(
            "/notes/modeles",
            &[
                ("name", "tp RÉSEAU"),
                ("body_md", "# TP du #date\n\nÉtapes 2"),
            ],
        )
        .await;
    assert_eq!(count(&app, "SELECT COUNT(*) FROM note_templates").await, 1);
    let created = alice
        .post("/notes/modeles/utiliser", &[("name", "TP réseau")])
        .await;
    let (title, body) = note(&app, created.location()).await;
    assert_eq!(title, format!("TP du {}", date()));
    assert_eq!(body, "Étapes 2");

    // Un modèle de même nom qu'un modèle d'origine le remplace ; le supprimer le rend.
    alice
        .post(
            "/notes/modeles",
            &[("name", "Réunion"), ("body_md", "# Point\n\nOrdre du jour")],
        )
        .await;
    let created = alice
        .post("/notes/modeles/utiliser", &[("name", "Réunion")])
        .await;
    assert_eq!(note(&app, created.location()).await.0, "Point");
    alice
        .post("/notes/modeles/supprimer", &[("name", "Réunion")])
        .await;
    let created = alice
        .post("/notes/modeles/utiliser", &[("name", "Réunion")])
        .await;
    assert!(
        note(&app, created.location())
            .await
            .1
            .contains("## Participants")
    );

    // Bob ne voit ni n'utilise ni ne supprime les modèles d'Alice.
    assert!(!bob.get("/notes/modeles").await.body.contains("TP réseau"));
    let denied = bob
        .post("/notes/modeles/utiliser", &[("name", "TP réseau")])
        .await;
    assert_eq!(denied.status, StatusCode::NOT_FOUND);
    bob.post("/notes/modeles/supprimer", &[("name", "TP réseau")])
        .await;
    assert_eq!(count(&app, "SELECT COUNT(*) FROM note_templates").await, 1);

    // Validation : nom vide ou trop long, texte trop gros, trop de modèles.
    let long = "n".repeat(61);
    for (name, body) in [
        ("", "x".to_string()),
        (long.as_str(), "x".to_string()),
        ("Gros", "x".repeat(20_001)),
    ] {
        let bad = alice
            .post("/notes/modeles", &[("name", name), ("body_md", &body)])
            .await;
        assert_eq!(bad.status, StatusCode::BAD_REQUEST, "{name:.10}");
    }
    for n in 0..40 {
        alice
            .post(
                "/notes/modeles",
                &[("name", &format!("Modèle {n}")), ("body_md", "x")],
            )
            .await;
    }
    assert_eq!(count(&app, "SELECT COUNT(*) FROM note_templates").await, 30);
    // Un modèle existant reste modifiable à la limite.
    alice
        .post(
            "/notes/modeles",
            &[("name", "Modèle 0"), ("body_md", "nouveau")],
        )
        .await;
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM note_templates WHERE body_md = 'nouveau'"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn la_barre_cree_une_note_depuis_un_modele() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice
        .post(
            "/notes/modeles",
            &[
                ("name", "TP réseau"),
                ("body_md", "# TP du #date\n\nÉtapes"),
            ],
        )
        .await;

    // La complétion propose les modèles, mot de commande comme pour un espace.
    let tree = alice.catalogue("/").await;
    let node = command_node(&tree, &["add", "note"]);
    let values: Vec<&str> = node["arg"]["values"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["v"].as_str().unwrap())
        .collect();
    for word in ["%cours", "%reunion", "%fiche-e5", "%tp-reseau"] {
        assert!(values.contains(&word), "{word} : {values:?}");
    }
    assert!(node["arg"]["usage"].as_str().unwrap().contains("%modèle"));

    // Le titre du modèle, ou celui qu'on tape ; un début de mot suffit.
    let made = hx_location(&alice.command("/add note %tp-reseau", "/").await);
    let (title, body) = note(&app, made["path"].as_str().unwrap()).await;
    assert_eq!(
        (title.as_str(), body.as_str()),
        (&*format!("TP du {}", date()), "Étapes")
    );
    let made = hx_location(&alice.command("/add note Mon TP @ecole %tp", "/").await);
    let (title, body) = note(&app, made["path"].as_str().unwrap()).await;
    assert_eq!((title.as_str(), body.as_str()), ("Mon TP", "Étapes"));
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM notes n JOIN spaces s ON s.id = n.space_id WHERE s.slug = 'ecole'"
        )
        .await,
        1
    );

    // Refus : modèle inconnu, deux modèles, `#cours` hors d'un cours.
    let before = count(&app, "SELECT COUNT(*) FROM notes").await;
    let unknown = alice.command("/add note %inconnu", "/").await;
    assert_eq!(unknown.status, StatusCode::BAD_REQUEST);
    assert!(unknown.body.contains("Modèle inconnu"));
    let two = alice.command("/add note %cours %reunion", "/").await;
    assert!(two.body.contains("Un seul modèle"));
    let none = alice.command("/add note %cours", "/").await;
    assert!(none.body.contains("Aucun cours en ce moment"));
    assert_eq!(count(&app, "SELECT COUNT(*) FROM notes").await, before);

    // Pendant un cours : la matière et la date.
    course_now(&app, "MATHS - DUPONT J. - Salle 12").await;
    let made = hx_location(&alice.command("/add note %cours", "/").await);
    assert_eq!(
        note(&app, made["path"].as_str().unwrap()).await.0,
        format!("MATHS du {}", date())
    );
}
