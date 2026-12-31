//! Réglages › Données (SPEC, « Réglages en menus », lot 4) : stockage par
//! espace, durée de la corbeille (7, 30 ou 90 jours) réglée par compte, que
//! la corbeille d'un espace suit selon son propriétaire.

use crate::common::{ALICE, API_TOKEN, BOB, TestApp};
use axum::http::{Method, StatusCode};
use dashu::files::quota::size_label;
use dashu::time;
use dashu::trash::{self, Who};
use serde_json::json;

const DAY: i64 = 24 * 3600;

async fn days(app: &TestApp, email: &str) -> i64 {
    sqlx::query_scalar("SELECT trash_days FROM users WHERE email = ?")
        .bind(email)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn set_days(app: &TestApp, email: &str, days: i64) {
    sqlx::query("UPDATE users SET trash_days = ? WHERE email = ?")
        .bind(days)
        .bind(email)
        .execute(&app.state.db)
        .await
        .unwrap();
}

async fn note(app: &TestApp, owner: &str, slug: &str, title: &str) -> i64 {
    let user = app.user_id(owner).await;
    let space = app.space_id(owner, slug).await;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO notes (user_id, space_id, title, body_md, encrypted, created_at, updated_at)
         VALUES (?, ?, ?, '', 0, 0, 0) RETURNING id",
    )
    .bind(user)
    .bind(space)
    .bind(title)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    app.seal_plain_notes().await;
    id
}

async fn file(
    app: &TestApp,
    owner: &str,
    slug: &str,
    name: &str,
    size: i64,
    temporary: bool,
) -> i64 {
    let user = app.user_id(owner).await;
    let space = app.space_id(owner, slug).await;
    let expires = temporary.then(|| time::now() + DAY);
    sqlx::query_scalar(
        "INSERT INTO files (user_id, space_id, name, mime, size, sha256, storage_key,
                            created_at, updated_at, expires_at)
         VALUES (?, ?, ?, 'text/plain', ?, '', ?, 0, 0, ?) RETURNING id",
    )
    .bind(user)
    .bind(space)
    .bind(name)
    .bind(size)
    .bind(format!("cle-{name}"))
    .bind(expires)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

/// Supprimée par `who` il y a `ago` jours.
async fn trash_note(app: &TestApp, who: &str, id: i64, ago: i64) {
    let user = app.user_id(who).await;
    trash::note(&app.state.db, Who::site(user), id)
        .await
        .unwrap();
    sqlx::query("UPDATE notes SET deleted_at = ? WHERE id = ?")
        .bind(time::now() - ago * DAY)
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
}

async fn exists(app: &TestApp, table: &str, id: i64) -> bool {
    sqlx::query_scalar::<_, i64>(&format!("SELECT count(*) FROM {table} WHERE id = ?"))
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
        == 1
}

#[tokio::test]
async fn la_duree_se_regle_et_les_valeurs_inconnues_sont_refusees() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    assert_eq!(days(&app, ALICE).await, 30, "comme avant");
    let page = alice.get("/settings/donnees").await;
    assert!(page.body.contains("name=\"days\" value=\"30\" checked"));

    let response = alice
        .post("/settings/donnees/corbeille", &[("days", "7")])
        .await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    assert_eq!(response.location(), "/settings/donnees");
    assert_eq!(days(&app, ALICE).await, 7);
    for bad in ["12", "0", "trente", ""] {
        let response = alice
            .post("/settings/donnees/corbeille", &[("days", bad)])
            .await;
        assert_eq!(response.status, StatusCode::BAD_REQUEST, "{bad}");
    }
    assert_eq!(days(&app, ALICE).await, 7);
    let page = alice.get("/settings/donnees").await;
    assert!(page.body.contains("name=\"days\" value=\"7\" checked"));
}

#[tokio::test]
async fn la_purge_suit_le_proprietaire_de_l_espace() {
    let app = TestApp::new().await;
    // Les espaces d'un compte naissent à sa première connexion.
    app.logged_in(ALICE).await;
    app.logged_in(BOB).await;
    app.share_space(ALICE, "ecole", BOB).await;
    set_days(&app, ALICE, 7).await;
    set_days(&app, BOB, 90).await;

    // Dans l'espace d'Alice (7 jours), même supprimée par Bob (90 jours).
    let old_by_bob = note(&app, ALICE, "ecole", "Supprimée par Bob").await;
    sqlx::query("UPDATE notes SET user_id = ? WHERE id = ?")
        .bind(app.user_id(BOB).await)
        .bind(old_by_bob)
        .execute(&app.state.db)
        .await
        .unwrap();
    trash_note(&app, BOB, old_by_bob, 10).await;
    let recent = note(&app, ALICE, "ecole", "Récente").await;
    trash_note(&app, ALICE, recent, 6).await;
    // Dans l'espace de Bob (90 jours).
    let bobs = note(&app, BOB, "perso", "À Bob").await;
    trash_note(&app, BOB, bobs, 10).await;
    // Un fichier, et un espace entier, chez Alice.
    let doc = file(&app, ALICE, "ecole", "cours.txt", 10, false).await;
    trash::file(&app.state.db, Who::site(app.user_id(ALICE).await), doc)
        .await
        .unwrap();
    sqlx::query("UPDATE files SET deleted_at = ? WHERE id = ?")
        .bind(time::now() - 8 * DAY)
        .bind(doc)
        .execute(&app.state.db)
        .await
        .unwrap();
    let entreprise = app.space_id(ALICE, "entreprise").await;
    sqlx::query("UPDATE spaces SET deleted_at = ? WHERE id = ?")
        .bind(time::now() - 8 * DAY)
        .bind(entreprise)
        .execute(&app.state.db)
        .await
        .unwrap();

    trash::purge_at(&app.state, time::now()).await.unwrap();
    assert!(
        !exists(&app, "notes", old_by_bob).await,
        "7 jours, ceux d'Alice"
    );
    assert!(exists(&app, "notes", recent).await);
    assert!(exists(&app, "notes", bobs).await, "90 jours, ceux de Bob");
    assert!(!exists(&app, "files", doc).await);
    assert!(!exists(&app, "spaces", entreprise).await);

    // 90 jours chez Alice : 60 jours restent, 100 partent.
    set_days(&app, ALICE, 90).await;
    let sixty = note(&app, ALICE, "ecole", "60 jours").await;
    trash_note(&app, ALICE, sixty, 60).await;
    let hundred = note(&app, ALICE, "ecole", "100 jours").await;
    trash_note(&app, ALICE, hundred, 100).await;
    trash::purge_at(&app.state, time::now()).await.unwrap();
    assert!(exists(&app, "notes", sixty).await);
    assert!(!exists(&app, "notes", hundred).await);
    assert!(exists(&app, "notes", recent).await);
}

