//! Suppression de compte (avis RGPD du 16 décembre 2026) : ce qu'un membre a
//! créé chez les autres leur reste, ses propres espaces et fichiers
//! disparaissent, mémoire injoignable = rien de supprimé, une vieille session
//! n'ouvre pas un compte recréé, l'administrateur ne se supprime pas, et rien
//! ne passe par l'API.

use std::time::Duration;

use crate::common::*;
use axum::http::{Method, StatusCode};

const OWN: &str = "/settings/donnees/supprimer";

/// Envoie un fichier dans l'espace `space` (en un morceau).
async fn upload_in(client: &mut Client, space: i64, name: &str, content: &[u8]) {
    let start = client.start_upload_in(name, content.len(), space).await;
    assert_eq!(start.status, StatusCode::CREATED, "{}", start.body);
    let sent = client.put_chunk(&start.body, 0, content, true).await;
    assert_eq!(sent.status, StatusCode::CREATED, "{}", sent.body);
}

/// Crée une note dans l'espace `slug` (adresse chez le client).
async fn note_in(client: &mut Client, slug: &str, title: &str) -> i64 {
    let created = client.post(&format!("/e/{slug}/notes"), &[]).await;
    assert_eq!(created.status, StatusCode::SEE_OTHER, "{}", created.body);
    let id: i64 = created
        .location()
        .rsplit('/')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let saved = client
        .post(
            &format!("/notes/{id}"),
            &[("title", title), ("body_md", "texte")],
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK);
    id
}

