//! Notes chiffrées au repos (SPEC, « Notes chiffrées au repos ») : rien du
//! texte en clair dans la base, recherche qui marche, clé exigée au démarrage.

use crate::common::{ALICE, API_TOKEN, TestApp, notes_key_file};
use axum::http::{Method, StatusCode};
use dashu::config::{Config, Env};
use serde_json::json;
use sqlx::{ConnectOptions, Connection};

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

/// Les blocs de l'index de recherche, tels que la base les garde.
async fn index_bytes(app: &TestApp) -> Vec<u8> {
    let blocks: Vec<Vec<u8>> = sqlx::query_scalar("SELECT block FROM notes_fts_data")
        .fetch_all(&app.state.db)
        .await
        .unwrap();
    blocks.concat()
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
    let page = alice.get("/files?type=notes&q=zanzi").await;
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
    // Une note d'avant 0051 : en clair, `encrypted = 0`, hors de l'index.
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
    // VACUUM et secure_delete : le clair n'est plus nulle part dans le fichier,
    // ni dans l'index de recherche.
    assert!(!contains(&raw_bytes(&restarted), "Mot de passe du wifi"));
    assert!(!contains(
        &index_bytes(&restarted).await,
        "Mot de passe du wifi"
    ));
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

    // Plus de note, mais un tableau (src/tableaux) : même clé, même refus.
    let espace = app.space_id(ALICE, "perso").await;
    let id = app.user_id(ALICE).await;
    dashu::tableaux::creer(&app.state.db, id, espace, "Plan")
        .await
        .unwrap();
    sqlx::query("DELETE FROM notes")
        .execute(&app.state.db)
        .await
        .unwrap();
    let error = load(missing.clone()).await.unwrap_err().to_string();
    assert!(error.contains("clé des notes absente"), "{error}");
    assert!(!missing.exists());

    // La bonne clé : dashu démarre.
    load(notes_key_file(std::path::Path::new(
        database_url.trim_start_matches("sqlite://"),
    )))
    .await
    .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn l_index_garde_les_mots_sans_leur_ordre_ni_les_notes_effacees() {
    let app = TestApp::new().await;
    let gone = create(&app, "Brouillon", "xylophonique zanzibar").await;
    create(&app, "Routeur", "Le mot de passe du routeur est tournesol").await;

    // detail=column : aucune position, le texte ne se relit pas dans l'ordre.
    let mut conn = app.state.db.acquire().await.unwrap();
    sqlx::query("CREATE VIRTUAL TABLE temp.mots USING fts5vocab(main, notes_fts, instance)")
        .execute(&mut *conn)
        .await
        .unwrap();
    let (words, with_offset): (i64, i64) =
        sqlx::query_as("SELECT count(*), count(offset) FROM temp.mots")
            .fetch_one(&mut *conn)
            .await
            .unwrap();
    assert!(words > 0);
    assert_eq!(with_offset, 0, "positions gardées dans l'index");
    drop(conn);
    // La recherche par début de mot marche toujours.
    let (_, found) = app
        .api(
            Method::GET,
            "/api/v1/notes?q=tournes",
            None,
            Some(API_TOKEN),
        )
        .await;
    assert_eq!(found[0]["title"], "Routeur");

    // Effacée de la corbeille : ses mots quittent aussi les blocs de l'index.
    assert!(contains(&index_bytes(&app).await, "xylophonique"));
    let alice = app.user_id(ALICE).await;
    dashu::trash::note(&app.state.db, dashu::trash::Who::site(alice), gone)
        .await
        .unwrap();
    sqlx::query("UPDATE notes SET deleted_at = 0 WHERE id = ?")
        .bind(gone)
        .execute(&app.state.db)
        .await
        .unwrap();
    dashu::trash::purge_at(&app.state, dashu::time::now())
        .await
        .unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM notes WHERE id = ?")
        .bind(gone)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(left, 0, "note toujours là");
    assert!(!contains(&index_bytes(&app).await, "xylophonique"));
}

#[tokio::test]
async fn la_restauration_choisit_la_cle_qui_ouvre_la_base() {
    use dashu::notes::cle::ouvre_la_base;
    use std::path::Path;

    let app = TestApp::new().await;
    create(&app, "Note", "texte").await;
    let base = app
        .state
        .config
        .database_url
        .trim_start_matches("sqlite://")
        .to_string();
    let key = crate::common::test_key_file(&app.state.config.database_url);
    let other = format!("{base}-autre-cle");
    std::fs::write(&other, format!("{}\n", "ab".repeat(32))).unwrap();

    ouvre_la_base(Path::new(&base), Path::new(&key))
        .await
        .unwrap();
    let error = ouvre_la_base(Path::new(&base), Path::new(&other))
        .await
        .expect_err("autre clé");
    assert!(format!("{error:#}").contains("n'ouvre pas"));
    assert!(
        ouvre_la_base(Path::new(&base), Path::new("/nulle/part"))
            .await
            .is_err()
    );

    // Une base d'avant le chiffrement s'ouvre sans clé.
    let old = format!("{base}-ancienne");
    let mut conn = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&old)
        .create_if_missing(true)
        .connect()
        .await
        .unwrap();
    sqlx::query("CREATE TABLE notes (id INTEGER PRIMARY KEY, title TEXT, body_md TEXT)")
        .execute(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    ouvre_la_base(Path::new(&old), Path::new("/nulle/part"))
        .await
        .unwrap();
    for f in [other, old] {
        std::fs::remove_file(f).unwrap();
    }
}

#[tokio::test]
async fn listes_triees_sur_les_identifiants_meme_ordre_memes_extraits() {
    let app = TestApp::new().await;
    let a = create(&app, "Alpha", "premier texte avec zèbre").await;
    let b = create(&app, "Bravo", "second texte").await;
    let c = create(&app, "Charlie", "troisième texte avec zèbre").await;
    // Dates distinctes, et Alpha épinglée : elle passe devant.
    for (id, at) in [(a, 100), (b, 200), (c, 300)] {
        sqlx::query("UPDATE notes SET updated_at = ?, pinned = (id = ?) WHERE id = ?")
            .bind(at)
            .bind(a)
            .bind(id)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    let (_, list) = app
        .api(Method::GET, "/api/v1/notes?limit=3", None, Some(API_TOKEN))
        .await;
    let titles: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Alpha", "Charlie", "Bravo"]);
    assert_eq!(list[2]["excerpt"], "second texte");

    let (_, found) = app
        .api(Method::GET, "/api/v1/notes?q=zebre", None, Some(API_TOKEN))
        .await;
    assert_eq!(found.as_array().unwrap().len(), 2);
    assert!(found[0]["excerpt"].as_str().unwrap().contains("zèbre"));
}

#[tokio::test]
async fn un_signe_combinant_ne_fait_pas_de_panne() {
    let app = TestApp::new().await;
    create(&app, "Hindi", "kाx").await;
    // U+093E sépare les mots pour SQLite comme pour dashu : pas de phrase.
    assert_eq!(
        dashu::notes::fts_query("kाx").as_deref(),
        Some("\"k\"* \"x\"*")
    );
    let (status, _) = app
        .api(
            Method::GET,
            "/api/v1/notes?q=k%E0%A4%BEx",
            None,
            Some(API_TOKEN),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    // Une requête que FTS5 refuse est reconnue (400 dans l'API, rien ailleurs).
    let error =
        sqlx::query_scalar::<_, i64>("SELECT rowid FROM notes_fts WHERE notes_fts MATCH '\"a b\"'")
            .fetch_all(&app.state.db)
            .await
            .expect_err("phrase refusée");
    assert!(dashu::notes::requete_refusee(&error));
}
