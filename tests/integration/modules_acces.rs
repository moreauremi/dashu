//! Réglages › Modules, suite (étape 3b) : un module coupé par un compte est
//! aussi fermé dans l'API REST, le connecteur MCP, les écritures des pages,
//! la barre de commandes, la corbeille et les rappels. Les données restent ;
//! un autre compte n'est pas touché ; réactivé, tout revient.

use crate::common::{
    ALICE, API_TOKEN, BOB, Client, TestApp, between, device, fake_service, subscription,
};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

const T: Option<&str> = Some(API_TOKEN);

/// Jeton personnel du compte (Réglages › Connexions), valable pour l'API et `/mcp`.
async fn token(client: &mut Client) -> String {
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

async fn rest(app: &TestApp, path: &str) -> StatusCode {
    app.api(Method::GET, path, None, T).await.0
}

async fn rpc(app: &TestApp, token: &str, method: &str, params: Value) -> Value {
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let (status, body) = app.api(Method::POST, "/mcp", Some(body), Some(token)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["result"].clone()
}

async fn tool_names(app: &TestApp, token: &str) -> Vec<String> {
    let result = rpc(app, token, "tools/list", json!({})).await;
    result["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect()
}

async fn count(app: &TestApp, table: &str) -> i64 {
    sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table}"))
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn l_api_ferme_les_routes_d_un_module_coupe() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let bob_token = token(&mut app.logged_in(BOB).await).await;

    let (status, note) = app
        .api(
            Method::POST,
            "/api/v1/notes",
            Some(json!({ "title": "Cours", "space": "perso" })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let note_path = format!("/api/v1/notes/{}", note["id"]);

    // Une route par famille, avec le module qui la ferme.
    let routes = [
        ("notes", "/api/v1/notes"),
        ("notes", note_path.as_str()),
        ("tasks", "/api/v1/tasks"),
        ("files", "/api/v1/files"),
        ("files", "/api/v1/folders"),
        ("calendar", "/api/v1/calendar/sources"),
    ];
    for (_, path) in routes {
        assert_ne!(rest(&app, path).await, StatusCode::NOT_FOUND, "{path}");
    }

    for (module, _) in routes {
        alice
            .post(&format!("/settings/modules/{module}"), &[])
            .await;
    }
    // Un événement qui n'existe pas : le message dit que c'est le module.
    let paths = routes.iter().map(|(_, p)| *p).chain(["/api/v1/events/1"]);
    for path in paths {
        let (status, body) = app.api(Method::GET, path, None, T).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(body["error"].as_str().unwrap().contains("module coupé"));
    }
    // Le téléchargement aussi, l'écriture aussi, et les données restent en base.
    let (status, _) = app
        .api(Method::GET, &format!("{note_path}/download.md"), None, T)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app
        .api(
            Method::POST,
            "/api/v1/notes",
            Some(json!({ "title": "Piège", "space": "perso" })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(count(&app, "notes").await, 1);
    // Les autres routes d'Alice (espaces, réglages) restent ouvertes, et Bob
    // garde tout.
    assert_eq!(rest(&app, "/api/v1/spaces").await, StatusCode::OK);
    let (status, _) = app
        .api(Method::GET, "/api/v1/notes", None, Some(&bob_token))
        .await;
    assert_eq!(status, StatusCode::OK);

    // Réactivés : tout revient.
    for module in ["notes", "tasks", "files", "calendar"] {
        alice
            .post(&format!("/settings/modules/{module}"), &[("actif", "1")])
            .await;
    }
    assert_eq!(rest(&app, &note_path).await, StatusCode::OK);
    assert_eq!(rest(&app, "/api/v1/tasks").await, StatusCode::OK);
}

#[tokio::test]
async fn le_connecteur_mcp_cache_et_refuse_les_outils_d_un_module_coupe() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let token = token(&mut alice).await;
    let bob_token = token_of(&app, BOB).await;
    let call = |name: &'static str, arguments: Value| {
        let (app, token) = (&app, token.clone());
        async move {
            rpc(
                app,
                &token,
                "tools/call",
                json!({ "name": name, "arguments": arguments }),
            )
            .await
        }
    };

    let all = tool_names(&app, &token).await;
    for name in [
        "chercher_notes",
        "lister_taches",
        "lire_agenda",
        "lister_fichiers",
    ] {
        assert!(all.iter().any(|n| n == name), "{name}");
    }
    let made = call("creer_note", json!({ "title": "Cours", "space": "perso" })).await;
    assert_eq!(made["isError"], false, "{made}");

    alice.post("/settings/modules/notes", &[]).await;
    let names = tool_names(&app, &token).await;
    assert!(
        !names
            .iter()
            .any(|n| n.ends_with("_note") || n == "chercher_notes")
    );
    assert!(names.iter().any(|n| n == "lister_taches"));
    // Refusé à l'appel, comme les autres refus : un résultat d'outil en erreur.
    for (name, arguments) in [
        ("chercher_notes", json!({})),
        ("creer_note", json!({ "title": "Piège", "space": "perso" })),
        ("lire_note", json!({ "id": 1 })),
    ] {
        let result = call(name, arguments).await;
        assert_eq!(result["isError"], true, "{name}: {result}");
        assert!(
            result["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("module coupé")
        );
    }
    assert_eq!(count(&app, "notes").await, 1);
    // Les autres outils d'Alice marchent, et Bob garde les notes.
    assert_eq!(call("lister_taches", json!({})).await["isError"], false);
    assert!(
        tool_names(&app, &bob_token)
            .await
            .iter()
            .any(|n| n == "chercher_notes")
    );

    // Fichiers, Agenda, Tâches : leurs outils partent aussi.
    for module in ["files", "calendar", "tasks"] {
        alice
            .post(&format!("/settings/modules/{module}"), &[])
            .await;
    }
    let names = tool_names(&app, &token).await;
    for name in [
        "lister_fichiers",
        "convertir",
        "lire_agenda",
        "lister_taches",
        "creer_dossier",
    ] {
        assert!(!names.iter().any(|n| n == name), "{name}");
    }
    // Les espaces et les réglages ne dépendent d'aucun module.
    assert!(names.iter().any(|n| n == "lister_espaces"));

    for module in ["notes", "files", "calendar", "tasks"] {
        alice
            .post(&format!("/settings/modules/{module}"), &[("actif", "1")])
            .await;
    }
    assert_eq!(tool_names(&app, &token).await, all);
    assert_eq!(call("chercher_notes", json!({})).await["isError"], false);
}

async fn token_of(app: &TestApp, email: &str) -> String {
    token(&mut app.logged_in(email).await).await
}

#[tokio::test]
async fn les_ecritures_et_fragments_d_un_module_coupe_sont_fermes() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    alice.post("/settings/modules/tasks", &[]).await;

    assert_eq!(
        alice.get_fragment("/tasks").await.status,
        StatusCode::NOT_FOUND
    );
    let added = alice.post("/tasks", &[("title", "Piège")]).await;
    assert_eq!(added.status, StatusCode::NOT_FOUND);
    let quick = alice.post("/tasks/quick", &[("title", "Piège")]).await;
    assert_eq!(quick.status, StatusCode::NOT_FOUND);
    assert_eq!(count(&app, "tasks").await, 0);
    // Bob et les autres modules d'Alice : rien ne change.
    assert_eq!(bob.get_fragment("/tasks").await.status, StatusCode::OK);
    assert_eq!(
        alice.get_fragment("/files?type=notes").await.status,
        StatusCode::OK
    );
}

/// Notes et fichiers proposés par `/open réseau`.
async fn hits(alice: &mut Client) -> usize {
    let r = alice.get_fragment("/cmd/suggest?q=r%C3%A9seau").await;
    serde_json::from_str::<Value>(&r.body).unwrap()["items"]
        .as_array()
        .unwrap()
        .len()
}

#[tokio::test]
async fn la_barre_de_commandes_ne_propose_plus_un_module_coupe() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let perso = app.space_id(ALICE, "perso").await;
    let user = app.user_id(ALICE).await;
    sqlx::query("INSERT INTO notes (user_id, space_id, title, body_md, encrypted, created_at, updated_at) VALUES (?, ?, 'Réseau', 'vlan', 0, 0, 0)")
        .bind(user)
        .bind(perso)
        .execute(&app.state.db)
        .await
        .unwrap();
    app.seal_plain_notes().await;
    assert_eq!(hits(&mut alice).await, 1);

    alice.post("/settings/modules/notes", &[]).await;
    alice.post("/settings/modules/tasks", &[]).await;
    assert_eq!(hits(&mut alice).await, 0);
    let tree = alice.catalogue("/").await;
    for path in [
        &["search"][..],
        &["add", "note"],
        &["add", "task"],
        &["done"],
        &["undone"],
        &["delete"],
    ] {
        assert!(
            crate::common::command_node(&tree, path).is_null(),
            "{path:?}"
        );
    }
    assert!(!crate::common::command_node(&tree, &["add", "space"]).is_null());
    assert!(!crate::common::command_node(&tree, &["open"]).is_null());
    // Une ligne forgée est refusée, rien n'est créé.
    let r = alice.command("/add task Piège", "/").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(count(&app, "tasks").await, 0);

    alice.post("/settings/modules/files", &[]).await;
    assert!(crate::common::command_node(&alice.catalogue("/").await, &["open"]).is_null());
}

#[tokio::test]
async fn la_corbeille_ne_montre_ni_ne_restaure_un_module_coupe() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (_, note) = app
        .api(
            Method::POST,
            "/api/v1/notes",
            Some(json!({ "title": "Cours", "space": "perso" })),
            T,
        )
        .await;
    let (status, _) = app
        .api(
            Method::DELETE,
            &format!("/api/v1/notes/{}", note["id"]),
            None,
            T,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, listed) = app.api(Method::GET, "/api/v1/trash", None, T).await;
    assert_eq!(listed.as_array().unwrap().len(), 1);

    alice.post("/settings/modules/notes", &[]).await;
    let (_, listed) = app.api(Method::GET, "/api/v1/trash", None, T).await;
    assert!(listed.as_array().unwrap().is_empty());
    let restore = format!("/api/v1/trash/note/{}/restore", note["id"]);
    let (status, _) = app.api(Method::POST, &restore, None, T).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(count(&app, "notes").await, 1);

    alice
        .post("/settings/modules/notes", &[("actif", "1")])
        .await;
    let (status, _) = app.api(Method::POST, &restore, None, T).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn un_module_coupe_ne_rappelle_plus_rien() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (origin, got) = fake_service(&app).await;
    alice
        .post_json(
            "/settings/notifications/abonnement",
            &subscription(&format!("{origin}/alice"), &device()),
        )
        .await;
    let today = dashu::time::paris_date(dashu::time::now());
    let now = dashu::time::local_to_ts(today.and_hms_opt(12, 0, 0).unwrap(), dashu::time::PARIS);
    let user = app.user_id(ALICE).await;
    let perso = app.space_id(ALICE, "perso").await;
    sqlx::query("INSERT INTO tasks (user_id, space_id, title, due_date, created_at) VALUES (?, ?, 'Rendre le TP', ?, 0)")
        .bind(user)
        .bind(perso)
        .bind(today.format("%Y-%m-%d").to_string())
        .execute(&app.state.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO events (user_id, space_id, title, starts_at, ends_at, created_at, updated_at) VALUES (?, ?, 'Anglais', ?, ?, 0, 0)")
        .bind(user)
        .bind(perso)
        .bind(now + 600)
        .bind(now + 4200)
        .execute(&app.state.db)
        .await
        .unwrap();
    alice.post("/settings/modules/tasks", &[]).await;
    alice.post("/settings/modules/calendar", &[]).await;
    dashu::push::remind(&app.state, now).await.unwrap();
    assert!(got.lock().unwrap().is_empty());

    // Réactivés : les rappels partent (le rappel n'avait pas été marqué envoyé).
    alice
        .post("/settings/modules/tasks", &[("actif", "1")])
        .await;
    alice
        .post("/settings/modules/calendar", &[("actif", "1")])
        .await;
    dashu::push::remind(&app.state, now + 60).await.unwrap();
    assert_eq!(got.lock().unwrap().len(), 2);
}

/// Types de widgets posés dans la grille de la page.
fn widget_kinds(body: &str) -> Vec<String> {
    body.match_indices("class=\"card widget dw ")
        .map(|(at, _)| {
            between(&body[at..], "data-kind=\"", "\"")
                .unwrap()
                .to_string()
        })
        .collect()
}

/// Types de widgets que le catalogue propose d'ajouter.
fn catalog_kinds(body: &str) -> Vec<String> {
    body.match_indices("data-dash-option data-kind=\"")
        .map(|(at, _)| {
            between(&body[at..], "data-kind=\"", "\"")
                .unwrap()
                .to_string()
        })
        .collect()
}

#[tokio::test]
async fn les_widgets_d_un_module_coupe_disparaissent_du_dashboard() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let all = ["calendar", "courses", "tasks", "notes", "files"];
    let defaut = ["notes", "month", "files"];
    assert_eq!(widget_kinds(&alice.get("/").await.body), defaut);
    let tout = "calendar:2x3,courses:2x1,tasks:2x2,notes:2x1,files:2x1";
    alice.post("/dashboard/layout", &[("layout", tout)]).await;
    assert_eq!(widget_kinds(&alice.get("/").await.body), all);

    alice.post("/settings/modules/tasks", &[]).await;
    alice.post("/settings/modules/calendar", &[]).await;
    let page = alice.get("/").await;
    assert_eq!(widget_kinds(&page.body), ["notes", "files"]);
    // Ni affichés ni proposés ; « Réglages rapides » ne dépend d'aucun module.
    let proposed = catalog_kinds(&page.body);
    for gone in ["calendar", "courses", "tasks"] {
        assert!(!proposed.iter().any(|k| k == gone), "{gone}");
    }
    assert!(proposed.iter().any(|k| k == "settings"));
    // Le fragment du widget n'existe plus ; celui d'un module ouvert si.
    for gone in ["calendar", "courses", "tasks"] {
        let r = alice.get_fragment(&format!("/widgets/{gone}")).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{gone}");
    }
    assert_eq!(
        alice.get_fragment("/widgets/notes").await.status,
        StatusCode::OK
    );
    // La grille seule (rechargée après un ajout) suit aussi.
    let grid = alice.get_fragment("/dashboard/grid").await;
    assert_eq!(widget_kinds(&grid.body), ["notes", "files"]);

    // Enregistrer une disposition garde les widgets coupés dans l'espace.
    alice
        .post("/dashboard/layout", &[("layout", "files:1x1,notes:2x1")])
        .await;
    // « Disposition par défaut », un module coupé : tout revient, pas les seuls
    // widgets coupés.
    alice.post("/dashboard/layout", &[("layout", "")]).await;
    let page = alice.get("/").await;
    assert_eq!(widget_kinds(&page.body), ["notes", "files"]);
    alice.post("/dashboard/layout", &[("layout", tout)]).await;
    alice
        .post("/dashboard/layout", &[("layout", "files:1x1,notes:2x1")])
        .await;
    // L'API et le connecteur voient la même chose.
    let (_, api) = app
        .api(Method::GET, "/api/v1/spaces/perso/dashboard", None, T)
        .await;
    assert_eq!(api["layout"], "files:1x1,notes:2x1");
    let available: Vec<&str> = api["available"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k.as_str().unwrap())
        .collect();
    assert_eq!(
        available,
        [
            "notes",
            "files",
            "shares",
            "quick-note",
            "settings",
            "conversions"
        ]
    );

    // Bob n'est pas touché.
    let page = bob.get("/").await;
    assert_eq!(widget_kinds(&page.body), defaut);
    assert_eq!(
        bob.get_fragment("/widgets/tasks").await.status,
        StatusCode::OK
    );

    // Réactivés : les widgets reviennent là où ils étaient (le Mois, coupé
    // avec l'Agenda, était dans la disposition par défaut remplacée).
    alice
        .post("/settings/modules/tasks", &[("actif", "1")])
        .await;
    alice
        .post("/settings/modules/calendar", &[("actif", "1")])
        .await;
    let page = alice.get("/").await;
    assert_eq!(
        widget_kinds(&page.body),
        ["files", "notes", "calendar", "courses", "tasks", "month"]
    );
    assert_eq!(
        alice.get_fragment("/widgets/tasks").await.status,
        StatusCode::OK
    );
}