async fn count(app: &TestApp, sql: &str, id: i64) -> i64 {
    sqlx::query_scalar(sql)
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn exists(app: &TestApp, email: &str) -> bool {
    sqlx::query_scalar::<_, i64>("SELECT count(*) FROM users WHERE email = ?")
        .bind(email)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
        == 1
}

#[tokio::test]
async fn le_contenu_partage_reste_au_proprietaire_et_le_reste_disparait() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let (alice_id, bob_id) = (app.user_id(ALICE).await, app.user_id(BOB).await);
    let ecole = app.space_id(ALICE, "ecole").await;
    let slug = app.share_space(ALICE, "ecole", BOB).await;

    // Chez Alice : une note taguée, une note mise à la corbeille, un fichier,
    // un dossier et une tâche, tous créés par Bob.
    let shared_note = note_in(&mut bob, &slug, "Note de Bob chez Alice").await;
    let tagged = bob
        .post(&format!("/notes/{shared_note}/tags"), &[("name", "projet")])
        .await;
    assert_eq!(tagged.status, StatusCode::OK, "{}", tagged.body);
    let trashed = note_in(&mut bob, &slug, "Note de Bob à la corbeille").await;
    let deleted = bob.post(&format!("/notes/{trashed}/delete"), &[]).await;
    assert!(deleted.status.is_success() || deleted.status.is_redirection());
    upload_in(&mut bob, ecole, "de-bob.pdf", b"%PDF bob chez alice").await;
    for sql in [
        "INSERT INTO folders (user_id, space_id, name, created_at) VALUES (?1, ?2, 'Dossier de Bob', 0)",
        "INSERT INTO tasks (user_id, space_id, title, created_at) VALUES (?1, ?2, 'Tâche de Bob', 0)",
    ] {
        sqlx::query(sql)
            .bind(bob_id)
            .bind(ecole)
            .execute(&app.state.db)
            .await
            .unwrap();
    }

    // Chez Bob : une note et un fichier à lui, et son espace Entreprise partagé
    // avec Alice, où elle a écrit.
    note_in(&mut bob, "perso", "Note perso de Bob").await;
    let perso = app.space_id(BOB, "perso").await;
    upload_in(&mut bob, perso, "perso-bob.pdf", b"%PDF perso de bob").await;
    let entreprise_chez_alice = app.share_space(BOB, "entreprise", ALICE).await;
    note_in(&mut alice, &entreprise_chez_alice, "Note d'Alice chez Bob").await;
    assert_eq!(app.stored_files().len(), 2);

    // Son adresse autorisée en base et son journal de quota (qui gardent
    // l'e-mail) ; celui d'Alice doit rester.
    for (sql, email) in [
        (
            "INSERT INTO allowed_emails (email, added_at) VALUES (?, 0)",
            BOB,
        ),
        (
            "INSERT INTO quota_changes (email, before_bytes, after_bytes, changed_at) VALUES (?, 0, 1, 0)",
            "Bob@Example.test",
        ),
        (
            "INSERT INTO quota_changes (email, before_bytes, after_bytes, changed_at) VALUES (?, 0, 1, 0)",
            ALICE,
        ),
    ] {
        sqlx::query(sql)
            .bind(email)
            .execute(&app.state.db)
            .await
            .unwrap();
    }

    // La page prévient et propose l'export d'abord.
    let page = bob.get(OWN).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("/settings/donnees/export.zip"));
    assert!(page.body.contains("Entreprise"), "espace partagé annoncé");
    let done = bob.post(OWN, &[("password", PASSWORD)]).await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    assert_eq!(done.location(), "/login?compte=supprime");
    let login = bob.get("/login?compte=supprime").await;
    assert!(login.body.contains("Ton compte est supprimé"));

    // Le compte et ses espaces ont disparu ; sa session ne vaut plus rien.
    assert!(!exists(&app, BOB).await);
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM spaces WHERE user_id = ?",
            bob_id
        )
        .await,
        0
    );
    for table in ["notes", "files", "folders", "tasks", "tags"] {
        let sql = format!("SELECT count(*) FROM {table} WHERE user_id = ?");
        assert_eq!(count(&app, &sql, bob_id).await, 0, "{table}");
    }
    assert_eq!(bob.get("/").await.status, StatusCode::SEE_OTHER);
    // Aucune relance de dashu : la liste d'adresses est relue en base (A5).
    assert!(!app.state.restart.asked());
    for (sql, left) in [
        (
            "SELECT count(*) FROM allowed_emails WHERE email LIKE 'bob@%'",
            0,
        ),
        (
            "SELECT count(*) FROM quota_changes WHERE lower(email) LIKE 'bob@%'",
            0,
        ),
        (
            "SELECT count(*) FROM quota_changes WHERE lower(email) LIKE 'alice@%'",
            1,
        ),
    ] {
        let n: i64 = sqlx::query_scalar(sql)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
        assert_eq!(n, left, "{sql}");
    }

    // Chez Alice, tout reste, à son nom, tag et corbeille compris.
    for (sql, what) in [
        (
            "SELECT count(*) FROM files WHERE user_id = ? AND name = 'de-bob.pdf'",
            1,
        ),
        (
            "SELECT count(*) FROM folders WHERE user_id = ? AND name = 'Dossier de Bob'",
            1,
        ),
        (
            "SELECT count(*) FROM tasks WHERE user_id = ? AND title = 'Tâche de Bob'",
            1,
        ),
    ] {
        assert_eq!(count(&app, sql, alice_id).await, what, "{sql}");
    }
    // Titres chiffrés en base : comptés une fois déchiffrés.
    let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM notes WHERE user_id = ?")
        .bind(alice_id)
        .fetch_all(&app.state.db)
        .await
        .unwrap();
    let mut de_bob = 0;
    for id in ids {
        de_bob += usize::from(app.note_text(id).await.0.starts_with("Note de Bob"));
    }
    assert_eq!(de_bob, 2, "notes de Bob chez Alice");
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM note_tags nt JOIN tags t ON t.id = nt.tag_id
             WHERE nt.note_id = ? AND t.name = 'projet'",
            shared_note
        )
        .await,
        1,
        "le tag reste sur la note"
    );
    let list = alice.get("/e/ecole/files?type=notes").await;
    assert!(list.body.contains("Note de Bob chez Alice"));

    // Ce qui était chez Bob est parti, disque compris : seul le fichier
    // envoyé chez Alice reste.
    let gone: i64 = sqlx::query_scalar("SELECT count(*) FROM notes WHERE title = ?")
        .bind("Note d'Alice chez Bob")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(gone, 0, "l'espace de Bob part avec ce qu'il contient");
    assert_eq!(app.stored_files().len(), 1);
}

