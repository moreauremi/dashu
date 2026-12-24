//! Recherche partout (SPEC, « Recherche partout ») : ce que la barre trouve
//! sans « / », et surtout ce qu'elle ne montre jamais.

use crate::common::{ALICE, BOB, Client, TestApp, captured_logs, note_id};
use crate::organisations::{A1, B1, deux_ecoles};
use axum::http::StatusCode;
use serde_json::{Value, json};

const TYPES: [&str; 4] = ["Notes", "Tâches", "Fichiers", "Événements"];

async fn chercher(client: &mut Client, q: &str) -> Value {
    let q: String = form_urlencoded::byte_serialize(q.as_bytes()).collect();
    let r = client.get_fragment(&format!("/cmd/recherche?q={q}")).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let mut json: Value = serde_json::from_str(&r.body).unwrap();
    json["groupes"].take()
}

fn types(groupes: &Value) -> Vec<&str> {
    groupes
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["nom"].as_str().unwrap())
        .collect()
}

/// Une note, une tâche, un fichier et un événement qui portent `mot`, dans
/// l'espace `slug` de `email`.
async fn semer(app: &TestApp, client: &mut Client, email: &str, slug: &str, mot: &str) {
    let db = &app.state.db;
    let (user, space) = (app.user_id(email).await, app.space_id(email, slug).await);
    let note = note_id(&client.post("/notes", &[]).await);
    client
        .post(
            &format!("/notes/{note}"),
            &[
                ("title", &format!("SQL : {mot}")),
                ("body_md", "INNER JOIN garde les lignes des deux côtés."),
            ],
        )
        .await;
    client
        .upload(&format!("TP-{mot}-sujet.pdf"), b"%PDF-1.4")
        .await;
    for (table, id) in [
        ("notes", note),
        (
            "files",
            sqlx::query_scalar("SELECT max(id) FROM files")
                .fetch_one(db)
                .await
                .unwrap(),
        ),
    ] {
        sqlx::query(&format!("UPDATE {table} SET space_id = ? WHERE id = ?"))
            .bind(space)
            .bind(id)
            .execute(db)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO tasks (user_id, space_id, title, created_at) VALUES (?, ?, ?, 0)")
        .bind(user)
        .bind(space)
        .bind(format!("Rendre le TP ({mot})"))
        .execute(db)
        .await
        .unwrap();
    let now = dashu::time::now();
    sqlx::query(
        "INSERT INTO events (user_id, space_id, title, location, starts_at, ends_at, created_at, updated_at)
         VALUES (?, ?, ?, 'B12', ?, ?, 0, 0)",
    )
    .bind(user)
    .bind(space)
    .bind(format!("Contrôle {mot}"))
    .bind(now + 3600)
    .bind(now + 7200)
    .execute(db)
    .await
    .unwrap();
}

#[tokio::test]
async fn un_mot_trouve_tout_dans_tous_les_espaces() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    semer(&app, &mut alice, ALICE, "ecole", "Éléctrojointures").await;

    // Sans accents ni majuscules, par un début de mot, depuis Perso.
    let trouve = chercher(&mut alice, "electrojoint").await;
    assert_eq!(types(&trouve), TYPES);
    for groupe in trouve.as_array().unwrap() {
        let items = groupe["items"].as_array().unwrap();
        assert_eq!(items.len(), 1, "{groupe}");
        assert_eq!(items[0]["espace"], "École");
        let titre = items[0]["titre"].as_str().unwrap();
        assert!(titre.contains("\u{1}Éléctrojointures\u{2}"), "{titre}");
    }
    // Chaque adresse s'ouvre.
    for groupe in trouve.as_array().unwrap() {
        let href = groupe["items"][0]["href"].as_str().unwrap();
        let mut page = alice.get(href).await;
        if page.status == StatusCode::SEE_OTHER {
            page = alice.follow(page).await;
        }
        assert_eq!(page.status, StatusCode::OK, "{href}");
        assert!(page.body.contains("Éléctrojointures"), "{href}");
    }
    // Tous les mots tapés ; un mot du texte de la note ; le lieu d'un événement.
    assert_eq!(
        types(&chercher(&mut alice, "tp electro").await),
        ["Tâches", "Fichiers"]
    );
    assert_eq!(types(&chercher(&mut alice, "inner").await), ["Notes"]);
    assert_eq!(types(&chercher(&mut alice, "b12").await), ["Événements"]);
    // Rien, ou presque rien, de tapé ; syntaxe de l'index ; saisie trop longue.
    for q in [
        "",
        " ",
        "e",
        "*",
        "\"",
        "introuvable",
        "tp OR NEAR(",
        &"é".repeat(5000),
    ] {
        assert_eq!(chercher(&mut alice, q).await, json!([]), "{q:.20}");
    }
    // Un module coupé n'est plus fouillé.
    alice.post("/settings/modules/tasks", &[]).await;
    assert_eq!(
        types(&chercher(&mut alice, "electrojoint").await),
        ["Notes", "Fichiers", "Événements"]
    );
}

#[tokio::test]
async fn cinq_resultats_au_plus_par_type() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    for _ in 0..7 {
        semer(&app, &mut alice, ALICE, "perso", "jointures").await;
    }
    let trouve = chercher(&mut alice, "jointure").await;
    assert_eq!(types(&trouve), TYPES);
    for groupe in trouve.as_array().unwrap() {
        assert_eq!(groupe["items"].as_array().unwrap().len(), 5, "{groupe}");
    }
}

