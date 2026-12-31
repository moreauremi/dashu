//! Réunion, outil réservé et à l'essai (src/reunion.rs) : invisible sans
//! autorisation, et seul à ouvrir le micro et WebAssembly.

use crate::common::{ALICE, API_TOKEN, BOB, TestApp, command_node};
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const PAGES: &[&str] = &[
    "/reunion",
    "/e/entreprise/reunion",
    "/reunion/app/reunion.mjs",
    "/reunion/moteur-1/nemotron.onnx",
];

#[tokio::test]
async fn invisible_sans_autorisation() {
    let app = TestApp::new().await;
    std::fs::create_dir_all(&app.state.config.reunion_dir).unwrap();
    std::fs::write(app.state.config.reunion_dir.join("nemotron.onnx"), b"voix").unwrap();
    let mut bob = app.logged_in(BOB).await;
    let mut anonyme = app.client();
    let inexistante = bob.get("/nulle-part").await;
    for page in PAGES {
        let response = bob.get(page).await;
        assert_eq!(response.status, StatusCode::NOT_FOUND, "{page}");
        assert_eq!(response.body, inexistante.body, "{page}");
        assert_eq!(anonyme.get(page).await.status, StatusCode::NOT_FOUND);
    }
    let perso = app.space_id(BOB, "perso").await.to_string();
    let note = [("titre", "a"), ("texte", "b"), ("space_id", perso.as_str())];
    let refus = bob.post("/reunion/note", &note).await;
    assert_eq!(refus.status, StatusCode::NOT_FOUND);
    let refus = bob.post("/reunion/resume", &[("texte", "b")]).await;
    assert_eq!(refus.status, StatusCode::NOT_FOUND);
    // Ni menu, ni réglages, ni Plus, ni barre de commandes ne le nomment.
    for page in ["/", "/plus", "/settings/espaces", "/settings/outils"] {
        let corps = bob.get(page).await.body.to_lowercase();
        assert!(!corps.contains("/reunion"), "{page}");
    }
    // (« Réunion » est aussi un modèle de note, ouvert à tous : on regarde /go.)
    let arbre = bob.catalogue("/").await;
    let go = command_node(&arbre, &["go"])["children"].to_string();
    assert!(go.contains("notes") && !go.contains("réunion"), "{go}");
}

#[tokio::test]
async fn la_commande_suffit_et_la_note_est_rangee() {
    let app = TestApp::new().await;
    let (ok, _, err) = app.run_binary(&["tools", "grant", ALICE, "reunion"]);
    assert!(ok, "{err}");
    let mut alice = app.logged_in(ALICE).await;
    assert!(alice.get("/").await.body.contains("/reunion\""));

    // Le micro et WebAssembly : cette page seulement.
    let page = alice.get("/e/entreprise/reunion").await;
    assert_eq!(page.status, StatusCode::OK);
    let entete = |r: &crate::common::TestResponse, nom: &str| {
        r.headers
            .get(nom)
            .map(|v| v.to_str().unwrap().to_string())
            .unwrap_or_default()
    };
    assert!(entete(&page, "content-security-policy").contains("'wasm-unsafe-eval'"));
    assert!(entete(&page, "permissions-policy").contains("microphone=(self)"));
    let notes = alice.get("/notes").await;
    assert!(!entete(&notes, "content-security-policy").contains("wasm"));
    assert!(entete(&notes, "permissions-policy").contains("microphone=()"));
    // Un lien du menu recharge le document : sa CSP est la sienne.
    let boost = alice.get_boosted("/e/entreprise/reunion").await;
    assert_eq!(entete(&boost, "hx-redirect"), "/e/entreprise/reunion");

    // Le moteur : absent, puis servi tel quel ; jamais un autre nom.
    let moteur = "/reunion/moteur-1/nemotron.onnx";
    assert_eq!(alice.get(moteur).await.status, StatusCode::NOT_FOUND);
    let dossier = &app.state.config.reunion_dir;
    std::fs::create_dir_all(dossier).unwrap();
    std::fs::write(dossier.join("nemotron.onnx"), b"voix").unwrap();
    std::fs::write(dossier.join("autre.txt"), b"secret").unwrap();
    assert_eq!(alice.get(moteur).await.body, "voix");
    for autre in ["autre.txt", "..%2Fautre.txt"] {
        let r = alice.get(&format!("/reunion/moteur-1/{autre}")).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{autre}");
    }

    let entreprise = app.space_id(ALICE, "entreprise").await.to_string();
    let envoyer = |texte: &'static str, espace: String| {
        [
            ("titre", "Point du lundi".to_string()),
            ("texte", texte.to_string()),
            ("space_id", espace),
        ]
    };
    let form = envoyer("**Léa**\r\n\r\nBonjour.", entreprise.clone());
    let form: Vec<(&str, &str)> = form.iter().map(|(a, b)| (*a, b.as_str())).collect();
    let r = alice.post("/reunion/note", &form).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let url = serde_json::from_str::<serde_json::Value>(&r.body).unwrap()["url"]
        .as_str()
        .unwrap()
        .to_string();
    let id = url.strip_prefix("/e/entreprise/notes/").unwrap();
    let (_, note) = app
        .api(
            axum::http::Method::GET,
            &format!("/api/v1/notes/{id}"),
            None,
            Some(API_TOKEN),
        )
        .await;
    assert_eq!(note["title"], "Point du lundi");
    assert_eq!(note["body_md"], "**Léa**\n\nBonjour.");
    assert_eq!(note["tags"][0], "reunion");

    // Un texte vide, l'espace d'un autre : rien n'est créé.
    app.logged_in(BOB).await.get("/").await; // crée ses espaces
    let bob = app.space_id(BOB, "entreprise").await.to_string();
    for (texte, espace, attendu) in [
        (" ", entreprise, StatusCode::UNPROCESSABLE_ENTITY),
        ("a", bob, StatusCode::NOT_FOUND),
    ] {
        let form = envoyer(texte, espace);
        let form: Vec<(&str, &str)> = form.iter().map(|(a, b)| (*a, b.as_str())).collect();
        assert_eq!(alice.post("/reunion/note", &form).await.status, attendu);
    }
}

