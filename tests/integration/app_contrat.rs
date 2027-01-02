//! Lot S2 de l'app iPhone : les routes et champs que l'app ajoute à l'API
//! (sous-tâches, `due_date: null`, `done_at`, `revision` des notes, vignettes,
//! `GET /moi`), et le **contrat** : chaque JSON d'essai de l'app
//! (`ios/SurvolKit/Sources/SurvolKit/Essai/`) a les mêmes champs, aux mêmes
//! types, que la vraie réponse du serveur. Si l'un des deux change, le test échoue.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use crate::common::{ALICE, API_TOKEN, BOB, Client, TestApp, between};
use axum::http::{Method, StatusCode};
use dashu::time;
use dashu::tools::{self, worker};
use serde_json::{Value, json};

const T: Option<&str> = Some(API_TOKEN);

async fn creer_tache(app: &TestApp, corps: Value) -> Value {
    let (status, tache) = app.api(Method::POST, "/api/v1/tasks", Some(corps), T).await;
    assert_eq!(status, StatusCode::CREATED, "{tache}");
    tache
}

async fn creer_note(app: &TestApp, corps: Value) -> Value {
    let (status, note) = app.api(Method::POST, "/api/v1/notes", Some(corps), T).await;
    assert_eq!(status, StatusCode::CREATED, "{note}");
    note
}

// ---------------------------------------------------------------------
// Sous-tâches
// ---------------------------------------------------------------------