#[tokio::test]
async fn memoire_injoignable_rien_n_est_supprime() {
    // Un service qui ne répond pas (port fermé), et un locataire à Bob.
    let app = TestApp::with_memoire_service(
        "http://127.0.0.1:9",
        "jeton-de-test",
        Some("jeton-service"),
        Duration::from_secs(2),
    )
    .await;
    let bob_id = app.user_id(BOB).await;
    sqlx::query(
        "INSERT INTO memoire_locataires (user_id, locataire, cree_le) VALUES (?, '0123456789abcdef', 0)",
    )
    .bind(bob_id)
    .execute(&app.state.db)
    .await
    .unwrap();
    let mut bob = app.logged_in(BOB).await;
    note_in(&mut bob, "perso", "Toujours là").await;

    let refused = bob.post(OWN, &[("password", PASSWORD)]).await;
    assert_eq!(refused.status, StatusCode::SEE_OTHER);
    assert_eq!(refused.location(), OWN);
    let page = bob.follow(refused).await;
    // L'apostrophe est échappée dans la page (`&#39;`).
    assert!(
        page.body
            .contains("La mémoire du compte n&#39;a pas pu être supprimée"),
        "{}",
        page.body
    );

    assert!(exists(&app, BOB).await);
    assert_eq!(
        count(&app, "SELECT count(*) FROM notes WHERE user_id = ?", bob_id).await,
        1
    );
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM memoire_locataires WHERE user_id = ?",
            bob_id
        )
        .await,
        1
    );
    assert_eq!(
        bob.get("/").await.status,
        StatusCode::OK,
        "toujours connecté"
    );
}

/// Sans jeton `service`, un compte qui a un locataire ne peut pas le faire
/// supprimer : rien n'est supprimé, et le message est celui du service non
/// configuré (pas une panne passagère).
#[tokio::test]
async fn sans_jeton_service_un_locataire_bloque_la_suppression() {
    let app = TestApp::with_memoire_service(
        "http://127.0.0.1:9",
        "jeton-de-test",
        None,
        Duration::from_secs(2),
    )
    .await;
    let bob_id = app.user_id(BOB).await;
    sqlx::query(
        "INSERT INTO memoire_locataires (user_id, locataire, cree_le) VALUES (?, '0123456789abcdef', 0)",
    )
    .bind(bob_id)
    .execute(&app.state.db)
    .await
    .unwrap();
    let mut bob = app.logged_in(BOB).await;
    let refused = bob.post(OWN, &[("password", PASSWORD)]).await;
    let page = bob.follow(refused).await;
    assert!(
        page.body.contains("service de mémoire non configuré"),
        "{}",
        page.body
    );
    assert!(exists(&app, BOB).await);
}

/// Suppression du compte (avis RGPD du 16 décembre 2026) : sa mémoire part
/// d'abord, dossier compris (sinon il resterait orphelin).
#[tokio::test]
async fn supprimer_son_compte_supprime_sa_memoire() {
    let reel = crate::memoire_bout_en_bout::demarrer().await;
    let app = crate::memoire_locataires::dashu(&reel, true).await;
    let mut bob = crate::memoire_locataires::activer(&app, BOB).await;
    bob.get("/memoire").await;
    let id = crate::memoire_locataires::locataire_de(&app, BOB)
        .await
        .unwrap();
    let dossier = reel.dir.join("comptes").join(&id);
    assert!(dossier.is_dir());

    let r = bob.post(OWN, &[("password", PASSWORD)]).await;
    assert_eq!(r.location(), "/login?compte=supprime", "{}", r.body);
    assert!(!dossier.exists());
    let restant: i64 = sqlx::query_scalar("SELECT count(*) FROM memoire_locataires")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(restant, 0);
}