#[tokio::test]
async fn les_messages_et_la_corbeille_donnent_la_vraie_duree() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    app.share_space(ALICE, "ecole", BOB).await;
    set_days(&app, ALICE, 7).await;
    set_days(&app, BOB, 90).await;

    let mine = note(&app, ALICE, "perso", "Brouillon").await;
    alice.post(&format!("/notes/{mine}/delete"), &[]).await;
    assert!(
        alice
            .get("/")
            .await
            .body
            .contains("Note « Brouillon » mise dans la corbeille, pour 7 jours")
    );
    let page = alice.get("/files?dossier=corbeille").await;
    assert!(page.body.contains("Chaque élément reste 7 jours"));
    assert!(
        page.body.contains("s&#39;efface dans 7 jours")
            || page.body.contains("s&#39;efface dans 6 jours")
    );

    // Bob supprime dans l'espace d'Alice : la durée d'Alice.
    let shared = note(&app, ALICE, "ecole", "Commune").await;
    sqlx::query("UPDATE notes SET user_id = ? WHERE id = ?")
        .bind(app.user_id(BOB).await)
        .bind(shared)
        .execute(&app.state.db)
        .await
        .unwrap();
    bob.post(&format!("/notes/{shared}/delete"), &[]).await;
    assert!(
        bob.get("/")
            .await
            .body
            .contains("Note « Commune » mise dans la corbeille, pour 7 jours")
    );
    // Et dans le sien, la sienne.
    let his = note(&app, BOB, "perso", "À lui").await;
    bob.post(&format!("/notes/{his}/delete"), &[]).await;
    assert!(
        bob.get("/")
            .await
            .body
            .contains("Note « À lui » mise dans la corbeille, pour 90 jours")
    );
}

#[tokio::test]
async fn le_stockage_par_espace() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    app.logged_in(BOB).await;
    let page = alice.get("/settings/donnees").await;
    assert!(
        page.body.contains("Aucun fichier pour l&#39;instant")
            || page.body.contains("Aucun fichier pour l'instant")
    );

    file(&app, ALICE, "ecole", "a.txt", 3000, false).await;
    file(&app, ALICE, "ecole", "b.txt", 3000, false).await;
    file(&app, ALICE, "perso", "c.txt", 1000, false).await;
    let gone = file(&app, ALICE, "perso", "d.txt", 500, false).await;
    trash::file(&app.state.db, Who::site(app.user_id(ALICE).await), gone)
        .await
        .unwrap();
    file(&app, ALICE, "perso", "e.txt", 700, true).await;
    // Un fichier de Bob ne compte pas pour Alice.
    file(&app, BOB, "perso", "f.txt", 9000, false).await;

    let page = alice.get("/settings/donnees").await;
    let card = crate::common::between(&page.body, "id=\"stockage\"", "</section>").expect("carte");
    let ecole = card.find("École").expect("École");
    let perso = card
        .find(">Perso<")
        .or_else(|| card.find("Perso</span>"))
        .expect("Perso");
    let corbeille = card.find("Corbeille").expect("Corbeille");
    assert!(
        ecole < perso && perso < corbeille,
        "du plus lourd au plus léger, la corbeille à la fin"
    );
    assert!(card.contains(&size_label(6000)));
    assert!(card.contains("2 fichiers"));
    assert!(card.contains(&size_label(1000)));
    assert!(card.contains(&size_label(500)));
    // Le total suit la jauge de Fichiers : corbeille comprise, sans Temporaire.
    assert!(card.contains(&format!("{} / ", size_label(7500))));
    assert!(card.contains(&format!(
        "Temporaire (fichiers déposés dans Convertir)\u{a0}: {}",
        size_label(700)
    )));
    assert!(!card.contains(&size_label(9000)));
}

#[tokio::test]
async fn sans_fichiers_la_carte_le_dit() {
    let app = TestApp::without_files().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/settings/donnees").await;
    assert!(
        page.body
            .contains("Les fichiers ne sont pas activés sur ce serveur.")
    );
}

#[tokio::test]
async fn l_api_lit_et_change_la_corbeille() {
    let app = TestApp::new().await;
    let t = Some(API_TOKEN);
    let (_, read) = app.api(Method::GET, "/api/v1/settings", None, t).await;
    assert_eq!(read["trash_days"], 30);
    let (status, changed) = app
        .api(
            Method::PATCH,
            "/api/v1/settings",
            Some(json!({ "trash_days": 90 })),
            t,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    assert_eq!(changed["trash_days"], 90);
    let (status, _) = app
        .api(
            Method::PATCH,
            "/api/v1/settings",
            Some(json!({ "trash_days": 45 })),
            t,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(days(&app, ALICE).await, 90);
}
