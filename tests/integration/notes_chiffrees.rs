//! Notes chiffrées au repos (SPEC, « Notes chiffrées au repos ») : rien du
//! texte en clair dans la base, recherche qui marche, clé exigée au démarrage.

use crate::common::{ALICE, API_TOKEN, TestApp, notes_key_file};
use axum::http::{Method, StatusCode};
use dashu::config::{Config, Env};
use serde_json::json;

/// Les octets de la base et de son journal WAL, tels qu'un disque les garde.
fn raw_bytes(app: &TestApp) -> Vec<u8> {
    // L'adresse de la configuration : `db_path` d'une application relancée est factice.
    let path = app
        .state
        .config
        .database_url
        .trim_start_matches("sqlite://")
        .to_string();
    let mut bytes = std::fs::read(&path).unwrap();
    bytes.extend(std::fs::read(format!("{path}-wal")).unwrap_or_default());
    bytes
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w == needle.as_bytes())
}

async fn create(app: &TestApp, title: &str, body: &str) -> i64 {
    let (status, note) = app
        .api(
            Method::POST,
            "/api/v1/notes",
            Some(json!({ "title": title, "body_md": body, "space": "perso" })),
            Some(API_TOKEN),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{note}");
    note["id"].as_i64().unwrap()
}

#[tokio::test]
async fn titre_et_texte_chiffres_recherche_et_api_inchangees() {
    let app = TestApp::new().await;
    let id = create(
        &app,
        "Plan secret Zanzibar",
        "La phrase du coffre-fort est ouvre-toi sésame.",
    )
    .await;

    // En base : le format chiffré, ni titre ni texte.
    let (title, body): (String, String) =
        sqlx::query_as("SELECT title, body_md FROM notes WHERE id = ?")
            .bind(id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert!(title.starts_with("c1:") && body.starts_with("c1:"));
    assert!(!title.contains("Zanzibar") && !body.contains("sésame"));

    // L'API rend le clair, la recherche trouve (accents ignorés) et surligne.
    let (_, note) = app
        .api(
            Method::GET,
            &format!("/api/v1/notes/{id}"),
            None,
            Some(API_TOKEN),
        )
        .await;
    assert_eq!(note["title"], "Plan secret Zanzibar");
    assert_eq!(
        note["body_md"],
        "La phrase du coffre-fort est ouvre-toi sésame."
    );
    let (_, found) = app
        .api(Method::GET, "/api/v1/notes?q=sesame", None, Some(API_TOKEN))
        .await;
    assert_eq!(found[0]["id"], id);
    assert!(found[0]["excerpt"].as_str().unwrap().contains("sésame"));
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/notes?q=zanzi").await;
    assert!(page.body.contains("<mark>Zanzibar</mark>"), "{}", page.body);

    // Une modification est réindexée : l'ancien mot ne trouve plus rien.
    let (status, _) = app
        .api(
            Method::PATCH,
            &format!("/api/v1/notes/{id}"),
            Some(json!({ "body_md": "Texte remplacé : girafe." })),
            Some(API_TOKEN),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, found) = app
        .api(Method::GET, "/api/v1/notes?q=sesame", None, Some(API_TOKEN))
        .await;
    assert_eq!(found, json!([]));
    let (_, found) = app
        .api(Method::GET, "/api/v1/notes?q=girafe", None, Some(API_TOKEN))
        .await;
    assert_eq!(found[0]["id"], id);

    // Le texte entier n'est nulle part dans le fichier (l'index de recherche
    // garde des mots, pas des phrases).
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(&app.state.db)
        .await
        .unwrap();
    let raw = raw_bytes(&app);
    assert!(!contains(&raw, "Plan secret Zanzibar"));
    assert!(!contains(&raw, "Texte remplacé : girafe."));
}

#[tokio::test]
async fn un_texte_chiffre_ne_s_ouvre_pas_dans_une_autre_note() {
    let app = TestApp::new().await;
    let a = create(&app, "A", "Texte de A").await;
    let b = create(&app, "B", "Texte de B").await;
    // Le texte chiffré de A recopié dans B (accès direct à la base) : refusé
    // (données associées = identifiant de la note), jamais affiché.
    sqlx::query("UPDATE notes SET body_md = (SELECT body_md FROM notes WHERE id = ?) WHERE id = ?")
        .bind(a)
        .bind(b)
        .execute(&app.state.db)
        .await
        .unwrap();
    let (status, _) = app
        .api(
            Method::GET,
            &format!("/api/v1/notes/{b}"),
            None,
            Some(API_TOKEN),
        )
        .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    let (status, _) = app
        .api(
            Method::GET,
            &format!("/api/v1/notes/{a}"),
            None,
            Some(API_TOKEN),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn les_notes_d_avant_sont_chiffrees_au_demarrage() {
    let app = TestApp::new().await;
    // Les espaces se créent à la première connexion.
    app.logged_in(ALICE).await;
    let alice = app.user_id(ALICE).await;
    let space = app.space_id(ALICE, "ecole").await;
    // Une note d'avant 0050 : en clair, `encrypted = 0`, hors de l'index.
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO notes (user_id, space_id, title, body_md, encrypted, created_at, updated_at)
         VALUES (?, ?, 'Ancienne note', 'Mot de passe du wifi : hippopotame42', 0, 0, 0) RETURNING id",
    )
    .bind(alice)
    .bind(space)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    // Le démarrage d'après la mise à jour, seul sur la base.
    app.state.db.close().await;
    let restarted = app
        .restarted(&[
            ("API_TOKEN", API_TOKEN),
            ("API_USER_EMAIL", ALICE),
            ("ALLOWED_EMAILS", ALICE),
        ])
        .await;

    let (title, body, encrypted): (String, String, bool) =
        sqlx::query_as("SELECT title, body_md, encrypted FROM notes WHERE id = ?")
            .bind(id)
            .fetch_one(&restarted.state.db)
            .await
            .unwrap();
    assert!(encrypted && title.starts_with("c1:") && body.starts_with("c1:"));
    // VACUUM et secure_delete : le clair n'est plus nulle part dans le fichier.
    assert!(!contains(&raw_bytes(&restarted), "Mot de passe du wifi"));
    // Lisible et trouvable comme avant.
    let (_, found) = restarted
        .api(Method::GET, "/api/v1/notes?q=hippo", None, Some(API_TOKEN))
        .await;
    assert_eq!(found[0]["title"], "Ancienne note");
    // Idempotent : un second démarrage ne touche à rien.
    let before: String = sqlx::query_scalar("SELECT body_md FROM notes WHERE id = ?")
        .bind(id)
        .fetch_one(&restarted.state.db)
        .await
        .unwrap();
    let again = restarted.restarted(&[]).await;
    let after: String = sqlx::query_scalar("SELECT body_md FROM notes WHERE id = ?")
        .bind(id)
        .fetch_one(&again.state.db)
        .await
        .unwrap();
    assert_eq!(before, after);
}

#[tokio::test]
async fn sans_la_cle_dashu_refuse_de_demarrer() {
    let app = TestApp::new().await;
    create(&app, "Chiffrée", "texte").await;
    let database_url = app.database_url();
    let secret = app.state.config.session_secret.clone();
    let dir = std::env::temp_dir().join(format!(
        "dashu-test-cle-{}-{}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let load = |key: std::path::PathBuf| {
        let pairs = [
            ("DATABASE_URL".to_string(), database_url.clone()),
            ("SESSION_SECRET".to_string(), secret.clone()),
            ("NOTES_KEY_FILE".to_string(), key.display().to_string()),
        ];
        async move {
            let pairs: Vec<(&str, &str)> = pairs
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            Config::load(&Env::from_pairs(pairs)).await.map(|_| ())
        }
    };

    // Clé absente : erreur claire, et aucune clé créée à la place.
    let missing = dir.join("cle-notes");
    let error = load(missing.clone()).await.unwrap_err().to_string();
    assert!(error.contains("clé des notes absente"), "{error}");
    assert!(!missing.exists());

    // Une autre clé : refusée aussi.
    let other = dir.join("autre-cle");
    std::fs::write(&other, "08".repeat(32)).unwrap();
    let error = load(other).await.unwrap_err().to_string();
    assert!(error.contains("n'ouvre pas les notes chiffrées"), "{error}");

    // La bonne clé : dashu démarre.
    load(notes_key_file(std::path::Path::new(
        database_url.trim_start_matches("sqlite://"),
    )))
    .await
    .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
