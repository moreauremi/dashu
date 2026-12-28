//! « Modifier comme une note » : un fichier Markdown devient une note, l'original
//! va à la corbeille (`POST /files/{id}/note`, site et API).

use crate::common::{ALICE, BOB, Client, TestApp, between};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

const POST: Method = Method::POST;

async fn jeton(app: &TestApp, email: &str) -> String {
    let mut client: Client = app.logged_in(email).await;
    let r = client
        .post("/settings/tokens", &[("name", "Test"), ("duree", "90")])
        .await;
    between(&r.body, "id=\"new-token\" type=\"text\" value=\"", "\"")
        .expect("jeton affiché")
        .to_string()
}

/// Envoie un fichier d'un seul morceau ; rend sa fiche.
async fn envoyer(app: &TestApp, t: &str, name: &str, contenu: &[u8], place: Value) -> Value {
    let mut corps = json!({ "name": name, "size": contenu.len() });
    for (k, v) in place.as_object().unwrap() {
        corps[k] = v.clone();
    }
    let (status, debut) = app
        .api(POST, "/api/v1/files/uploads", Some(corps), Some(t))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{debut}");
    let id = debut["upload"].as_str().unwrap();
    let (status, _, fin) = app
        .api_bytes(
            Method::PUT,
            &format!("/api/v1/files/uploads/{id}?offset=0"),
            Some(contenu.to_vec()),
            Some(t),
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

async fn en_note(app: &TestApp, t: &str, id: i64) -> (StatusCode, Value) {
    app.api(POST, &format!("/api/v1/files/{id}/note"), None, Some(t))
        .await
}

async fn existe(app: &TestApp, t: &str, id: i64) -> bool {
    let (status, _) = app
        .api(Method::GET, &format!("/api/v1/files/{id}"), None, Some(t))
        .await;
    status == StatusCode::OK
}

async fn nombre_de_notes(app: &TestApp) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM notes")
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn un_fichier_md_devient_une_note_et_l_original_part_a_la_corbeille() {
    let app = TestApp::new().await;
    let t = jeton(&app, ALICE).await;
    let fichier = envoyer(
        &app,
        &t,
        "Cours.MD",
        "\u{feff}# Réseau\r\nVLAN\r\n".as_bytes(),
        json!({ "space": "ecole" }),
    )
    .await;
    let id = fichier["id"].as_i64().unwrap();
    assert_eq!(fichier["has_thumb"], false);

    let (status, out) = en_note(&app, &t, id).await;
    assert_eq!(status, StatusCode::CREATED, "{out}");
    assert_eq!(out["deja_fait"], false);
    assert_eq!(out["corbeille_jours"], 30);
    let note = &out["note"];
    assert_eq!(note["title"], "Cours");
    assert_eq!(note["body_md"], "# Réseau\nVLAN\n");
    assert_eq!(note["space"], "ecole");
    assert!(note["revision"].is_i64());

    // L'original est dans la corbeille, pas perdu.
    assert!(!existe(&app, &t, id).await);
    let (_, corbeille) = app.api(Method::GET, "/api/v1/trash", None, Some(&t)).await;
    assert!(
        corbeille
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "fichier" && e["id"] == id)
    );
    // La note se relit, et se retrouve par la recherche.
    let nid = note["id"].as_i64().unwrap();
    let (status, relue) = app
        .api(Method::GET, &format!("/api/v1/notes/{nid}"), None, Some(&t))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(relue["body_md"], "# Réseau\nVLAN\n");
    let (_, trouvees) = app
        .api(Method::GET, "/api/v1/notes?q=VLAN", None, Some(&t))
        .await;
    assert_eq!(trouvees.as_array().unwrap().len(), 1);

    // Restaurer l'original : il revient, la note reste.
    let (status, _) = app
        .api(
            POST,
            &format!("/api/v1/trash/fichier/{id}/restore"),
            None,
            Some(&t),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(existe(&app, &t, id).await);
    let (status, _) = app
        .api(Method::GET, &format!("/api/v1/notes/{nid}"), None, Some(&t))
        .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn la_demande_rejouee_ne_cree_pas_deux_notes() {
    let app = TestApp::new().await;
    let t = jeton(&app, ALICE).await;
    let fichier = envoyer(&app, &t, "plan.md", b"# Plan", json!({ "space": "perso" })).await;
    let id = fichier["id"].as_i64().unwrap();

    let (premier, a) = en_note(&app, &t, id).await;
    let (second, b) = en_note(&app, &t, id).await;
    assert_eq!((premier, second), (StatusCode::CREATED, StatusCode::OK));
    assert_eq!(a["note"]["id"], b["note"]["id"]);
    assert_eq!(b["deja_fait"], true);
    assert_eq!(nombre_de_notes(&app).await, 1);

    // Deux demandes en même temps, plusieurs fois : une seule note, et chacune la reçoit.
    for tour in 0..20 {
        let nom = format!("autre-{tour}.md");
        let fichier = envoyer(&app, &t, &nom, b"# Autre", json!({ "space": "perso" })).await;
        let id = fichier["id"].as_i64().unwrap();
        let (x, y) = tokio::join!(en_note(&app, &t, id), en_note(&app, &t, id));
        assert_eq!(x.1["note"]["id"], y.1["note"]["id"], "{x:?} {y:?}");
        assert_eq!(nombre_de_notes(&app).await, 2 + tour);
    }
}

#[tokio::test]
async fn un_autre_compte_ne_voit_ni_le_fichier_ni_la_note() {
    let app = TestApp::new().await;
    let t = jeton(&app, ALICE).await;
    let bob = jeton(&app, BOB).await;
    let fichier = envoyer(&app, &t, "prive.md", b"secret", json!({ "space": "perso" })).await;
    let id = fichier["id"].as_i64().unwrap();
    assert_eq!(en_note(&app, &bob, id).await.0, StatusCode::NOT_FOUND);
    assert!(existe(&app, &t, id).await);
    assert_eq!(en_note(&app, &t, id).await.0, StatusCode::CREATED);
    // Rejouée par Bob : toujours rien, la note d'Alice ne fuit pas.
    assert_eq!(en_note(&app, &bob, id).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn un_compte_en_lecture_seule_ne_change_rien() {
    let app = TestApp::new().await.avec_paiement().await;
    let t = jeton(&app, ALICE).await;
    let fichier = envoyer(&app, &t, "lu.md", b"# Lu", json!({ "space": "perso" })).await;
    let id = fichier["id"].as_i64().unwrap();
    sqlx::query("UPDATE users SET essai_jusqu_au = ? WHERE id = ?")
        .bind(dashu::time::now() - 86_400)
        .bind(app.user_id(ALICE).await)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(en_note(&app, &t, id).await.0, StatusCode::FORBIDDEN);
    assert!(existe(&app, &t, id).await);
    assert_eq!(nombre_de_notes(&app).await, 0);
}

#[tokio::test]
async fn les_fichiers_qui_ne_conviennent_pas_sont_refuses_sans_rien_changer() {
    let app = TestApp::new().await;
    let t = jeton(&app, ALICE).await;
    let place = json!({ "space": "perso" });
    // Pas du UTF-8.
    let latin = envoyer(
        &app,
        &t,
        "latin.md",
        &[b'c', b'a', b'f', 0xE9],
        place.clone(),
    )
    .await;
    let (status, out) = en_note(&app, &t, latin["id"].as_i64().unwrap()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{out}");
    assert!(out["error"].as_str().unwrap().contains("UTF-8"), "{out}");
    // Pas du Markdown : ni par l'extension ni par le type.
    for nom in ["texte.txt", "devis.pdf"] {
        let f = envoyer(&app, &t, nom, b"%PDF-1.4 x", place.clone()).await;
        let (status, _) = en_note(&app, &t, f["id"].as_i64().unwrap()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{nom}");
    }
    // Un fichier de Temporaire : à ranger d'abord.
    let temp = envoyer(
        &app,
        &t,
        "brouillon.md",
        b"# B",
        json!({ "temporary": true }),
    )
    .await;
    let (status, _) = en_note(&app, &t, temp["id"].as_i64().unwrap()).await;
    assert_eq!(status, StatusCode::CONFLICT);
    // Un fichier qui n'existe pas.
    assert_eq!(en_note(&app, &t, 99_999).await.0, StatusCode::NOT_FOUND);
    assert_eq!(nombre_de_notes(&app).await, 0);
    assert!(existe(&app, &t, latin["id"].as_i64().unwrap()).await);
}

#[tokio::test]
async fn un_fichier_encore_utilise_ailleurs_reste_un_fichier() {
    let app = TestApp::new().await;
    let t = jeton(&app, ALICE).await;
    let place = json!({ "space": "perso" });

    // Lien de partage actif : refusé, accepté une fois révoqué.
    let f = envoyer(&app, &t, "partage.md", b"# P", place.clone()).await;
    let id = f["id"].as_i64().unwrap();
    let (_, lien) = app
        .api(
            POST,
            &format!("/api/v1/files/{id}/shares"),
            Some(json!({ "duration": "1j" })),
            Some(&t),
        )
        .await;
    let (status, out) = en_note(&app, &t, id).await;
    assert_eq!(status, StatusCode::CONFLICT, "{out}");
    assert!(out["error"].as_str().unwrap().contains("lien de partage"));
    assert!(existe(&app, &t, id).await);
    let lien_id = lien["id"].as_i64().unwrap();
    let (status, _) = app
        .api(
            Method::DELETE,
            &format!("/api/v1/files/{id}/shares/{lien_id}"),
            None,
            Some(&t),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(en_note(&app, &t, id).await.0, StatusCode::CREATED);

    // Cité par une note de l'espace.
    let f = envoyer(&app, &t, "cite.md", b"# C", place.clone()).await;
    let id = f["id"].as_i64().unwrap();
    let (status, _) = app
        .api(
            POST,
            "/api/v1/notes",
            Some(json!({ "title": "Renvoi", "body_md": format!("voir [cite](/files/{id})"), "space": "perso" })),
            Some(&t),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let avant = nombre_de_notes(&app).await;
    let (status, out) = en_note(&app, &t, id).await;
    assert_eq!(status, StatusCode::CONFLICT, "{out}");
    assert!(out["error"].as_str().unwrap().contains("note"), "{out}");
    assert_eq!(nombre_de_notes(&app).await, avant);

    // Joint à une candidature.
    let f = envoyer(&app, &t, "cv.md", b"# CV", place.clone()).await;
    let id = f["id"].as_i64().unwrap();
    let user = app.user_id(ALICE).await;
    let candidature = sqlx::query(
        "INSERT INTO cand_candidatures (user_id, organisme, created_at, updated_at) VALUES (?, 'Acme', 0, 0)",
    )
    .bind(user)
    .execute(&app.state.db)
    .await
    .unwrap()
    .last_insert_rowid();
    sqlx::query("INSERT INTO cand_fichiers (candidature_id, file_id) VALUES (?, ?)")
        .bind(candidature)
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let (status, out) = en_note(&app, &t, id).await;
    assert_eq!(status, StatusCode::CONFLICT, "{out}");
    assert!(out["error"].as_str().unwrap().contains("candidature"));
    assert!(existe(&app, &t, id).await);

    // Modèle ONELIFE choisi.
    let f = envoyer(&app, &t, "modele.md", b"# M", place).await;
    let id = f["id"].as_i64().unwrap();
    sqlx::query(
        "INSERT INTO onelife_settings (user_id, default_template, updated_at) VALUES (?, ?, 0)
         ON CONFLICT (user_id) DO UPDATE SET default_template = excluded.default_template",
    )
    .bind(user)
    .bind(format!("fichier:{id}"))
    .execute(&app.state.db)
    .await
    .unwrap();
    let (status, out) = en_note(&app, &t, id).await;
    assert_eq!(status, StatusCode::CONFLICT, "{out}");
    assert!(out["error"].as_str().unwrap().contains("ONELIFE"));
}

#[tokio::test]
async fn le_site_propose_le_bouton_et_ouvre_la_note() {
    let app = TestApp::new().await;
    let t = jeton(&app, ALICE).await;
    let f = envoyer(
        &app,
        &t,
        "idees.md",
        b"# Idees",
        json!({ "space": "perso" }),
    )
    .await;
    let id = f["id"].as_i64().unwrap();
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get(&format!("/files/{id}")).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains(&format!("/files/{id}/note")));
    assert!(
        page.body
            .contains("l'original reste 30 jours dans la corbeille")
    );

    let r = alice.post(&format!("/files/{id}/note"), &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let note = r.location().to_string();
    assert!(note.starts_with("/notes/"), "{note}");
    // Rejouée : la même note.
    let r = alice.post(&format!("/files/{id}/note"), &[]).await;
    assert_eq!(r.location(), note);
    assert_eq!(nombre_de_notes(&app).await, 1);
    // Un fichier non Markdown n'a pas le bouton.
    let pdf = envoyer(&app, &t, "x.pdf", b"%PDF-1.4", json!({ "space": "perso" })).await;
    let page = alice.get(&format!("/files/{}", pdf["id"])).await;
    assert!(!page.body.contains(&format!("/files/{}/note", pdf["id"])));
}

#[tokio::test]
async fn la_liste_dit_si_une_vignette_existe() {
    let app = TestApp::new().await;
    let t = jeton(&app, ALICE).await;
    let f = envoyer(&app, &t, "photo.png", b"png", json!({ "space": "perso" })).await;
    let id = f["id"].as_i64().unwrap();
    sqlx::query("UPDATE files SET thumb = 0 WHERE id = ?")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let (_, liste) = app.api(Method::GET, "/api/v1/files", None, Some(&t)).await;
    assert_eq!(liste[0]["has_thumb"], false);
    sqlx::query("UPDATE files SET thumb = 1 WHERE id = ?")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let (_, liste) = app.api(Method::GET, "/api/v1/files", None, Some(&t)).await;
    assert_eq!(liste[0]["has_thumb"], true);
    let (_, un) = app
        .api(Method::GET, &format!("/api/v1/files/{id}"), None, Some(&t))
        .await;
    assert_eq!(un["has_thumb"], true);
}

#[tokio::test]
async fn un_message_qui_cite_le_fichier_ne_bloque_pas_et_ne_dit_rien() {
    let app = TestApp::new().await;
    let t = jeton(&app, ALICE).await;
    let f = envoyer(&app, &t, "cite.md", b"# C", json!({ "space": "perso" })).await;
    let id = f["id"].as_i64().unwrap();
    let bob = app.user_id(BOB).await;
    // Une conversation où Alice n'est pas, qui cite le fichier.
    let ecole = sqlx::query("INSERT INTO organisations (nom, created_at) VALUES ('Ecole', 0)")
        .execute(&app.state.db)
        .await
        .unwrap()
        .last_insert_rowid();
    let conversation = sqlx::query(
        "INSERT INTO conversations (organisation_id, genre, created_at, dernier_at) VALUES (?, 'groupe', 0, 0)",
    )
    .bind(ecole)
    .execute(&app.state.db)
    .await
    .unwrap()
    .last_insert_rowid();
    sqlx::query(
        "INSERT INTO messages (conversation_id, auteur_id, corps, created_at) VALUES (?, ?, ?, 0)",
    )
    .bind(conversation)
    .bind(bob)
    .bind(format!("regarde /files/{id}"))
    .execute(&app.state.db)
    .await
    .unwrap();
    let (status, out) = en_note(&app, &t, id).await;
    assert_eq!(status, StatusCode::CREATED, "{out}");
}

#[tokio::test]
async fn un_membre_d_un_espace_partage_convertit_sans_voir_ce_qu_il_ne_doit_pas() {
    let app = TestApp::new().await;
    let alice = jeton(&app, ALICE).await;
    let bob = jeton(&app, BOB).await;
    let f = envoyer(
        &app,
        &alice,
        "commun.md",
        b"# Commun",
        json!({ "space": "ecole" }),
    )
    .await;
    let id = f["id"].as_i64().unwrap();
    // La garde de la corbeille est celle du propriétaire de l'espace.
    sqlx::query("UPDATE users SET trash_days = 7 WHERE id = ?")
        .bind(app.user_id(ALICE).await)
        .execute(&app.state.db)
        .await
        .unwrap();

    // Pas encore membre : 404, et rien n'est écrit.
    assert_eq!(en_note(&app, &bob, id).await.0, StatusCode::NOT_FOUND);
    assert_eq!(nombre_de_notes(&app).await, 0);

    // Membre : le fichier d'un autre reste, le sien se convertit.
    app.share_space(ALICE, "ecole", BOB).await;
    let (status, refus) = en_note(&app, &bob, id).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refus}");
    assert_eq!(nombre_de_notes(&app).await, 0);
    sqlx::query("UPDATE files SET user_id = ? WHERE id = ?")
        .bind(app.user_id(BOB).await)
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let (status, fait) = en_note(&app, &bob, id).await;
    assert_eq!(status, StatusCode::CREATED, "{fait}");
    assert_eq!(fait["corbeille_jours"], 7);
    let note = fait["note"]["id"].as_i64().unwrap();
    // Le propriétaire retrouve la même note en rejouant.
    let (status, rejeu) = en_note(&app, &alice, id).await;
    assert_eq!(status, StatusCode::OK, "{rejeu}");
    assert_eq!(rejeu["note"]["id"], note);
    assert_eq!(nombre_de_notes(&app).await, 1);

    // Bob quitte l'espace : ni la note ni le rejeu ne lui répondent.
    sqlx::query("DELETE FROM space_members WHERE user_id = ?")
        .bind(app.user_id(BOB).await)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(en_note(&app, &bob, id).await.0, StatusCode::NOT_FOUND);
    let (status, _) = app
        .api(
            Method::GET,
            &format!("/api/v1/notes/{note}"),
            None,
            Some(&bob),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
