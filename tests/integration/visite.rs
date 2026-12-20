//! Visite guidée de la première connexion (SPEC, « dashu — Visite guidée »).

use crate::common::{ALICE, BOB, Client, TestApp};
use axum::http::StatusCode;
use sqlx::sqlite::SqlitePoolOptions;

async fn vue_le(app: &TestApp, email: &str) -> Option<i64> {
    sqlx::query_scalar("SELECT visite_vue_le FROM users WHERE email = ?")
        .bind(email)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// La fenêtre de profil passe avant la visite (src/profil.rs) : on la remplit.
async fn profil_rempli(client: &mut Client, nom: &str) {
    let response = client
        .post(
            "/profil/premiere",
            &[("first_name", ""), ("last_name", ""), ("username", nom)],
        )
        .await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn un_compte_neuf_recoit_la_visite_jusqu_a_ce_qu_il_la_termine() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    assert!(
        !alice.get("/").await.body.contains("data-tour"),
        "avant le profil"
    );
    profil_rempli(&mut alice, "alice.v").await;
    let page = alice.get("/").await;
    assert!(page.body.contains("data-tour"), "déclencheur absent");
    // Le balisage de la bulle : dialogue modal relié à son titre et son texte.
    assert!(page.body.contains("role=\"dialog\" aria-modal=\"true\""));

    let response = alice.post("/visite", &[]).await;
    assert_eq!(response.status, StatusCode::NO_CONTENT);
    assert!(vue_le(&app, ALICE).await.is_some());
    assert!(!alice.get("/").await.body.contains("data-tour"));
    assert!(!alice.get("/notes").await.body.contains("data-tour"));

    // La visite est propre à chaque compte.
    let mut bob = app.logged_in(BOB).await;
    profil_rempli(&mut bob, "bob.v").await;
    assert!(bob.get("/").await.body.contains("data-tour"));
    assert_eq!(vue_le(&app, BOB).await, None);
}

#[tokio::test]
async fn la_date_d_origine_est_gardee() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.post("/visite", &[]).await;
    sqlx::query("UPDATE users SET visite_vue_le = 42 WHERE email = ?")
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    alice.post("/visite", &[]).await;
    assert_eq!(vue_le(&app, ALICE).await, Some(42));
}

#[tokio::test]
async fn sans_jeton_csrf_rien_n_est_marque() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    profil_rempli(&mut alice, "alice.v").await;
    let response = alice.post_without_csrf("/visite", &[]).await;
    assert_eq!(response.status, StatusCode::FORBIDDEN);
    assert_eq!(vue_le(&app, ALICE).await, None);
    assert!(alice.get("/").await.body.contains("data-tour"));
}

#[tokio::test]
async fn sans_connexion_la_route_renvoie_a_la_connexion() {
    let app = TestApp::new().await;
    let mut anonyme = app.client();
    let response = anonyme.post("/visite", &[]).await;
    assert_ne!(response.status, StatusCode::NO_CONTENT);
}

/// La migration ne marque personne : un compte d'avant la voit aussi, une fois.
#[tokio::test]
async fn les_comptes_existants_a_la_migration_voient_la_visite_une_fois() {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::query("CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO users (email) VALUES ('ancien@example.test')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!("../../migrations/0039_visite_guidee.sql"))
        .execute(&pool)
        .await
        .unwrap();
    let vue: Option<i64> = sqlx::query_scalar("SELECT visite_vue_le FROM users")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(vue, None);
}

/// Un compte qui existait avant la migration (colonne remise à vide) reçoit
/// la visite à sa prochaine page, puis plus rien après le POST.
#[tokio::test]
async fn un_compte_d_avant_recoit_la_visite_puis_plus() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    profil_rempli(&mut alice, "alice.v").await;
    sqlx::query("UPDATE users SET visite_vue_le = NULL")
        .execute(&app.state.db)
        .await
        .unwrap();
    assert!(alice.get("/notes").await.body.contains("data-tour"));
    alice.post("/visite", &[]).await;
    assert!(!alice.get("/notes").await.body.contains("data-tour"));
}
