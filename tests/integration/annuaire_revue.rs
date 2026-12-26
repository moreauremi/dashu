//! Revue de sécurité de « Mon école » (Nicolas Girard, 20 déc. 2026) : les
//! cas que `annuaire_ecole.rs` ne couvre pas.

use crate::common::TestApp;
use crate::organisations::{A1, A2, A3, B1, deux_ecoles};
use axum::http::StatusCode;

const PHOTO: &[u8] = b"\xff\xd8photo-de-test\xff\xd9";

async fn sql(app: &TestApp, requete: &str) {
    sqlx::query(requete).execute(&app.state.db).await.unwrap();
}

async fn id(app: &TestApp, email: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE email = ?")
        .bind(email)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn nombre(app: &TestApp, requete: &str) -> i64 {
    sqlx::query_scalar(requete)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Deux écoles ouvertes ; A2 et B1 ont une photo, la case cochée.
async fn ouvertes() -> (TestApp, i64, i64) {
    let (app, a, b) = deux_ecoles().await;
    for (email, nom) in [
        (A1, "alice.un"),
        (A2, "bruno.deux"),
        (A3, "emilie.trois"),
        (B1, "zelie.bee"),
    ] {
        sqlx::query("UPDATE users SET first_name = 'P', last_name = 'N', username = ?, avatar = ?, annuaire_photo = 1 WHERE email = ?")
            .bind(nom)
            .bind(PHOTO)
            .bind(email)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    dashu::annuaire::regler(&app.state.db, a, true)
        .await
        .unwrap();
    dashu::annuaire::regler(&app.state.db, b, true)
        .await
        .unwrap();
    (app, a, b)
}

/// La photo d'une autre école, d'un non-trouvable ou d'un numéro absent :
/// même statut, même corps, mêmes en-têtes (hors date).
#[tokio::test]
async fn revue_photo_meme_404_partout() {
    let (app, _, _) = ouvertes().await;
    let b1 = id(&app, B1).await;
    let a3 = id(&app, A3).await;
    sql(
        &app,
        "UPDATE users SET trouvable = 0 WHERE email = 'eleve3@ecole-a.test'",
    )
    .await;
    let mut eleve = app.logged_in(A1).await;
    let a2 = id(&app, A2).await;
    assert_eq!(
        eleve.get(&format!("/mon-ecole/photo/{a2}")).await.status,
        StatusCode::OK
    );
    let reference = eleve.get("/mon-ecole/photo/999999").await;
    assert_eq!(reference.status, StatusCode::NOT_FOUND);
    for route in [
        format!("/mon-ecole/photo/{b1}"),
        format!("/mon-ecole/photo/{a3}"),
    ] {
        let r = eleve.get(&route).await;
        assert_eq!(r.status, reference.status, "{route}");
        assert_eq!(r.body, reference.body, "{route}");
        let mut h1: Vec<_> = r
            .headers
            .iter()
            .filter(|(k, _)| *k != "date")
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap().to_string()))
            .collect();
        let mut h2: Vec<_> = reference
            .headers
            .iter()
            .filter(|(k, _)| *k != "date")
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap().to_string()))
            .collect();
        h1.sort();
        h2.sort();
        assert_eq!(h1, h2, "{route}");
    }
    let page = eleve.get("/mon-ecole").await.body;
    assert!(!page.contains(&format!("/mon-ecole/photo/{b1}\"")));
    assert!(!page.contains(&format!("/mon-ecole/photo/{a3}\"")));
    assert!(!page.contains("zelie") && !page.contains("emilie"));
}

/// Un espace dont A1 n'est que membre : aucune invitation.
#[tokio::test]
async fn revue_inviter_dans_l_espace_d_un_autre_dont_on_est_membre() {
    let (app, _, _) = ouvertes().await;
    app.logged_in(A3).await;
    app.logged_in(A2).await;
    let espace = app.space_id(A3, "ecole").await;
    let a1 = id(&app, A1).await;
    sqlx::query("INSERT INTO space_members (space_id, user_id, slug, position, joined_at) VALUES (?, ?, 'partage-a3', 9, 0)")
        .bind(espace)
        .bind(a1)
        .execute(&app.state.db)
        .await
        .unwrap();
    let mut eleve = app.logged_in(A1).await;
    // L'espace partagé n'est pas proposé dans le sélecteur.
    let page = eleve.get("/mon-ecole").await.body;
    assert!(!page.contains(&format!(r#"<option value="{espace}">"#)));
    let r = eleve
        .post(
            "/mon-ecole/inviter",
            &[("space", &espace.to_string()), ("membre", "@bruno.deux")],
        )
        .await;
    assert_ne!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(
        nombre(&app, "SELECT count(*) FROM space_invitations").await,
        0
    );
}

/// Un non-trouvable ne s'invite pas par son nom depuis l'annuaire ; l'autre
/// école non plus, par adresse ; et la réponse reste neutre.
#[tokio::test]
async fn revue_inviter_non_trouvable_ou_autre_ecole() {
    let (app, _, _) = ouvertes().await;
    app.logged_in(A2).await;
    sql(
        &app,
        "UPDATE users SET trouvable = 0 WHERE email = 'eleve2@ecole-a.test'",
    )
    .await;
    let mut eleve = app.logged_in(A1).await;
    let espace = app.space_id(A1, "ecole").await.to_string();
    // Un vrai nom : « École » serait refusé avant l'invitation.
    sql(
        &app,
        "UPDATE spaces SET name = 'BTS SIO 2' WHERE slug = 'ecole'",
    )
    .await;
    for membre in ["@bruno.deux", "@zelie.bee", B1] {
        let r = eleve
            .post(
                "/mon-ecole/inviter",
                &[("space", &espace), ("membre", membre)],
            )
            .await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{membre}");
    }
    assert_eq!(
        nombre(&app, "SELECT count(*) FROM space_invitations").await,
        0
    );
    // Sans jeton CSRF : refusé.
    let r = eleve
        .post_without_csrf(
            "/mon-ecole/inviter",
            &[("space", &espace), ("membre", "@emilie.trois")],
        )
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(
        nombre(&app, "SELECT count(*) FROM space_invitations").await,
        0
    );
}

/// Ordre de grandeur : 3 000 comptes dans l'école, recherche à la frappe.
#[tokio::test]
async fn revue_cout_d_une_recherche_sur_3000_comptes() {
    let (app, a, _) = ouvertes().await;
    sql(&app, "UPDATE organisations SET max_comptes = 100000").await;
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 3000)
         INSERT INTO users (email, created_at, organisation_id, first_name, last_name, username)
         SELECT 'x' || i || '@ecole-a.test', 0, ?, 'Prénom' || i, 'Nöm' || i, 'compte' || i FROM n",
    )
    .bind(a)
    .execute(&app.state.db)
    .await
    .unwrap();
    let mut eleve = app.logged_in(A1).await;
    eleve.get_fragment("/mon-ecole/liste?q=pr").await;
    let debut = std::time::Instant::now();
    for _ in 0..50 {
        let r = eleve.get_fragment("/mon-ecole/liste?q=pr&page=50").await;
        assert_eq!(r.status, StatusCode::OK);
    }
    let parcours = debut.elapsed() / 50;
    let debut = std::time::Instant::now();
    for _ in 0..50 {
        eleve.get_fragment("/aide").await;
    }
    let temoin = debut.elapsed() / 50;
    eprintln!(
        "REVUE-PERF liste 3000 comptes : {parcours:?} par requête ; témoin /aide : {temoin:?}"
    );
}
