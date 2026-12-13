//! Bascule entre les comptes de l'atelier (SPEC, « dashu — Bascule entre les
//! comptes de l'atelier ») : le bouton de l'onglet Quota, la confirmation,
//! le `POST` réservé à la session web d'un administrateur (jeton CSRF), les
//! plafonds, la lecture par l'hôte (une fois) et la notification du
//! résultat. Jamais par un jeton : ni l'API, ni le MCP, ni Hermès.

use std::time::Duration;

use crate::common::*;
use axum::Json;
use axum::http::{Method, StatusCode};
use dashu::time;
use dashu::validation::bascule::{self, Demande};
use dashu::validation::cli::executer;
use serde_json::{Value, json};

const TOKEN: &str = "mem_0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// Un faux service de la mémoire : le même quota à toute requête.
async fn service_memoire() -> String {
    let now = time::now();
    let fenetre = json!({ "pourcentage": 40.0, "resets_at": now + 3600, "releve_at": now - 30 });
    let quota = json!({
        "comptes": [
            { "compte": "compte1", "five_hour": fenetre },
            { "compte": "compte2", "five_hour": fenetre }
        ],
        "alerte": null
    });
    let router = axum::Router::new().fallback(axum::routing::get(move || {
        let quota = quota.clone();
        async move { Json(quota) }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    base
}

/// L'application reliée au faux service ; Alice (administratrice) et Bob
/// ont tous deux l'outil Mémoire, affiché dans l'espace actif.
async fn app() -> TestApp {
    let base = service_memoire().await;
    let app = TestApp::with_memoire(&base, TOKEN, Duration::from_millis(1500)).await;
    for email in [ALICE, BOB] {
        dashu::registry::grant(&app.state.db, email, "memoire")
            .await
            .unwrap();
        let mut client = app.logged_in(email).await;
        for slug in ["perso", "ecole", "taff"] {
            let id = app.space_id(email, slug).await;
            client
                .post(
                    &format!("/settings/spaces/{id}/tools/memoire"),
                    &[("shown", "1")],
                )
                .await;
        }
    }
    app
}

async fn lignes(app: &TestApp) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM bascules")
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Une commande de `dashu validation`, comme le fait `dashu-validation`.
async fn cli(app: &TestApp, args: &[&str], input: &[u8], now: i64) -> Result<String, String> {
    let mut out = Vec::new();
    executer(&app.state.db, args, &mut &input[..], &mut out, now)
        .await
        .map(|()| String::from_utf8(out).unwrap())
        .map_err(|e| format!("{e:#}"))
}

#[tokio::test]
async fn bouton_et_confirmation_pour_l_administrateur_seulement() {
    let app = app().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/memoire/quota").await;
    assert_eq!(page.status, StatusCode::OK);
    for vers in ["compte1", "compte2"] {
        assert!(
            page.body
                .contains(&format!(r#"href="/memoire/bascule?vers={vers}""#)),
            "bouton vers {vers}"
        );
    }
    let confirmation = alice.get("/memoire/bascule?vers=compte2").await;
    assert_eq!(confirmation.status, StatusCode::OK);
    assert!(confirmation.body.contains(r#"action="/memoire/bascule""#));
    assert!(confirmation.body.contains(r#"name="vers" value="compte2""#));
    assert!(confirmation.body.contains("Chat (2)"));
    // Ouvrir la confirmation ne range rien.
    assert_eq!(lignes(&app).await, 0);
    // Un autre compte que compte1 ou compte2 : 404, comme une adresse inconnue.
    for vers in ["compte3", "compte1%3B%20rm", "", "%24(id)"] {
        let response = alice.get(&format!("/memoire/bascule?vers={vers}")).await;
        assert_eq!(response.status, StatusCode::NOT_FOUND, "{vers}");
        let response = alice.post("/memoire/bascule", &[("vers", vers)]).await;
        assert_eq!(response.status, StatusCode::NOT_FOUND, "{vers}");
    }

    // Bob a l'outil, mais n'est pas administrateur : ni bouton, ni page, ni POST.
    let mut bob = app.logged_in(BOB).await;
    let page = bob.get("/memoire/quota").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.body.contains("/memoire/bascule"));
    assert_eq!(
        bob.get("/memoire/bascule?vers=compte2").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        bob.post("/memoire/bascule", &[("vers", "compte2")])
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    // Sans session : 404 aussi.
    let mut anonyme = app.client();
    assert_eq!(
        anonyme.get("/memoire/bascule?vers=compte2").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(lignes(&app).await, 0);
}

#[tokio::test]
async fn post_avec_csrf_seulement_puis_plafond_de_dix_minutes() {
    let app = app().await;
    let mut alice = app.logged_in(ALICE).await;
    let refus = alice
        .post_without_csrf("/memoire/bascule", &[("vers", "compte2")])
        .await;
    assert_eq!(refus.status, StatusCode::FORBIDDEN);
    assert_eq!(lignes(&app).await, 0);

    let response = alice.post("/memoire/bascule", &[("vers", "compte2")]).await;
    assert_eq!(response.status, StatusCode::SEE_OTHER, "{}", response.body);
    assert_eq!(response.location(), "/memoire/quota");
    let page = alice.follow(response).await;
    assert!(
        page.body.contains("Bascule vers compte2 demandée"),
        "{}",
        page.body
    );
    let (vers, statut): (String, String) = sqlx::query_as("SELECT vers, statut FROM bascules")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!((vers.as_str(), statut.as_str()), ("compte2", "attente"));

    // Un second clic tout de suite : refusé, rien de rangé.
    let response = alice.post("/memoire/bascule", &[("vers", "compte1")]).await;
    let page = alice.follow(response).await;
    assert!(
        page.body.contains("une seule toutes les 10 minutes"),
        "{}",
        page.body
    );
    assert_eq!(lignes(&app).await, 1);
}

/// Crée un jeton personnel depuis Réglages › Connexions.
async fn jeton_personnel(client: &mut Client) -> String {
    let response = client
        .post("/settings/tokens", &[("name", "Claude"), ("duree", "90")])
        .await;
    between(
        &response.body,
        "id=\"new-token\" type=\"text\" value=\"",
        "\"",
    )
    .expect("jeton affiché à sa création")
    .to_string()
}

#[tokio::test]
async fn jamais_par_un_jeton_ni_l_api_ni_le_mcp() {
    let app = app().await;
    let mut alice = app.logged_in(ALICE).await;
    let personnel = jeton_personnel(&mut alice).await;
    let corps = json!({ "vers": "compte2" });
    for jeton in [API_TOKEN, personnel.as_str()] {
        // La page web, avec un jeton Bearer et sans session : refusée (le
        // jeton CSRF manque, 403), et 404 pour la confirmation.
        let bearer = format!("Bearer {jeton}");
        let entetes = [
            ("authorization", bearer.as_str()),
            ("content-type", "application/x-www-form-urlencoded"),
        ];
        let response = app
            .raw_request(
                Method::POST,
                "/memoire/bascule",
                &entetes,
                b"vers=compte2".to_vec(),
            )
            .await;
        assert!(
            matches!(
                response.status,
                StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
            ),
            "POST /memoire/bascule par jeton : {}",
            response.status
        );
        let response = app
            .raw_request(
                Method::GET,
                "/memoire/bascule?vers=compte2",
                &entetes,
                Vec::new(),
            )
            .await;
        assert_eq!(response.status, StatusCode::NOT_FOUND);
        // L'API n'a aucune route de bascule.
        for chemin in [
            "/api/v1/bascule",
            "/api/v1/bascules",
            "/api/v1/memoire/bascule",
            "/api/v1/atelier/bascule",
        ] {
            let response = app
                .raw_request(
                    Method::POST,
                    chemin,
                    &[
                        ("authorization", bearer.as_str()),
                        ("content-type", "application/json"),
                    ],
                    corps.to_string().into_bytes(),
                )
                .await;
            assert_eq!(response.status, StatusCode::NOT_FOUND, "{chemin}");
        }
    }
    // Le MCP n'a aucun outil de bascule, et un appel inventé est refusé.
    let t = Some(personnel.as_str());
    let (_, body) = app
        .api(
            Method::POST,
            "/mcp",
            Some(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} })),
            t,
        )
        .await;
    let outils: Vec<&str> = body["result"]["tools"]
        .as_array()
        .expect("tools/list")
        .iter()
        .map(|o| o["name"].as_str().unwrap())
        .collect();
    assert!(!outils.is_empty());
    assert!(
        outils
            .iter()
            .all(|n| !n.contains("bascul") && !n.contains("compte")),
        "{outils:?}"
    );
    let (_, body) = app
        .api(
            Method::POST,
            "/mcp",
            Some(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                         "params": { "name": "basculer", "arguments": { "vers": "compte2" } } })),
            t,
        )
        .await;
    assert!(
        body["error"].is_object() || body["result"]["isError"] == json!(true),
        "{body}"
    );
    assert_eq!(lignes(&app).await, 0);
}

#[tokio::test]
async fn plafonds_dix_minutes_et_six_par_jour() {
    let app = app().await;
    let db = &app.state.db;
    let t0 = time::now() - 2 * 86_400;
    assert_eq!(
        bascule::demander(db, "compte1", t0).await.unwrap(),
        Demande::Deposee
    );
    assert_eq!(
        bascule::demander(db, "compte2", t0 + 599).await.unwrap(),
        Demande::TropTot
    );
    for i in 1..6 {
        assert_eq!(
            bascule::demander(db, "compte2", t0 + i * 600)
                .await
                .unwrap(),
            Demande::Deposee,
            "{i}"
        );
    }
    // 6 dans les 24 heures : la 7e est refusée, même 10 minutes après.
    assert_eq!(
        bascule::demander(db, "compte1", t0 + 6 * 600)
            .await
            .unwrap(),
        Demande::Plafond
    );
    // 24 heures après la première, une place se libère.
    assert_eq!(
        bascule::demander(db, "compte1", t0 + 86_400 + 1)
            .await
            .unwrap(),
        Demande::Deposee
    );
    assert!(
        bascule::demander(db, "compte3", t0 + 3 * 86_400)
            .await
            .is_err()
    );
    assert_eq!(lignes(&app).await, 7);
}

fn nombre(got: &Got) -> usize {
    got.lock().unwrap().len()
}

#[tokio::test]
async fn l_hote_lit_le_souhait_une_fois_puis_depose_le_resultat_notifie() {
    let app = app().await;
    let now = time::now();
    // Rien à lire : rien sur la sortie.
    assert_eq!(cli(&app, &["bascule-lire"], b"", now).await.unwrap(), "");

    assert_eq!(
        bascule::demander(&app.state.db, "compte2", now - 10)
            .await
            .unwrap(),
        Demande::Deposee
    );
    assert_eq!(
        cli(&app, &["bascule-lire"], b"", now).await.unwrap(),
        format!("compte2 {}\n", now - 10)
    );
    // Une seule fois.
    assert_eq!(cli(&app, &["bascule-lire"], b"", now).await.unwrap(), "");
    assert!(cli(&app, &["bascule-lire", "x"], b"", now).await.is_err());

    // Le résultat : faite ou refusee seulement, texte borné, une seule fois.
    assert!(
        cli(&app, &["bascule-resultat", "echouee"], b"x", now)
            .await
            .is_err()
    );
    assert!(
        cli(&app, &["bascule-resultat", "faite"], &[b'a'; 513], now)
            .await
            .is_err()
    );
    cli(
        &app,
        &["bascule-resultat", "faite"],
        b"compte2\nred\x1b[0m\xe2\x80\xaemarre",
        now,
    )
    .await
    .unwrap();
    assert!(
        cli(&app, &["bascule-resultat", "faite"], b"", now)
            .await
            .is_err()
    );
    let texte: String = sqlx::query_scalar("SELECT resultat FROM bascules")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(texte, "compte2 red[0mmarre");

    // Notifié une fois, à l'administratrice.
    let mut alice = app.logged_in(ALICE).await;
    let (origin, got) = fake_service(&app).await;
    let mut phone = device();
    alice
        .post_json(
            "/settings/notifications/abonnement",
            &subscription(&format!("{origin}/push"), &phone),
        )
        .await;
    dashu::push::remind(&app.state, now).await.unwrap();
    dashu::push::remind(&app.state, now + 60).await.unwrap();
    assert_eq!(nombre(&got), 1);
    let message: Value = decrypt(&mut phone, &got.lock().unwrap()[0].2);
    assert_eq!(message["title"], "Bascule faite");
    assert_eq!(message["body"], "compte2 red[0mmarre");
}

#[tokio::test]
async fn un_souhait_trop_vieux_n_est_jamais_rendu_et_un_refus_est_notifie() {
    let app = app().await;
    let now = time::now();
    // Plus de 5 minutes, et plus de 10 (sinon le plafond refuse la suivante).
    assert_eq!(
        bascule::demander(&app.state.db, "compte1", now - 700)
            .await
            .unwrap(),
        Demande::Deposee
    );
    assert_eq!(cli(&app, &["bascule-lire"], b"", now).await.unwrap(), "");
    let statut: String = sqlx::query_scalar("SELECT statut FROM bascules")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(statut, "expiree");
    // Rien de lu : aucun résultat accepté.
    assert!(
        cli(&app, &["bascule-resultat", "refusee"], b"x", now)
            .await
            .is_err()
    );

    assert_eq!(
        bascule::demander(&app.state.db, "compte1", now - 5)
            .await
            .unwrap(),
        Demande::Deposee
    );
    assert_eq!(
        cli(&app, &["bascule-lire"], b"", now).await.unwrap(),
        format!("compte1 {}\n", now - 5)
    );
    cli(
        &app,
        &["bascule-resultat", "refusee"],
        b"la session de compte1 a travaille il y a moins de 10 minutes",
        now,
    )
    .await
    .unwrap();
    let mut alice = app.logged_in(ALICE).await;
    let (origin, got) = fake_service(&app).await;
    let mut phone = device();
    alice
        .post_json(
            "/settings/notifications/abonnement",
            &subscription(&format!("{origin}/push"), &phone),
        )
        .await;
    dashu::push::remind(&app.state, now).await.unwrap();
    assert_eq!(nombre(&got), 1);
    let message: Value = decrypt(&mut phone, &got.lock().unwrap()[0].2);
    assert_eq!(message["title"], "Bascule refusée");
    assert_eq!(
        message["body"],
        "la session de compte1 a travaille il y a moins de 10 minutes"
    );
}