/// Un faux Anthropic : garde les demandes, rend toujours le même résumé.
async fn fausse_ia() -> (String, Arc<Mutex<Vec<Value>>>) {
    let vues = Arc::new(Mutex::new(Vec::new()));
    let garde = vues.clone();
    let routes = axum::Router::new().route(
        "/v1/messages",
        axum::routing::post(move |axum::Json(corps): axum::Json<Value>| async move {
            garde.lock().unwrap().push(corps);
            axum::Json(json!({
                "content": [{ "type": "text", "text": "## En bref\n\nLe budget. <script>x</script>![i](https://exemple.fr/i.png)" }],
                "stop_reason": "end_turn",
                "usage": { "input_tokens": 1, "output_tokens": 1 },
            }))
        }),
    );
    let ecoute = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", ecoute.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(ecoute, routes).await.unwrap() });
    (base, vues)
}

#[tokio::test]
async fn le_resume_part_a_la_demande_et_revient_nettoye() {
    let (base, vues) = fausse_ia().await;
    let app = TestApp::with_ai(&base).await;
    dashu::registry::grant(&app.state.db, ALICE, "reunion")
        .await
        .unwrap();
    let mut alice = app.logged_in(ALICE).await;

    // Vide ou trop long : rien ne part.
    let long = "mot ".repeat(70_000);
    for texte in [" ", long.as_str()] {
        let r = alice.post("/reunion/resume", &[("texte", texte)]).await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    assert!(vues.lock().unwrap().is_empty());

    let r = alice
        .post("/reunion/resume", &[("texte", "Léa : le budget.")])
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let rendu: Value = serde_json::from_str(&r.body).unwrap();
    let texte = rendu["texte"].as_str().unwrap();
    assert!(texte.contains("Haiku 5.5") && texte.contains("## En bref"));
    let html = rendu["html"].as_str().unwrap();
    assert!(html.contains("Le budget."), "{html}");
    assert!(
        !html.contains("<script") && !html.contains("<img"),
        "{html}"
    );
    let demande = vues.lock().unwrap()[0].clone();
    let envoye = demande["messages"][0]["content"].as_str().unwrap();
    assert_eq!(
        envoye,
        "<transcription>\nLéa : le budget.\n</transcription>"
    );

    // Au-delà de 20, plus rien ne part.
    let id = app.user_id(ALICE).await;
    while app.state.debit_resume.check_key(&id).is_ok() {}
    let r = alice.post("/reunion/resume", &[("texte", "encore")]).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(vues.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn sans_cle_le_resume_dit_quoi_faire() {
    let app = TestApp::with_ai_without_key("http://127.0.0.1:9").await;
    dashu::registry::grant(&app.state.db, ALICE, "reunion")
        .await
        .unwrap();
    let mut alice = app.logged_in(ALICE).await;
    let r = alice.post("/reunion/resume", &[("texte", "a")]).await;
    assert_eq!(r.status, StatusCode::BAD_GATEWAY);
    assert!(r.body.contains("ANTHROPIC_API_KEY"), "{}", r.body);
}