#[tokio::test]
async fn sous_taches_ajouter_modifier_supprimer() {
    let app = TestApp::new().await;
    let tache = creer_tache(&app, json!({ "title": "Maquette", "space": "ecole" })).await;
    let id = tache["id"].as_i64().unwrap();
    let items = format!("/api/v1/tasks/{id}/items");

    // Ajouter : 201 et la tâche entière, dans l'ordre.
    let (status, rendue) = app
        .api(
            Method::POST,
            &items,
            Some(json!({ "title": "  Câbler  " })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{rendue}");
    assert_eq!(rendue["id"], id);
    assert_eq!(rendue["items"][0]["title"], "Câbler");
    assert_eq!(rendue["items"][0]["done"], false);
    let (_, rendue) = app
        .api(Method::POST, &items, Some(json!({ "title": "Tester" })), T)
        .await;
    let premier = rendue["items"][0]["id"].as_i64().unwrap();
    let second = rendue["items"][1]["id"].as_i64().unwrap();
    assert_eq!(rendue["items"][1]["title"], "Tester");

    // Cocher, renommer, ne changer que l'un des deux.
    let (status, rendue) = app
        .api(
            Method::PATCH,
            &format!("{items}/{premier}"),
            Some(json!({ "done": true })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{rendue}");
    assert_eq!(rendue["items"][0]["done"], true);
    assert_eq!(rendue["items"][0]["title"], "Câbler");
    let (_, rendue) = app
        .api(
            Method::PATCH,
            &format!("{items}/{second}"),
            Some(json!({ "title": "Tester le réseau" })),
            T,
        )
        .await;
    assert_eq!(rendue["items"][1]["title"], "Tester le réseau");
    assert_eq!(rendue["items"][1]["done"], false);

    // Mêmes refus que le site : vide, trop long, 50 au plus.
    for corps in [
        json!({ "title": "   " }),
        json!({ "title": "x".repeat(201) }),
    ] {
        let (status, refus) = app.api(Method::POST, &items, Some(corps), T).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refus}");
    }
    let (status, _) = app
        .api(
            Method::PATCH,
            &format!("{items}/{premier}"),
            Some(json!({ "title": "" })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    for n in 3..=50 {
        let (status, _) = app
            .api(
                Method::POST,
                &items,
                Some(json!({ "title": format!("n°{n}") })),
                T,
            )
            .await;
        assert_eq!(status, StatusCode::CREATED);
    }
    let (status, refus) = app
        .api(Method::POST, &items, Some(json!({ "title": "de trop" })), T)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(refus["error"], "50 sous-tâches au plus.");

    // Supprimer : la tâche entière ; une sous-tâche inconnue : 404.
    let (status, rendue) = app
        .api(Method::DELETE, &format!("{items}/{premier}"), None, T)
        .await;
    assert_eq!(status, StatusCode::OK, "{rendue}");
    assert_eq!(rendue["items"].as_array().unwrap().len(), 49);
    let (status, _) = app
        .api(Method::DELETE, &format!("{items}/{premier}"), None, T)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app
        .api(
            Method::POST,
            "/api/v1/tasks/999/items",
            Some(json!({ "title": "a" })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn sous_taches_d_un_autre_compte_introuvables() {
    let app = TestApp::new().await;
    let tache = creer_tache(&app, json!({ "title": "À moi", "space": "perso" })).await;
    let id = tache["id"].as_i64().unwrap();
    let (_, rendue) = app
        .api(
            Method::POST,
            &format!("/api/v1/tasks/{id}/items"),
            Some(json!({ "title": "Privée" })),
            T,
        )
        .await;
    let item = rendue["items"][0]["id"].as_i64().unwrap();

    let bob = jeton(&app, BOB).await;
    let b = Some(bob.as_str());
    for (methode, chemin, corps) in [
        (
            Method::POST,
            format!("/api/v1/tasks/{id}/items"),
            Some(json!({ "title": "x" })),
        ),
        (
            Method::PATCH,
            format!("/api/v1/tasks/{id}/items/{item}"),
            Some(json!({ "done": true })),
        ),
        (
            Method::DELETE,
            format!("/api/v1/tasks/{id}/items/{item}"),
            None,
        ),
    ] {
        let (status, _) = app.api(methode, &chemin, corps, b).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{chemin}");
    }
    // Rien n'a bougé chez Alice.
    let (_, intacte) = app
        .api(Method::GET, &format!("/api/v1/tasks/{id}"), None, T)
        .await;
    assert_eq!(intacte["items"].as_array().unwrap().len(), 1);
    assert_eq!(intacte["items"][0]["done"], false);
}

// ---------------------------------------------------------------------
// due_date: null, done_at
// ---------------------------------------------------------------------

#[tokio::test]
async fn retirer_le_jour_et_done_at() {
    let app = TestApp::new().await;
    let tache = creer_tache(
        &app,
        json!({ "title": "Rapport", "space": "ecole", "due_date": "2027-02-01", "due_time": "09:30" }),
    )
    .await;
    let id = tache["id"].as_i64().unwrap();
    let chemin = format!("/api/v1/tasks/{id}");
    assert_eq!(tache["done_at"], Value::Null);

    // Absent : rien ne change. Vide : toujours refusé (comme avant).
    let (_, rendue) = app
        .api(
            Method::PATCH,
            &chemin,
            Some(json!({ "title": "Rapport final" })),
            T,
        )
        .await;
    assert_eq!(rendue["due_date"], "2027-02-01");
    assert_eq!(rendue["due_time"], "09:30");
    let (status, _) = app
        .api(Method::PATCH, &chemin, Some(json!({ "due_date": "" })), T)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // `null` retire le jour et l'heure, sans toucher au reste.
    let (status, rendue) = app
        .api(Method::PATCH, &chemin, Some(json!({ "due_date": null })), T)
        .await;
    assert_eq!(status, StatusCode::OK, "{rendue}");
    assert_eq!(rendue["due_date"], Value::Null);
    assert_eq!(rendue["due_time"], Value::Null);
    assert_eq!(rendue["title"], "Rapport final");
    // Elle reste dans la liste, sans date (la création, elle, met aujourd'hui).
    let (_, liste) = app.api(Method::GET, "/api/v1/tasks", None, T).await;
    assert_eq!(liste[0]["due_date"], Value::Null);

    // Retirer le jour et demander une heure en même temps : refusé, rien n'est écrit.
    let (_, daté) = app
        .api(
            Method::PATCH,
            &chemin,
            Some(json!({ "due_date": "2027-03-01" })),
            T,
        )
        .await;
    assert_eq!(daté["due_date"], "2027-03-01");
    let (status, refus) = app
        .api(
            Method::PATCH,
            &chemin,
            Some(json!({ "due_date": null, "due_time": "10:00" })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refus}");
    let (_, intacte) = app.api(Method::GET, &chemin, None, T).await;
    assert_eq!(intacte["due_date"], "2027-03-01");

    // done_at : un instant une fois cochée, `null` une fois décochée.
    let (_, cochée) = app
        .api(Method::PATCH, &chemin, Some(json!({ "done": true })), T)
        .await;
    let instant = cochée["done_at"].as_str().expect("done_at");
    assert!(instant.contains('T') && instant.len() >= 20, "{instant}");
    let (_, décochée) = app
        .api(Method::PATCH, &chemin, Some(json!({ "done": false })), T)
        .await;
    assert_eq!(décochée["done_at"], Value::Null);
}

// ---------------------------------------------------------------------
// revision des notes
// ---------------------------------------------------------------------

#[tokio::test]
async fn revision_d_une_note_garde_contre_les_ecritures_dépassées() {
    let app = TestApp::new().await;
    let note = creer_note(
        &app,
        json!({ "title": "Cours", "body_md": "un", "space": "ecole", "tags": ["a"] }),
    )
    .await;
    let id = note["id"].as_i64().unwrap();
    let chemin = format!("/api/v1/notes/{id}");
    assert_eq!(note["revision"], 0);
    assert_eq!(note["folder"], Value::Null);

    // Sans revision : le comportement d'avant (et la revision monte).
    let (status, après) = app
        .api(
            Method::PATCH,
            &chemin,
            Some(json!({ "body_md": "deux" })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{après}");
    assert_eq!(après["revision"], 1);

    // Dépassée : 409, et rien n'est écrit (ni texte, ni épingle, ni tag).
    let (status, refus) = app
        .api(
            Method::PATCH,
            &chemin,
            Some(json!({ "body_md": "trois", "pinned": true, "add_tags": ["b"], "revision": 0 })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{refus}");
    assert_eq!(
        refus["error"],
        "Modifiée ailleurs entre-temps : copie tes changements, puis recharge la note"
    );
    let (_, intacte) = app.api(Method::GET, &chemin, None, T).await;
    assert_eq!(intacte["body_md"], "deux");
    assert_eq!(intacte["pinned"], false);
    assert_eq!(intacte["tags"], json!(["a"]));
    assert_eq!(intacte["revision"], 1);

    // Même une modification sans texte (épingler) est refusée si elle est dépassée.
    let (status, _) = app
        .api(
            Method::PATCH,
            &chemin,
            Some(json!({ "pinned": true, "revision": 0 })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // À jour : elle passe, et la revision suit.
    let (status, ok) = app
        .api(
            Method::PATCH,
            &chemin,
            Some(json!({ "body_md": "trois", "revision": 1 })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{ok}");
    assert_eq!(ok["body_md"], "trois");
    assert_eq!(ok["revision"], 2);
    // La même demande rejouée est dépassée à son tour.
    let (status, _) = app
        .api(
            Method::PATCH,
            &chemin,
            Some(json!({ "body_md": "quatre", "revision": 1 })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // `folder` se lit, et `null` le vide.
    let (_, dossier) = app
        .api(
            Method::POST,
            "/api/v1/folders",
            Some(json!({ "name": "Réseaux", "space": "ecole" })),
            T,
        )
        .await;
    let dossier = dossier["id"].as_i64().unwrap();
    let (_, rangée) = app
        .api(
            Method::PATCH,
            &chemin,
            Some(json!({ "folder": dossier })),
            T,
        )
        .await;
    assert_eq!(rangée["folder"], dossier);
    let (_, lue) = app.api(Method::GET, &chemin, None, T).await;
    assert_eq!(lue["folder"], dossier);
}

// ---------------------------------------------------------------------
// GET /moi
// ---------------------------------------------------------------------

#[tokio::test]
async fn moi_dit_qui_est_connecte() {
    let app = TestApp::new().await;
    let (status, moi) = app.api(Method::GET, "/api/v1/moi", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{moi}");

    let (status, moi) = app.api(Method::GET, "/api/v1/moi", None, T).await;
    assert_eq!(status, StatusCode::OK, "{moi}");
    assert_eq!(moi["id"], app.user_id(ALICE).await);
    assert_eq!(moi["email"], ALICE);
    assert_eq!(moi["nom"], ALICE, "profil vide : l'email");
    assert!(moi["a_mot_de_passe"].is_boolean());
    // Un compte sans mot de passe (Google, Microsoft) le dit.
    sqlx::query("UPDATE users SET password_hash = NULL WHERE id = ?")
        .bind(app.user_id(ALICE).await)
        .execute(&app.state.db)
        .await
        .unwrap();
    let (_, moi) = app.api(Method::GET, "/api/v1/moi", None, T).await;
    assert_eq!(moi["a_mot_de_passe"], false);
    assert_eq!(moi["ecole"], Value::Null);
    assert_eq!(moi["lecture_seule"], false);
    assert_eq!(moi["message"], Value::Null);
    // Les modules éteints par défaut sont coupés tant que le compte ne les a pas activés.
    assert_eq!(
        moi["modules_coupes"],
        json!([
            "journal",
            "candidatures",
            "minuteur",
            "revisions",
            "tableaux"
        ])
    );
    assert_eq!(moi["version_min"], "1.0");

    let (_, _) = app
        .api(
            Method::PATCH,
            "/api/v1/settings",
            Some(json!({ "first_name": "Alice", "last_name": "Martin" })),
            T,
        )
        .await;
    // Une ligne `tool_grants` inverse le réglage par défaut du module.
    sqlx::query("INSERT INTO tool_grants (user_id, tool, granted_at) VALUES (?, 'journal', 0)")
        .bind(app.user_id(ALICE).await)
        .execute(&app.state.db)
        .await
        .unwrap();
    let (_, moi) = app.api(Method::GET, "/api/v1/moi", None, T).await;
    assert_eq!(moi["nom"], "Alice Martin");
    assert_eq!(
        moi["modules_coupes"],
        json!(["candidatures", "minuteur", "revisions", "tableaux"]),
        "journal activé : plus coupé"
    );

    // Essai fini, paiement allumé : lecture seule, avec la raison.
    let app = app.avec_paiement().await;
    sqlx::query("UPDATE users SET essai_jusqu_au = ? WHERE id = ?")
        .bind(time::now() - 86_400)
        .bind(app.user_id(ALICE).await)
        .execute(&app.state.db)
        .await
        .unwrap();
    let (status, moi) = app.api(Method::GET, "/api/v1/moi", None, T).await;
    assert_eq!(status, StatusCode::OK, "{moi}");
    assert_eq!(moi["lecture_seule"], true);
    assert!(moi["message"].as_str().unwrap().contains("lecture seule"));
}

// ---------------------------------------------------------------------
// Couleur d'un espace, photo du compte
// ---------------------------------------------------------------------

#[tokio::test]
async fn couleur_d_un_espace_et_photo_du_compte() {
    let app = TestApp::new().await;
    // Ses espaces : la couleur change, le reste non.
    let (status, perso) = app
        .api(
            Method::PATCH,
            "/api/v1/spaces/ecole",
            Some(json!({ "color": "rose" })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{perso}");
    assert_eq!(perso["color"], "rose");
    assert_eq!(perso["name"], "École");
    let (status, _) = app
        .api(
            Method::PATCH,
            "/api/v1/spaces/ecole",
            Some(json!({ "color": "fluo" })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Un espace rejoint : refusé, la couleur ne change pas.
    app.logged_in(BOB).await;
    let rejoint = app.share_space(BOB, "entreprise", ALICE).await;
    let (_, avant) = app
        .api(Method::GET, &format!("/api/v1/spaces/{rejoint}"), None, T)
        .await;
    let (status, _) = app
        .api(
            Method::PATCH,
            &format!("/api/v1/spaces/{rejoint}"),
            Some(json!({ "color": "rose" })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_, apres) = app
        .api(Method::GET, &format!("/api/v1/spaces/{rejoint}"), None, T)
        .await;
    assert_eq!(avant["color"], apres["color"]);

    // Photo : 404 tant qu'il n'y en a pas, puis les octets JPEG.
    let (status, _) = app
        .api(Method::GET, "/api/v1/settings/avatar", None, T)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, corps) = app
        .api_bytes(Method::PUT, "/api/v1/settings/avatar", Some(png()), T)
        .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "{}",
        String::from_utf8_lossy(&corps)
    );
    let (status, entetes, octets) = app
        .api_bytes(Method::GET, "/api/v1/settings/avatar", None, T)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(entetes["content-type"], "image/jpeg");
    assert_eq!(&octets[..2], [0xFF, 0xD8]);
}

// ---------------------------------------------------------------------
// Fichiers : stockage, racine seule, envoi abandonné
// ---------------------------------------------------------------------

#[tokio::test]
async fn stockage_racine_et_envoi_abandonne() {
    let app = TestApp::new().await;
    let (status, _) = app
        .api(Method::GET, "/api/v1/files/stockage", None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, vide) = app
        .api(Method::GET, "/api/v1/files/stockage", None, T)
        .await;
    assert_eq!(status, StatusCode::OK, "{vide}");
    assert_eq!(vide["used"], 0);
    assert!(vide["cap"].as_i64().unwrap() > 0);
    assert_eq!(vide["max_upload"], crate::common::MAX_UPLOAD);

    // Un fichier à la racine de l'espace, un autre dans un dossier.
    let (_, dossier) = app
        .api(
            Method::POST,
            "/api/v1/folders",
            Some(json!({ "name": "Cours", "space": "ecole" })),
            T,
        )
        .await;
    let dossier = dossier["id"].as_i64().unwrap();
    envoyer(&app, "racine.txt", b"sept oc", json!({ "space": "ecole" })).await;
    envoyer(&app, "rangé.txt", b"abc", json!({ "folder": dossier })).await;
    let (_, plein) = app
        .api(Method::GET, "/api/v1/files/stockage", None, T)
        .await;
    assert_eq!(plein["used"], 10);

    let noms = |liste: &Value| -> Vec<String> {
        liste
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["name"].as_str().unwrap().to_string())
            .collect()
    };
    let (_, tout) = app.api(Method::GET, "/api/v1/files", None, T).await;
    assert_eq!(noms(&tout).len(), 2);
    let (_, racine) = app
        .api(Method::GET, "/api/v1/files?space=ecole&folder=0", None, T)
        .await;
    assert_eq!(noms(&racine), ["racine.txt"]);
    let (_, racines) = app
        .api(Method::GET, "/api/v1/files?folder=0", None, T)
        .await;
    assert_eq!(noms(&racines), ["racine.txt"]);
    let (_, dedans) = app
        .api(
            Method::GET,
            &format!("/api/v1/files?folder={dossier}"),
            None,
            T,
        )
        .await;
    assert_eq!(noms(&dedans), ["rangé.txt"]);

    // Abandonner un envoi ouvert : la place réservée est rendue, le reste du compte intact.
    let ouvrir = || {
        app.api(
            Method::POST,
            "/api/v1/files/uploads",
            Some(json!({ "name": "gros.bin", "size": 5000, "space": "ecole" })),
            T,
        )
    };
    let (_, debut) = ouvrir().await;
    let id = debut["upload"].as_str().unwrap().to_string();
    let reserves = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM uploads")
            .fetch_one(&app.state.db)
            .await
            .unwrap()
    };
    assert_eq!(reserves().await, 1);
    let bob = jeton(&app, BOB).await;
    let chemin = format!("/api/v1/files/uploads/{id}");
    let (status, _) = app.api(Method::DELETE, &chemin, None, Some(&bob)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "pas à Bob");
    assert_eq!(reserves().await, 1);
    let (status, _) = app
        .api(
            Method::DELETE,
            "/api/v1/files/uploads/pas-un-envoi",
            None,
            T,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, corps) = app.api(Method::DELETE, &chemin, None, T).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{corps}");
    assert_eq!(reserves().await, 0);
    let (status, _) = app.api(Method::DELETE, &chemin, None, T).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "déjà abandonné");
    let (status, _, _) = app
        .api_bytes(
            Method::PUT,
            &format!("{chemin}?offset=0"),
            Some(vec![1; 10]),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "plus de morceau possible");
    // Et le fichier partiel a disparu du disque.
    let restes: Vec<_> = std::fs::read_dir(app.files_dir.join(".envois"))
        .map(|d| d.flatten().collect())
        .unwrap_or_default();
    assert!(restes.is_empty(), "{restes:?}");
}

// ---------------------------------------------------------------------
// Vignettes et aperçus
// ---------------------------------------------------------------------

/// Un jeton personnel, créé dans Réglages › Connexions.
async fn jeton(app: &TestApp, email: &str) -> String {
    let mut client: Client = app.logged_in(email).await;
    let reponse = client
        .post("/settings/tokens", &[("name", "App"), ("duree", "90")])
        .await;
    between(
        &reponse.body,
        "id=\"new-token\" type=\"text\" value=\"",
        "\"",
    )
    .expect("jeton affiché")
    .to_string()
}

/// Envoie un fichier par l'API, en un seul morceau ; rend sa fiche.
async fn envoyer(app: &TestApp, nom: &str, contenu: &[u8], place: Value) -> Value {
    let mut corps = json!({ "name": nom, "size": contenu.len() });
    for (k, v) in place.as_object().unwrap() {
        corps[k] = v.clone();
    }
    let (status, début) = app
        .api(Method::POST, "/api/v1/files/uploads", Some(corps), T)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{début}");
    let (status, _, fin) = app
        .api_bytes(
            Method::PUT,
            &format!(
                "/api/v1/files/uploads/{}?offset=0",
                début["upload"].as_str().unwrap()
            ),
            Some(contenu.to_vec()),
            T,
        )
        .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&fin)
    );
    serde_json::from_slice(&fin).unwrap()
}

fn png() -> Vec<u8> {
    let image = image::RgbImage::from_fn(64, 48, |x, _| image::Rgb([(x * 4) as u8, 120, 200]));
    let mut octets = Vec::new();
    image::DynamicImage::ImageRgb8(image)
        .write_to(
            &mut std::io::Cursor::new(&mut octets),
            image::ImageFormat::Png,
        )
        .unwrap();
    octets
}

#[tokio::test]
async fn vignette_et_apercu_par_l_api() {
    let app = TestApp::new().await;
    let image = envoyer(&app, "schema.png", &png(), json!({ "space": "ecole" })).await;
    let id = image["id"].as_i64().unwrap();
    let texte = envoyer(&app, "notes.txt", b"bonjour", json!({ "space": "ecole" })).await;
    let texte = texte["id"].as_i64().unwrap();

    // Pas encore de vignette : 404 en JSON, comme le site.
    let (status, refus) = app
        .api(Method::GET, &format!("/api/v1/files/{id}/thumb"), None, T)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{refus}");
    assert!(refus["error"].is_string());

    // Le service de conversion passe.
    app.copies_faites().await;
    let job: i64 =
        sqlx::query_scalar("SELECT id FROM jobs WHERE kind = 'thumbnail' AND file_id = ?")
            .bind(id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let dossier = tools::job_dir(&app.work_dir, job);
    std::fs::write(dossier.join("started"), "").unwrap();
    let convertisseur = worker::Tools { zscale: false };
    worker::process_job(&dossier, &|spec, dir, progress| {
        convertisseur.convert(spec, dir, progress)
    });
    tools::collect(&app.state).await.unwrap();

    let (status, entêtes, octets) = app
        .api_bytes(Method::GET, &format!("/api/v1/files/{id}/thumb"), None, T)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(entêtes["content-type"], "image/jpeg");
    assert_eq!(&octets[..2], [0xFF, 0xD8], "un JPEG");
    // Le grand aperçu n'existe pas pour une petite image.
    let (status, _) = app
        .api(Method::GET, &format!("/api/v1/files/{id}/preview"), None, T)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Un texte n'a pas de vignette ; un fichier inconnu non plus ; sans jeton, 401.
    for chemin in [
        format!("/api/v1/files/{texte}/thumb"),
        "/api/v1/files/9999/thumb".into(),
    ] {
        let (status, _) = app.api(Method::GET, &chemin, None, T).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{chemin}");
    }
    let (status, _) = app
        .api(
            Method::GET,
            &format!("/api/v1/files/{id}/thumb"),
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // Un autre compte ne voit pas la vignette d'Alice.
    let bob = jeton(&app, BOB).await;
    let (status, _) = app
        .api(
            Method::GET,
            &format!("/api/v1/files/{id}/thumb"),
            None,
            Some(&bob),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// ---------------------------------------------------------------------
// Le contrat avec les JSON d'essai
// ---------------------------------------------------------------------

/// Chemin → types JSON vus à ce chemin (`$.champ`, `$[].champ`, …).
type Forme = BTreeMap<String, BTreeSet<&'static str>>;

fn forme(valeur: &Value) -> Forme {
    fn parcourir(v: &Value, chemin: String, sortie: &mut Forme) {
        let genre = match v {
            Value::Null => "null",
            Value::Bool(_) => "bool",
            Value::Number(_) => "nombre",
            Value::String(_) => "texte",
            Value::Array(_) => "liste",
            Value::Object(_) => "objet",
        };
        sortie.entry(chemin.clone()).or_default().insert(genre);
        match v {
            Value::Array(éléments) => {
                for e in éléments {
                    parcourir(e, format!("{chemin}[]"), sortie);
                }
            }
            Value::Object(champs) => {
                for (nom, e) in champs {
                    parcourir(e, format!("{chemin}.{nom}"), sortie);
                }
            }
            _ => {}
        }
    }
    let mut sortie = Forme::new();
    parcourir(valeur, "$".into(), &mut sortie);
    sortie
}

/// Champs dont le jeu d'essai du serveur ne peut pas produire la valeur de la
/// maquette : `ecole` ne se remplit que pour un compte d'école, que l'API
/// refuse (la porte de l'app, lot S1, la rouvre). Seul le chemin est ignoré.
const SANS_COMPARAISON: [(&str, &str); 1] = [("/moi", "$.ecole")];

/// Les différences de forme entre l'essai et la réponse du serveur.
fn ecarts(route: &str, essai: &Value, serveur: &Value) -> Vec<String> {
    let (a, b) = (forme(essai), forme(serveur));
    let chemins: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    chemins
        .into_iter()
        .filter(|c| !SANS_COMPARAISON.contains(&(route, c.as_str())))
        .filter(|c| a.get(*c) != b.get(*c))
        .map(|c| {
            format!(
                "{route} {c} : essai {:?}, serveur {:?}",
                a.get(c).map(|t| t.iter().collect::<Vec<_>>()),
                b.get(c).map(|t| t.iter().collect::<Vec<_>>())
            )
        })
        .collect()
}

#[test]
fn le_contrat_voit_une_derive() {
    let essai = json!([{ "id": 1, "titre": "a", "tags": ["x"], "fait": null }]);
    // Identique, même avec d'autres valeurs.
    assert!(
        ecarts(
            "/t",
            &essai,
            &json!([{ "id": 7, "titre": "b", "tags": ["y", "z"], "fait": null }])
        )
        .is_empty()
    );
    // Champ renommé, type changé, champ nul devenu texte, champ retiré, liste vide.
    for derive in [
        json!([{ "id": 1, "title": "a", "tags": ["x"], "fait": null }]),
        json!([{ "id": "1", "titre": "a", "tags": ["x"], "fait": null }]),
        json!([{ "id": 1, "titre": "a", "tags": ["x"], "fait": "oui" }]),
        json!([{ "id": 1, "titre": "a", "tags": ["x"] }]),
        json!([{ "id": 1, "titre": "a", "tags": [], "fait": null }]),
        json!([{ "id": 1, "titre": "a", "tags": ["x"], "fait": null, "en_plus": true }]),
    ] {
        assert!(!ecarts("/t", &essai, &derive).is_empty(), "{derive}");
    }
}

fn dossier_essai() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ios/SurvolKit/Sources/SurvolKit/Essai")
}

fn lire_json(chemin: &std::path::Path) -> Value {
    let texte = std::fs::read_to_string(chemin).unwrap_or_else(|e| panic!("{chemin:?} : {e}"));
    serde_json::from_str(&texte).unwrap_or_else(|e| panic!("{chemin:?} n'est pas du JSON : {e}"))
}

/// Remplit le compte d'Alice de quoi produire, pour chaque route, les mêmes
/// variantes que le jeu d'essai (champ nul et champ rempli, liste non vide).
/// Les numéros suivent l'ordre des JSON : notes 1 à 9, événements 1 à 3.
async fn semer(app: &TestApp) -> (String, String) {
    let aujourd_hui = time::paris_date(time::now());
    let jour = |n: i64| {
        (aujourd_hui + chrono::Duration::days(n))
            .format("%Y-%m-%d")
            .to_string()
    };

    // Espaces : un rejoint (celui de Bob), un archivé.
    // Les espaces par défaut d'Alice se créent à son premier appel : avant le partage.
    app.api(Method::GET, "/api/v1/spaces", None, T).await;
    app.logged_in(BOB).await;
    app.share_space(BOB, "perso", ALICE).await;
    let (status, stage) = app
        .api(
            Method::POST,
            "/api/v1/spaces",
            Some(json!({ "name": "Stage" })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{stage}");
    let slug = stage["slug"].as_str().unwrap().to_string();
    let (status, _) = app
        .api(
            Method::POST,
            &format!("/api/v1/spaces/{slug}/archive"),
            None,
            T,
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // Tâches : en retard avec heure et sous-tâches, en cours, répétée, sans date, faite.
    let t = creer_tache(app, json!({ "title": "A", "space": "ecole", "due_date": jour(-2), "due_time": "14:00", "note": "n", "priority": "high" })).await;
    for (titre, fait) in [("un", true), ("deux", false)] {
        let (_, rendue) = app
            .api(
                Method::POST,
                &format!("/api/v1/tasks/{}/items", t["id"]),
                Some(json!({ "title": titre })),
                T,
            )
            .await;
        if fait {
            let item = rendue["items"][0]["id"].clone();
            app.api(
                Method::PATCH,
                &format!("/api/v1/tasks/{}/items/{item}", t["id"]),
                Some(json!({ "done": true })),
                T,
            )
            .await;
        }
    }
    let t = creer_tache(
        app,
        json!({ "title": "B", "space": "ecole", "due_date": jour(1) }),
    )
    .await;
    app.api(
        Method::PATCH,
        &format!("/api/v1/tasks/{}", t["id"]),
        Some(json!({ "status": "doing" })),
        T,
    )
    .await;
    creer_tache(
        app,
        json!({ "title": "C", "space": "entreprise", "due_date": jour(0), "repeat": "weekly:3" }),
    )
    .await;
    let t = creer_tache(app, json!({ "title": "D", "space": "perso" })).await;
    app.api(
        Method::PATCH,
        &format!("/api/v1/tasks/{}", t["id"]),
        Some(json!({ "due_date": null })),
        T,
    )
    .await;
    let t = creer_tache(
        app,
        json!({ "title": "E", "space": "perso", "due_date": jour(-1) }),
    )
    .await;
    app.api(
        Method::PATCH,
        &format!("/api/v1/tasks/{}", t["id"]),
        Some(json!({ "done": true })),
        T,
    )
    .await;

    // Notes 1 à 9, dans l'ordre du jeu d'essai ; la 1 est épinglée et rangée.
    let dossier = app
        .api(
            Method::POST,
            "/api/v1/folders",
            Some(json!({ "name": "Cours", "space": "ecole" })),
            T,
        )
        .await
        .1["id"]
        .as_i64()
        .unwrap();
    let sous_dossier = app
        .api(
            Method::POST,
            "/api/v1/folders",
            Some(json!({ "name": "Réseaux", "parent": dossier })),
            T,
        )
        .await
        .1["id"]
        .as_i64()
        .unwrap();
    for (n, (titre, texte, espace, tags)) in [
        (
            "Cours réseau",
            "# Cours\n\n- a\n- b\n",
            "ecole",
            vec!["cours"],
        ),
        (
            "Compte rendu",
            "Réunion",
            "entreprise",
            vec!["alternance", "client"],
        ),
        ("Courses", "- [ ] pain", "perso", vec![]),
        ("Un très long titre", "Idées", "ecole", vec!["projet"]),
        ("Mémo", "```\nls\n```", "ecole", vec![]),
        ("Veille", "Zero Trust", "ecole", vec![]),
        ("", "Brouillon sans titre", "entreprise", vec![]),
        ("Doc", "Installation", "perso", vec![]),
        ("Plan", "1. Intro", "perso", vec![]),
    ]
    .into_iter()
    .enumerate()
    {
        let note = creer_note(
            app,
            json!({ "title": titre, "body_md": texte, "space": espace, "tags": tags }),
        )
        .await;
        assert_eq!(note["id"], n as i64 + 1);
    }
    app.api(
        Method::PATCH,
        "/api/v1/notes/1",
        Some(json!({ "pinned": true, "folder": sous_dossier })),
        T,
    )
    .await;

    // Agenda : trois événements du site (1 à 3) et des cours d'un flux iCal.
    for corps in [
        json!({ "title": "Dentiste", "date": jour(1), "start": "18:15", "end": "19:00", "location": "Cabinet", "space": "perso" }),
        json!({ "title": "Anniversaire", "date": jour(2), "all_day": true, "space": "perso" }),
        json!({ "title": "Point d'alternance", "date": jour(3), "start": "10:00", "end": "11:00", "space": "entreprise" }),
    ] {
        let (status, e) = app
            .api(Method::POST, "/api/v1/events", Some(corps), T)
            .await;
        assert_eq!(status, StatusCode::CREATED, "{e}");
    }
    let (alice, ecole) = (app.user_id(ALICE).await, app.space_id(ALICE, "ecole").await);
    let source: i64 = sqlx::query_scalar(
        "INSERT INTO calendar_sources (user_id, space_id, name, ical_url, created_at) VALUES (?, ?, 'Pronote', 'https://exemple.test/x.ics', 0) RETURNING id",
    )
    .bind(alice)
    .bind(ecole)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let midi = |n: i64| time::day_start(aujourd_hui + chrono::Duration::days(n)) + 12 * 3600;
    for (n, (titre, lieu, debut, fin, journee)) in [
        (
            "MATHS - M. Dupont - Groupe 2",
            "Salle 12",
            midi(0),
            midi(0) + 7200,
            false,
        ),
        ("Réseaux", "", midi(0) + 3600, midi(0) + 9000, false),
        (
            "Séminaire",
            "Centre de congrès",
            midi(4) - 12 * 3600,
            midi(7) - 12 * 3600,
            true,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        sqlx::query("INSERT INTO calendar_events (source_id, uid, title, location, starts_at, ends_at, all_day) VALUES (?, ?, ?, ?, ?, ?, ?)")
            .bind(source)
            .bind(format!("uid{n}"))
            .bind(titre)
            .bind(lieu)
            .bind(debut)
            .bind(fin)
            .bind(journee)
            .execute(&app.state.db)
            .await
            .unwrap();
    }

    // Fichiers : l'un rangé et étiqueté, l'autre à la racine, sans étiquette.
    let f = envoyer(
        app,
        "cours.pdf",
        b"%PDF-1.4 essai",
        json!({ "space": "ecole", "folder": sous_dossier }),
    )
    .await;
    app.api(
        Method::PATCH,
        &format!("/api/v1/files/{}", f["id"]),
        Some(json!({ "add_tags": ["cours"] })),
        T,
    )
    .await;
    envoyer(
        app,
        "devis.xlsx",
        b"PK essai",
        json!({ "space": "entreprise" }),
    )
    .await;

    // Révisions : une fiche déjà vue, une neuve ; Minuteur : une séance en cours ;
    // Candidatures : une vide, une avec sa réponse, une à relancer.
    let mut c = app.logged_in(ALICE).await;
    for id in ["revisions", "minuteur", "tableaux", "candidatures"] {
        c.post(&format!("/settings/modules/{id}"), &[("actif", "1")])
            .await;
    }
    for (chemin, corps, attendu) in [
        (
            "/revisions/decks",
            json!({ "name": "Réseaux", "space": "ecole" }),
            StatusCode::CREATED,
        ),
        (
            "/revisions/decks/1/cards",
            json!({ "question": "OSI ?", "answer": "Sept" }),
            StatusCode::CREATED,
        ),
        (
            "/revisions/decks/1/cards",
            json!({ "question": "ARP ?", "answer": "IP vers MAC" }),
            StatusCode::CREATED,
        ),
        (
            "/revisions/cards/1/answer",
            json!({ "known": true, "seen_at": 0 }),
            StatusCode::OK,
        ),
        (
            "/minuteur/start",
            json!({ "task_id": 1 }),
            StatusCode::CREATED,
        ),
        (
            "/candidatures",
            json!({ "organization": "OVHcloud" }),
            StatusCode::CREATED,
        ),
        (
            "/candidatures",
            json!({ "organization": "Lormel", "stage": "answered", "sent_on": jour(-20), "interview_on": jour(-9), "interview_at": "14:00", "answered_on": jour(-7) }),
            StatusCode::CREATED,
        ),
        (
            "/candidatures",
            json!({ "organization": "Orange", "stage": "sent", "sent_on": jour(-12) }),
            StatusCode::CREATED,
        ),
    ] {
        let (status, recu) = app
            .api(Method::POST, &format!("/api/v1{chemin}"), Some(corps), T)
            .await;
        assert_eq!(status, attendu, "{chemin} : {recu}");
    }

    let espace = app.space_id(ALICE, "ecole").await;
    let id = app.user_id(ALICE).await;
    dashu::tableaux::creer(&app.state.db, id, espace, "Plan du réseau")
        .await
        .unwrap();

    (jour(-10), jour(30))
}

#[tokio::test]
async fn les_json_d_essai_ont_la_forme_des_reponses_du_serveur() {
    let app = TestApp::new().await;
    let (du, au) = semer(&app).await;
    let (accès, _) = crate::app_connexion::telephone(&app, ALICE).await;
    let dossier = dossier_essai();
    let index = lire_json(&dossier.join("index.json"));
    let routes = index["routes"].as_object().expect("routes");

    // Chaque fichier d'essai est dans l'index, et chaque entrée de l'index existe.
    let listés: BTreeSet<String> = routes
        .values()
        .map(|f| f.as_str().unwrap().to_string())
        .collect();
    let présents: BTreeSet<String> = std::fs::read_dir(&dossier)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".json") && n != "index.json")
        .collect();
    assert_eq!(
        listés, présents,
        "index.json et le dossier ne disent pas la même chose"
    );

    let mut dérives = Vec::new();
    for (clé, fichier) in routes {
        let (méthode, adresse) = clé.split_once(' ').unwrap();
        assert_eq!(
            méthode, "GET",
            "le contrat ne compare que des lectures : {clé}"
        );
        let (chemin, query) = adresse.split_once('?').unwrap_or((adresse, ""));
        // Le calendrier se demande par période ; le transport d'essai filtre lui-même.
        let query = if chemin == "/calendar" {
            format!("from={du}&to={au}")
        } else {
            query.to_string()
        };
        // Les tableaux n'existent que pour l'app.
        let (racine, jeton) = if chemin == "/tableaux" {
            ("/api/app/v1", Some(accès.as_str()))
        } else {
            ("/api/v1", T)
        };
        let url = format!("{racine}{chemin}?{query}");
        let (status, réponse) = app.api(Method::GET, &url, None, jeton).await;
        assert_eq!(status, StatusCode::OK, "{clé} : {réponse}");
        let essai = lire_json(&dossier.join(fichier.as_str().unwrap()));
        assert!(
            !essai.as_array().is_some_and(Vec::is_empty),
            "{clé} : un essai vide ne prouve rien"
        );
        dérives.extend(ecarts(chemin, &essai, &réponse));
    }
    assert!(
        dérives.is_empty(),
        "l'essai et le serveur ont dérivé :\n{}",
        dérives.join("\n")
    );
}

// ---------------------------------------------------------------------
// POST /tasks : la clé d'envoi
// ---------------------------------------------------------------------

async fn combien_de_taches(app: &TestApp) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM tasks")
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn la_meme_cle_ne_cree_qu_une_tache() {
    let app = TestApp::new().await;
    let cle = "0f8fad5b-d9cb-469f-a165-70867728950e";
    let corps = |titre: &str| json!({ "title": titre, "space": "perso", "key": cle });
    let (_, moi) = app.api(Method::GET, "/api/v1/moi", None, T).await;
    assert_eq!(moi["task_keys"], true);
    assert_eq!(moi["note_keys"], true);

    // Un corps refusé ne retient pas la clé ; une clé mal formée est refusée.
    let envoyer = async |corps: Value| app.api(Method::POST, "/api/v1/tasks", Some(corps), T).await;
    assert_eq!(envoyer(corps(" ")).await.0, StatusCode::BAD_REQUEST);
    for mauvaise in ["court", "avec espace", &"a".repeat(65)] {
        let corps = json!({ "title": "x", "space": "perso", "key": mauvaise });
        assert_eq!(envoyer(corps).await.0, StatusCode::BAD_REQUEST);
    }
    assert_eq!(combien_de_taches(&app).await, 0);

    let premiere = creer_tache(&app, corps("Première")).await;
    // La première gagne, même contre un autre texte ou un corps invalide.
    for titre in ["Première", "Autre", " "] {
        let rejouee = creer_tache(&app, corps(titre)).await;
        assert_eq!(rejouee, premiere);
    }
    assert_eq!(combien_de_taches(&app).await, 1);

    // La clé est propre au compte.
    let bob = jeton(&app, BOB).await;
    let (statut, a_bob) = app
        .api(
            Method::POST,
            "/api/v1/tasks",
            Some(corps("De Bob")),
            Some(&bob),
        )
        .await;
    assert_eq!(statut, StatusCode::CREATED, "{a_bob}");
    assert_eq!(a_bob["title"], "De Bob");
    // Sans clé, deux envois font deux tâches.
    for _ in 0..2 {
        creer_tache(&app, json!({ "title": "Sans clé", "space": "perso" })).await;
    }
    assert_eq!(combien_de_taches(&app).await, 4);
}

#[tokio::test]
async fn deux_envois_simultanes_de_la_meme_cle_rendent_la_meme_tache() {
    let app = TestApp::new().await;
    let corps = json!({ "title": "Une fois", "space": "perso", "key": "simultanee" });
    let (a, b) = tokio::join!(
        creer_tache(&app, corps.clone()),
        creer_tache(&app, corps.clone())
    );
    assert_eq!(a["id"], b["id"]);
    assert_eq!(combien_de_taches(&app).await, 1);
}

#[tokio::test]
async fn un_envoi_en_retard_ne_recree_pas_une_tache_partie() {
    let app = TestApp::new().await;
    let rejouer = async |corps: &Value| {
        app.api(Method::POST, "/api/v1/tasks", Some(corps.clone()), T)
            .await
    };
    // Supprimée entre-temps.
    let corps = json!({ "title": "À jeter", "space": "perso", "key": "supprimee" });
    let id = creer_tache(&app, corps.clone()).await["id"].clone();
    app.api(Method::DELETE, &format!("/api/v1/tasks/{id}"), None, T)
        .await;
    let (statut, refus) = rejouer(&corps).await;
    assert_eq!(statut, StatusCode::GONE, "{refus}");
    assert!(refus["error"].as_str().unwrap().contains("déjà été créée"));
    assert_eq!(combien_de_taches(&app).await, 0);

    // Espace de Bob, quitté entre-temps : la tâche y reste, Alice ne la lit plus.
    app.logged_in(BOB).await;
    let espace = app.share_space(BOB, "ecole", ALICE).await;
    let corps = json!({ "title": "Commune", "space": espace, "key": "espace-quitte" });
    creer_tache(&app, corps.clone()).await;
    sqlx::query("DELETE FROM space_members")
        .execute(&app.state.db)
        .await
        .unwrap();
    let (statut, refus) = rejouer(&corps).await;
    assert_eq!(statut, StatusCode::GONE, "{refus}");
    assert_eq!(combien_de_taches(&app).await, 1);

    // Espace mis à la corbeille.
    let corps = json!({ "title": "Avec l'espace", "space": "perso", "key": "corbeille" });
    creer_tache(&app, corps.clone()).await;
    sqlx::query(
        "UPDATE spaces SET deleted_at = 1
          WHERE slug = 'perso' AND user_id = (SELECT id FROM users WHERE email = ?)",
    )
    .bind(ALICE)
    .execute(&app.state.db)
    .await
    .unwrap();
    assert_eq!(rejouer(&corps).await.0, StatusCode::GONE);
    assert_eq!(combien_de_taches(&app).await, 2);
}

/// La clé d'envoi d'une note : mêmes règles que celle d'une tâche, à part.
#[tokio::test]
async fn la_meme_cle_ne_cree_qu_une_note() {
    let app = TestApp::new().await;
    let cle = "7d444840-9dc0-11d1-b245-5ffdce74fad2";
    let corps =
        |titre: &str| json!({ "title": titre, "body_md": "Texte", "space": "perso", "key": cle });
    let envoyer = async |corps: Value| app.api(Method::POST, "/api/v1/notes", Some(corps), T).await;
    // Une tâche a déjà pris la même clé : les deux ne se gênent pas.
    creer_tache(
        &app,
        json!({ "title": "Tâche", "space": "perso", "key": cle }),
    )
    .await;
    // Un corps refusé ne retient pas la clé.
    let vide = json!({ "title": "", "body_md": " ", "space": "perso", "key": cle });
    assert_eq!(envoyer(vide.clone()).await.0, StatusCode::BAD_REQUEST);
    let court = json!({ "title": "x", "space": "perso", "key": "court" });
    assert_eq!(envoyer(court).await.0, StatusCode::BAD_REQUEST);

    let (statut, premiere) = envoyer(corps("Première")).await;
    assert_eq!(statut, StatusCode::CREATED, "{premiere}");
    assert_eq!(premiere["title"], "Première");
    for rejoue in [corps("Première"), corps("Autre"), vide] {
        let (statut, note) = envoyer(rejoue).await;
        assert_eq!(statut, StatusCode::CREATED, "{note}");
        assert_eq!(note, premiere);
    }
    let combien = async || {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM notes")
            .fetch_one(&app.state.db)
            .await
            .unwrap()
    };
    let avant = combien().await;

    // À la corbeille, puis effacée pour de bon : 410, et rien de recréé.
    let chemin = format!("/api/v1/notes/{}", premiere["id"]);
    app.api(Method::DELETE, &chemin, None, T).await;
    let (statut, refus) = envoyer(corps("Première")).await;
    assert_eq!(statut, StatusCode::GONE, "{refus}");
    assert!(refus["error"].as_str().unwrap().contains("Cette note"));
    sqlx::query("DELETE FROM notes WHERE id = ?")
        .bind(premiere["id"].as_i64())
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(envoyer(corps("Première")).await.0, StatusCode::GONE);
    assert_eq!(combien().await, avant - 1);

    // La clé est propre au compte.
    let bob = jeton(&app, BOB).await;
    let (statut, a_bob) = app
        .api(
            Method::POST,
            "/api/v1/notes",
            Some(corps("De Bob")),
            Some(&bob),
        )
        .await;
    assert_eq!(statut, StatusCode::CREATED, "{a_bob}");
    assert_eq!(a_bob["title"], "De Bob");
}

// ---------------------------------------------------------------------
// La fin d'un envoi, redemandée
// ---------------------------------------------------------------------

/// Ouvre un envoi de `taille` octets ; rend son adresse.
async fn ouvrir_envoi(app: &TestApp, taille: usize) -> String {
    let corps = json!({ "name": "cours.txt", "size": taille, "space": "ecole" });
    let (statut, envoi) = app
        .api(Method::POST, "/api/v1/files/uploads", Some(corps), T)
        .await;
    assert_eq!(statut, StatusCode::CREATED, "{envoi}");
    format!(
        "/api/v1/files/uploads/{}",
        envoi["upload"].as_str().unwrap()
    )
}

async fn morceau(
    app: &TestApp,
    envoi: &str,
    offset: usize,
    octets: &[u8],
    jeton: Option<&str>,
) -> (StatusCode, Value) {
    let (statut, _, corps) = app
        .api_bytes(
            Method::PUT,
            &format!("{envoi}?offset={offset}"),
            Some(octets.to_vec()),
            jeton,
        )
        .await;
    (statut, serde_json::from_slice(&corps).unwrap_or_default())
}

async fn combien_de_fichiers(app: &TestApp) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM files")
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn la_fin_d_un_envoi_redemandee_rend_le_meme_fichier() {
    let app = TestApp::new().await;
    let envoi = ouvrir_envoi(&app, 6).await;
    // Un corps vide avant la fin ne perd rien.
    let (statut, recu) = morceau(&app, &envoi, 0, b"", T).await;
    assert_eq!((statut, &recu["received"]), (StatusCode::OK, &json!(0)));
    assert_eq!(morceau(&app, &envoi, 0, b"abc", T).await.0, StatusCode::OK);
    let (statut, fichier) = morceau(&app, &envoi, 3, b"def", T).await;
    assert_eq!(statut, StatusCode::CREATED, "{fichier}");
    // La réponse s'est perdue : même demande, puis avec un corps vide.
    for octets in [&b"def"[..], b""] {
        let (statut, encore) = morceau(&app, &envoi, 3, octets, T).await;
        assert_eq!(statut, StatusCode::CREATED, "{encore}");
        assert_eq!(encore["id"], fichier["id"]);
    }
    assert_eq!(combien_de_fichiers(&app).await, 1);

    // Un autre compte : comme un envoi inconnu.
    let bob = jeton(&app, BOB).await;
    let (statut, _) = morceau(&app, &envoi, 3, b"def", Some(&bob)).await;
    assert_eq!(statut, StatusCode::NOT_FOUND);

    // Fichier à la corbeille, puis effacé : 410, et rien de recréé.
    let chemin = format!("/api/v1/files/{}", fichier["id"]);
    app.api(Method::DELETE, &chemin, None, T).await;
    let (statut, refus) = morceau(&app, &envoi, 3, b"def", T).await;
    assert_eq!(statut, StatusCode::GONE, "{refus}");
    assert!(refus["error"].as_str().unwrap().contains("déjà été reçu"));
    sqlx::query("DELETE FROM files")
        .execute(&app.state.db)
        .await
        .unwrap();
    let (statut, _) = morceau(&app, &envoi, 3, b"def", T).await;
    assert_eq!(statut, StatusCode::GONE);
    assert_eq!(combien_de_fichiers(&app).await, 0);
}

#[tokio::test]
async fn deux_fins_simultanees_ne_font_qu_un_fichier() {
    let app = TestApp::new().await;
    let envoi = ouvrir_envoi(&app, 3).await;
    let (a, b) = tokio::join!(
        morceau(&app, &envoi, 0, b"abc", T),
        morceau(&app, &envoi, 0, b"abc", T)
    );
    // L'une range le fichier ; l'autre le retrouve, ou doit réessayer.
    for (statut, recu) in [&a, &b] {
        assert!(
            [StatusCode::CREATED, StatusCode::SERVICE_UNAVAILABLE].contains(statut),
            "{statut} {recu}"
        );
    }
    let (statut, fichier) = morceau(&app, &envoi, 0, b"abc", T).await;
    assert_eq!(statut, StatusCode::CREATED, "{fichier}");
    for (statut, recu) in [a, b] {
        if statut == StatusCode::CREATED {
            assert_eq!(recu["id"], fichier["id"]);
        }
    }
    assert_eq!(combien_de_fichiers(&app).await, 1);
}

#[tokio::test]
async fn un_envoi_fini_s_oublie_apres_24_heures() {
    let app = TestApp::new().await;
    let envoi = ouvrir_envoi(&app, 3).await;
    morceau(&app, &envoi, 0, b"abc", T).await;
    let vieillir = async |secondes: i64| {
        sqlx::query("UPDATE uploads_finis SET fini_le = ?")
            .bind(time::now() - secondes)
            .execute(&app.state.db)
            .await
            .unwrap();
        let files = app.state.config.files.as_ref().unwrap();
        dashu::files::cleanup_stale(&app.state.db, files)
            .await
            .unwrap();
        morceau(&app, &envoi, 0, b"abc", T).await.0
    };
    assert_eq!(vieillir(23 * 3600).await, StatusCode::CREATED);
    assert_eq!(vieillir(25 * 3600).await, StatusCode::NOT_FOUND);
    let restent: i64 = sqlx::query_scalar("SELECT count(*) FROM uploads_finis")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(restent, 0);
    // Le fichier, lui, reste.
    assert_eq!(combien_de_fichiers(&app).await, 1);
}