#[tokio::test]
async fn une_vieille_session_n_ouvre_pas_un_compte_recree() {
    let app = TestApp::new().await;
    let mut old = app.logged_in(BOB).await;
    assert_eq!(old.get("/").await.status, StatusCode::OK);
    let bob_id = app.user_id(BOB).await;
    // Les sessions telles qu'en base : une sauvegarde, ou une session que la
    // table des appareils n'a jamais vue.
    sqlx::query("CREATE TABLE saved_sessions AS SELECT * FROM sessions")
        .execute(&app.state.db)
        .await
        .unwrap();

    let mut bob = app.logged_in(BOB).await;
    let done = bob.post(OWN, &[("password", PASSWORD)]).await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    // Ses sessions sont effacées.
    assert_eq!(old.get("/").await.status, StatusCode::SEE_OTHER);

    // Un compte recréé reprend le même identifiant (pas d'AUTOINCREMENT)…
    app.add_user(BOB).await;
    assert_eq!(app.user_id(BOB).await, bob_id);
    // … mais pas la génération de sessions : la vieille session, remise en
    // base, ne l'ouvre pas.
    sqlx::query("INSERT OR IGNORE INTO sessions SELECT * FROM saved_sessions")
        .execute(&app.state.db)
        .await
        .unwrap();
    let refused = old.get("/").await;
    assert_eq!(refused.status, StatusCode::SEE_OTHER);
    assert_eq!(refused.location(), "/login");
    // Le nouveau compte, lui, s'ouvre normalement.
    let mut fresh = app.logged_in(BOB).await;
    assert_eq!(fresh.get("/").await.status, StatusCode::OK);
}