#[tokio::test]
async fn rien_d_un_autre_compte_ni_d_une_autre_ecole() {
    let (app, _, _) = deux_ecoles().await;
    let mut b1 = app.logged_in(B1).await;
    semer(&app, &mut b1, B1, "ecole", "ornithorynque").await;
    assert_eq!(types(&chercher(&mut b1, "ornithorynque").await), TYPES);
    // Une autre école, et un compte sans école.
    for email in [A1, BOB] {
        let mut autre = app.logged_in(email).await;
        assert_eq!(
            chercher(&mut autre, "ornithorynque").await,
            json!([]),
            "{email}"
        );
    }
}

#[tokio::test]
async fn un_espace_partage_se_cherche_tant_qu_on_en_est_membre() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    semer(&app, &mut alice, ALICE, "ecole", "ornithorynque").await;
    semer(&app, &mut alice, ALICE, "perso", "ornithorynque").await;
    assert_eq!(chercher(&mut bob, "ornithorynque").await, json!([]));

    app.share_space(ALICE, "ecole", BOB).await;
    let trouve = chercher(&mut bob, "ornithorynque").await;
    // L'espace partagé seulement ; l'événement reste à son auteur.
    assert_eq!(types(&trouve), ["Notes", "Tâches", "Fichiers"]);
    for groupe in trouve.as_array().unwrap() {
        assert_eq!(groupe["items"].as_array().unwrap().len(), 1, "{groupe}");
    }

    // Un événement que Bob a mis dans l'espace disparaît avec son accès.
    let now = dashu::time::now();
    sqlx::query(
        "INSERT INTO events (user_id, space_id, title, starts_at, ends_at, created_at, updated_at)
         VALUES (?, ?, 'Exposé ornithorynque', ?, ?, 0, 0)",
    )
    .bind(app.user_id(BOB).await)
    .bind(app.space_id(ALICE, "ecole").await)
    .bind(now)
    .bind(now + 60)
    .execute(&app.state.db)
    .await
    .unwrap();
    assert_eq!(types(&chercher(&mut bob, "ornithorynque").await), TYPES);
    sqlx::query("DELETE FROM space_members")
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(chercher(&mut bob, "ornithorynque").await, json!([]));
}

#[tokio::test]
async fn ni_corbeille_ni_espace_archive_ou_supprime_ni_fichier_temporaire() {
    let app = TestApp::new().await;
    let db = &app.state.db;
    let mut alice = app.logged_in(ALICE).await;
    semer(&app, &mut alice, ALICE, "ecole", "ornithorynque").await;

    for colonne in ["archived_at", "deleted_at"] {
        sqlx::query(&format!(
            "UPDATE spaces SET {colonne} = 1 WHERE slug = 'ecole'"
        ))
        .execute(db)
        .await
        .unwrap();
        assert_eq!(
            chercher(&mut alice, "ornithorynque").await,
            json!([]),
            "{colonne}"
        );
        sqlx::query(&format!(
            "UPDATE spaces SET {colonne} = NULL WHERE slug = 'ecole'"
        ))
        .execute(db)
        .await
        .unwrap();
    }
    assert_eq!(types(&chercher(&mut alice, "ornithorynque").await), TYPES);

    // Un fichier de Temporaire n'est pas rangé.
    sqlx::query("UPDATE files SET expires_at = 9999999999")
        .execute(db)
        .await
        .unwrap();
    assert_eq!(
        types(&chercher(&mut alice, "ornithorynque").await),
        ["Notes", "Tâches", "Événements"]
    );
    sqlx::query("UPDATE files SET expires_at = NULL")
        .execute(db)
        .await
        .unwrap();

    // À la corbeille, par les vrais boutons.
    let note: i64 = sqlx::query_scalar("SELECT id FROM notes")
        .fetch_one(db)
        .await
        .unwrap();
    let file: i64 = sqlx::query_scalar("SELECT id FROM files")
        .fetch_one(db)
        .await
        .unwrap();
    alice.post(&format!("/notes/{note}/delete"), &[]).await;
    alice.post(&format!("/files/{file}/delete"), &[]).await;
    assert_eq!(
        types(&chercher(&mut alice, "ornithorynque").await),
        ["Tâches", "Événements"]
    );
}

#[tokio::test]
async fn un_compte_suspendu_ou_deconnecte_ne_cherche_rien() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    semer(&app, &mut alice, ALICE, "ecole", "ornithorynque").await;
    sqlx::query("UPDATE users SET suspended_at = 1, suspension_motif = 'essai' WHERE email = ?")
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    for client in [&mut alice, &mut app.client()] {
        let r = client.get_fragment("/cmd/recherche?q=ornithorynque").await;
        assert_ne!(r.status, StatusCode::OK);
        assert!(
            !r.body.contains("groupes") && !r.body.contains("TP-"),
            "{}",
            r.body
        );
    }
}

#[tokio::test]
async fn la_recherche_est_limitee_et_ne_laisse_pas_de_trace() {
    let journaux = captured_logs();
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    chercher(&mut alice, "motjamaisjournalise").await;
    let id = app.user_id(ALICE).await;
    while app.state.debit_recherche.check_key(&id).is_ok() {}
    // Quelques essais : un droit se rend toutes les 500 ms.
    let mut r = alice
        .get_fragment("/cmd/recherche?q=motjamaisjournalise")
        .await;
    for _ in 0..20 {
        if r.status == StatusCode::TOO_MANY_REQUESTS {
            break;
        }
        r = alice
            .get_fragment("/cmd/recherche?q=motjamaisjournalise")
            .await;
    }
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(!r.header("retry-after").is_empty());
    let journaux = String::from_utf8_lossy(&journaux.0.lock().unwrap()).into_owned();
    assert!(!journaux.contains("motjamaisjournalise"));
    // Un autre compte n'est pas freiné.
    let mut bob = app.logged_in(BOB).await;
    assert_eq!(chercher(&mut bob, "rien").await, json!([]));
}