#[tokio::test]
async fn l_administrateur_ne_se_supprime_pas_et_supprime_les_autres() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let (alice_id, bob_id) = (app.user_id(ALICE).await, app.user_id(BOB).await);
    let admin_url = |id: i64| format!("/settings/instance/comptes/{id}/supprimer");

    // Alice, administratrice : ni par Données, ni par Instance.
    let page = alice.get(OWN).await;
    assert!(
        page.body
            .contains("Le compte administrateur ne se supprime pas")
    );
    assert!(!page.body.contains("name=\"password\""));
    for path in [OWN.to_string(), admin_url(alice_id)] {
        let r = alice.post(&path, &[("password", PASSWORD)]).await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{path}");
    }
    assert!(exists(&app, ALICE).await);

    // Bob n'a pas accès aux pages de l'administrateur.
    assert_eq!(
        bob.get(&admin_url(alice_id)).await.status,
        StatusCode::NOT_FOUND
    );
    let r = bob
        .post(&admin_url(alice_id), &[("password", PASSWORD)])
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert!(exists(&app, ALICE).await);

    // Alice supprime Bob depuis Réglages › Instance, avec son mot de passe.
    let instance = alice.get("/settings/instance").await;
    assert!(instance.body.contains(&admin_url(bob_id)));
    let wrong = alice
        .post(&admin_url(bob_id), &[("password", "pas le bon")])
        .await;
    assert_eq!(wrong.location(), admin_url(bob_id));
    assert!(exists(&app, BOB).await);
    let done = alice
        .post(&admin_url(bob_id), &[("password", PASSWORD)])
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER);
    assert_eq!(done.location(), "/settings/instance");
    assert!(!exists(&app, BOB).await);
    assert_eq!(bob.get("/").await.status, StatusCode::SEE_OTHER);
    // Un compte inconnu : 404.
    assert_eq!(
        alice.get(&admin_url(bob_id)).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn jeton_csrf_et_mot_de_passe_exiges() {
    let app = TestApp::new().await;
    let mut bob = app.logged_in(BOB).await;
    let r = bob.post_without_csrf(OWN, &[("password", PASSWORD)]).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    for password in ["", "mauvais mot de passe"] {
        let r = bob.post(OWN, &[("password", password)]).await;
        assert_eq!(r.location(), OWN);
        let page = bob.follow(r).await;
        assert!(page.body.contains("Mot de passe incorrect"));
    }
    assert!(exists(&app, BOB).await);

    // Un compte sans mot de passe (Google) : une connexion récente suffit.
    sqlx::query("UPDATE users SET password_hash = NULL WHERE email = ?")
        .bind(BOB)
        .execute(&app.state.db)
        .await
        .unwrap();
    let page = bob.get(OWN).await;
    assert!(!page.body.contains("name=\"password\""));
    let done = bob.post(OWN, &[]).await;
    assert_eq!(done.location(), "/login?compte=supprime");
    assert!(!exists(&app, BOB).await);
}

/// Le mot de passe redemandé est limité comme la connexion (même limiteur,
/// par adresse IP) : trop d'essais, et même le bon mot de passe est refusé.
#[tokio::test]
async fn trop_d_essais_de_mot_de_passe_bloquent_la_suppression() {
    let app = TestApp::new().await;
    let mut bob = app.logged_in(BOB).await;
    let mut bloque = false;
    for _ in 0..6 {
        let r = bob.post(OWN, &[("password", "mauvais mot de passe")]).await;
        if r.status == StatusCode::TOO_MANY_REQUESTS {
            assert!(r.body.contains("Trop de tentatives"));
            bloque = true;
            break;
        }
    }
    assert!(bloque);
    let r = bob.post(OWN, &[("password", PASSWORD)]).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(exists(&app, BOB).await);
}

#[tokio::test]
async fn un_compte_google_connecte_depuis_plus_de_10_minutes_est_refuse() {
    use tower_sessions::SessionStore;
    use tower_sessions::session::Id;

    let app = TestApp::new().await;
    let mut bob = app.logged_in(BOB).await;
    sqlx::query("UPDATE users SET password_hash = NULL WHERE email = ?")
        .bind(BOB)
        .execute(&app.state.db)
        .await
        .unwrap();
    // La connexion date d'il y a 601 secondes : réécrite dans le store.
    let store = dashu::db::session_store(&app.state.db);
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM sessions")
        .fetch_all(&app.state.db)
        .await
        .unwrap();
    let mut rewritten = 0;
    for id in ids {
        let id: Id = id.parse().unwrap();
        let mut record = store.load(&id).await.unwrap().unwrap();
        if record.data.contains_key("signed_in_at") {
            record.data.insert(
                "signed_in_at".into(),
                serde_json::json!(dashu::time::now() - 601),
            );
            store.save(&record).await.unwrap();
            rewritten += 1;
        }
    }
    assert_eq!(rewritten, 1);

    let page = bob.get(OWN).await;
    assert!(
        page.body.contains("Pour confirmer, reconnecte-toi"),
        "{}",
        page.body
    );
    assert!(!page.body.contains("Supprimer mon compte</button>"));
    let r = bob.post(OWN, &[]).await;
    assert_eq!(r.location(), OWN);
    let page = bob.follow(r).await;
    assert!(
        page.body.contains("Reconnecte-toi pour confirmer"),
        "{}",
        page.body
    );
    assert!(exists(&app, BOB).await);
}

#[tokio::test]
async fn base_en_echec_apres_la_memoire_message_clair_et_compte_intact() {
    let app = TestApp::new().await;
    let mut bob = app.logged_in(BOB).await;
    let bob_id = app.user_id(BOB).await;
    note_in(&mut bob, "perso", "Toujours là").await;
    // La base refuse d'effacer le compte : la transaction est annulée.
    sqlx::query(
        "CREATE TRIGGER pas_de_suppression BEFORE DELETE ON users
         BEGIN SELECT RAISE(ABORT, 'refusé par le test'); END",
    )
    .execute(&app.state.db)
    .await
    .unwrap();

    let r = bob.post(OWN, &[("password", PASSWORD)]).await;
    assert_eq!(r.location(), OWN, "{}", r.body);
    let page = bob.follow(r).await;
    assert!(
        page.body
            .contains("mais pas le reste (erreur de la base) : réessaie"),
        "{}",
        page.body
    );
    assert!(exists(&app, BOB).await);
    assert_eq!(
        count(&app, "SELECT count(*) FROM notes WHERE user_id = ?", bob_id).await,
        1
    );
    assert_eq!(
        bob.get("/").await.status,
        StatusCode::OK,
        "toujours connecté"
    );
}

#[tokio::test]
async fn ni_l_api_ni_mcp_ne_suppriment_un_compte() {
    let app = TestApp::new().await;
    let mut bob = app.logged_in(BOB).await;
    let created = bob
        .post("/settings/tokens", &[("name", "Script"), ("duree", "90")])
        .await;
    let token = between(
        &created.body,
        "id=\"new-token\" type=\"text\" value=\"",
        "\"",
    )
    .expect("jeton affiché")
    .to_string();
    let bearer = format!("Bearer {token}");
    for (method, path) in [
        (Method::POST, OWN),
        (Method::POST, "/api/v1/settings/donnees/supprimer"),
        (Method::DELETE, "/api/v1/me"),
        (Method::DELETE, "/api/v1/account"),
    ] {
        let r = app
            .raw_request(
                method.clone(),
                path,
                &[
                    ("authorization", &bearer),
                    ("content-type", "application/x-www-form-urlencoded"),
                ],
                format!("password={}", PASSWORD.replace(' ', "+")).into_bytes(),
            )
            .await;
        assert!(
            !r.status.is_success() && r.location() != "/login?compte=supprime",
            "{method} {path} {}",
            r.status
        );
    }
    // MCP : aucun outil ne supprime un compte.
    let (_, tools) = app
        .api(
            Method::POST,
            "/mcp",
            Some(serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })),
            Some(&token),
        )
        .await;
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .expect("outils")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(!names.is_empty());
    assert!(
        names
            .iter()
            .all(|n| !n.contains("compte") && !n.contains("account")),
        "{names:?}"
    );
    assert!(exists(&app, BOB).await);
}

/// Là où la cascade ne va pas : l'adresse d'un lien de vérification déjà
/// utilisé, « supprimé par » dans la corbeille d'un autre, et le profil signalé.
#[tokio::test]
async fn ni_l_adresse_ni_le_numero_du_compte_ne_restent() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let (alice_id, bob_id) = (app.user_id(ALICE).await, app.user_id(BOB).await);
    let slug = app.share_space(ALICE, "ecole", BOB).await;
    let note = note_in(&mut bob, &slug, "Jetée par Bob").await;
    bob.post(&format!("/notes/{note}/delete"), &[]).await;
    let supprime_par = "SELECT count(*) FROM notes WHERE deleted_by = ?";
    assert_eq!(count(&app, supprime_par, bob_id).await, 1);
    let ecole = app.space_id(ALICE, "ecole").await;
    for sql in [
        "INSERT INTO files (user_id, space_id, name, mime, size, sha256, storage_key, created_at,
                            updated_at, deleted_at, deleted_by)
         VALUES (?1, ?3, 'a', 'b', 0, 'c', 'd', 0, 0, 1, ?2)",
        "INSERT INTO folders (user_id, space_id, name, created_at, deleted_at, deleted_by)
         VALUES (?1, ?3, 'a', 0, 1, ?2)",
        "INSERT INTO signalements (created_at, auteur_id, cible_type, cible_id, vise_id, motif)
         VALUES (0, ?1, 'profil', ?2, ?2, 'autre')",
        "INSERT INTO email_tokens (token_hash, kind, email, created_at, expires_at, used_at)
         VALUES ('utilise', 'inscription_org', 'bob@example.test', 0, 1, 1),
                ('ouvert', 'inscription_org', 'bob@example.test', 0, 9999999999, NULL),
                ('autre', 'inscription_org', 'alice@example.test', 0, 1, 1)",
    ] {
        sqlx::query(sql)
            .bind(alice_id)
            .bind(bob_id)
            .bind(ecole)
            .execute(&app.state.db)
            .await
            .unwrap();
    }

    let done = bob.post(OWN, &[("password", PASSWORD)]).await;
    assert_eq!(done.location(), "/login?compte=supprime", "{}", done.body);

    for sql in [
        supprime_par,
        "SELECT count(*) FROM files WHERE deleted_by = ?",
        "SELECT count(*) FROM folders WHERE deleted_by = ?",
        "SELECT count(*) FROM signalements WHERE cible_id = ?1 OR vise_id = ?1",
    ] {
        assert_eq!(count(&app, sql, bob_id).await, 0, "{sql}");
    }
    // Le signalement et la corbeille d'Alice restent ; le lien utilisé compte
    // encore, sans l'adresse.
    let n = "SELECT (SELECT count(*) FROM signalements WHERE auteur_id = ?1)
                  + (SELECT count(*) FROM files WHERE deleted_at = 1 AND user_id = ?1)";
    assert_eq!(count(&app, n, alice_id).await, 2);
    let liens: Vec<(String, String)> =
        sqlx::query_as("SELECT token_hash, email FROM email_tokens ORDER BY token_hash")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    let attendu = [("autre", ALICE), ("utilise", "")].map(|(a, b)| (a.into(), b.into()));
    assert_eq!(liens, attendu);
}

/// Un envoi commencé et une conversion en cours quittent aussi le disque : ceux
/// du compte, et ceux d'un membre de ses espaces ; jamais ceux d'ailleurs.
#[tokio::test]
async fn les_envois_et_les_conversions_en_cours_quittent_le_disque() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let (alice_id, bob_id) = (app.user_id(ALICE).await, app.user_id(BOB).await);
    let perso = app.space_id(ALICE, "perso").await;
    let chez_bob = app.space_id(BOB, "ecole").await;
    app.share_space(BOB, "ecole", ALICE).await;
    let garde = alice.start_upload_in("a.pdf", 10, perso).await.body;
    alice.put_chunk(&garde, 0, b"garde", true).await;
    for client in [&mut alice, &mut bob] {
        let id = client.start_upload_in("b.pdf", 10, chez_bob).await.body;
        client.put_chunk(&id, 0, b"debut", true).await;
    }
    let dossier = |id: i64| dashu::tools::job_dir(&app.work_dir, id);
    for (id, compte, espace) in [
        (1, alice_id, perso),
        (2, alice_id, chez_bob),
        (3, bob_id, chez_bob),
    ] {
        sqlx::query(
            "INSERT INTO jobs (id, user_id, space_id, kind, source_name, source_size, created_at, updated_at)
             VALUES (?, ?, ?, 'compress', 'a.pdf', 1, 0, 0)",
        )
        .bind(id)
        .bind(compte)
        .bind(espace)
        .execute(&app.state.db)
        .await
        .unwrap();
        std::fs::create_dir_all(dossier(id)).unwrap();
        std::fs::write(dossier(id).join("source.pdf"), b"contenu").unwrap();
    }
    assert_eq!(app.stored_files().len(), 3);

    let done = bob.post(OWN, &[("password", PASSWORD)]).await;
    assert_eq!(done.location(), "/login?compte=supprime", "{}", done.body);

    let restants = app.stored_files();
    assert_eq!(restants.len(), 1, "{restants:?}");
    assert!(restants[0].ends_with(format!("{garde}.part")));
    assert_eq!(
        [1, 2, 3].map(|id| dossier(id).exists()),
        [true, false, false]
    );
}

/// Le nom d'un fichier effacé quitte aussi l'index de recherche, par la
/// suppression du compte comme par la purge de la corbeille.
#[tokio::test]
async fn les_noms_des_fichiers_quittent_l_index() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    alice.upload("temoin.pdf", b"1").await;
    alice.upload("wagonnet.pdf", b"2").await;
    bob.upload("xylophone.pdf", b"3").await;
    let dans_l_index = async |mot: &str| -> bool {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM files_fts_data WHERE instr(block, CAST(? AS BLOB)) > 0",
        )
        .bind(mot)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
            > 0
    };
    assert!(dans_l_index("xylophone").await && dans_l_index("wagonnet").await);

    let done = bob.post(OWN, &[("password", PASSWORD)]).await;
    assert_eq!(done.location(), "/login?compte=supprime", "{}", done.body);
    assert!(!dans_l_index("xylophone").await);

    let id: i64 = sqlx::query_scalar("SELECT id FROM files WHERE name = 'wagonnet.pdf'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    alice.post(&format!("/files/{id}/delete"), &[]).await;
    dashu::trash::purge_at(&app.state, dashu::time::now() + 31 * 86_400)
        .await
        .unwrap();
    assert!(!dans_l_index("wagonnet").await);
    assert!(dans_l_index("temoin").await);
}
