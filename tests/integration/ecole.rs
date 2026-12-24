//! Page « Gérer l'école » (src/ecole.rs) : réservée à l'administrateur de son
//! école (404 pour les autres), des nombres et des dates, jamais une adresse.

use crate::common::entra::TID_A;
use crate::common::{ALICE, BOB, PASSWORD, TestApp};
use crate::organisations::{A1, A2, A3, ADMIN_A, B1, deux_ecoles};
use axum::http::StatusCode;
use dashu::organisations;

const ADMIN_B: &str = "direction@ecole-b.test";

/// Deux écoles, avec le mot de passe de l'administrateur de B.
async fn ecoles() -> (TestApp, i64, i64) {
    let (app, a, b) = deux_ecoles().await;
    dashu::auth::set_password(&app.state.db, ADMIN_B, PASSWORD.into())
        .await
        .unwrap();
    (app, a, b)
}

/// Aucune adresse d'un autre compte (ni les noms de domaine des autres) dans la page.
fn sans_adresse_des_autres(page: &str, propres: &[&str]) {
    for adresse in [ADMIN_A, ADMIN_B, A1, A2, A3, B1, ALICE, BOB] {
        if !propres.contains(&adresse) {
            assert!(!page.contains(adresse), "adresse rendue : {adresse}");
        }
    }
    assert!(!page.contains("ecole-b.test") || propres.contains(&ADMIN_B));
}

#[tokio::test]
async fn l_administrateur_voit_sa_page_et_seulement_des_nombres() {
    let (app, a, _) = ecoles().await;
    organisations::plafond(&app.state.db, a, 10).await.unwrap();
    let mut admin = app.logged_in(ADMIN_A).await;
    let response = admin.get("/ecole").await;
    assert_eq!(response.status, StatusCode::OK);
    let page = response.body;
    assert!(page.contains("École A") && !page.contains("École B"));
    // 4 comptes (l'administrateur et A1 à A3) : moins de 5, donc pas de nombre.
    assert!(
        page.contains("<strong>moins de 5</strong> sur 10 places"),
        "{page}"
    );
    sans_adresse_des_autres(&page, &[ADMIN_A]);
    // Moins de 5 comptes anciens : rien sur l'inactivité.
    assert!(page.contains("<strong>—</strong>"));
}

#[tokio::test]
async fn l_administrateur_de_l_autre_ecole_voit_la_sienne() {
    let (app, _, _) = ecoles().await;
    let mut admin_b = app.logged_in(ADMIN_B).await;
    let page = admin_b.get("/ecole").await.body;
    assert!(page.contains("École B") && !page.contains("École A"));
    // Les comptes de A (4) ne sont pas ceux de B (1 : son administrateur et B1 = 2).
    assert!(page.contains("<strong>moins de 5</strong> sur"), "{page}");
    sans_adresse_des_autres(&page, &[ADMIN_B]);
}

#[tokio::test]
async fn les_autres_comptes_recoivent_404() {
    let (app, _, _) = ecoles().await;
    for (email, qui) in [(A1, "élève"), (BOB, "personnel"), (ALICE, "installation")] {
        let mut client = app.logged_in(email).await;
        assert_eq!(
            client.get("/ecole").await.status,
            StatusCode::NOT_FOUND,
            "{qui}"
        );
    }
    let mut anonyme = app.client();
    assert_ne!(anonyme.get("/ecole").await.status, StatusCode::OK);
}

#[tokio::test]
async fn le_menu_n_est_propose_qu_a_l_administrateur_d_une_ecole() {
    let (app, _, _) = ecoles().await;
    let mut admin = app.logged_in(ADMIN_A).await;
    assert!(
        admin
            .get("/settings")
            .await
            .body
            .contains("href=\"/ecole\"")
    );
    for email in [A1, BOB, ALICE] {
        let mut client = app.logged_in(email).await;
        assert!(
            !client
                .get("/settings")
                .await
                .body
                .contains("href=\"/ecole\""),
            "{email}"
        );
    }
}

#[tokio::test]
async fn l_inactivite_est_arrondie_et_masquee() {
    let (app, a, _) = ecoles().await;
    // 12 élèves de plus dans A (15 en tout), tous ouverts depuis 40 jours.
    for n in 0..12 {
        let email = format!("autre{n}@ecole-a.test");
        app.add_user(&email).await;
        sqlx::query("UPDATE users SET organisation_id = ? WHERE email = ?")
            .bind(a)
            .bind(&email)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    let ancien = dashu::time::now() - 40 * 86_400;
    sqlx::query("UPDATE users SET created_at = ? WHERE organisation_id = ?")
        .bind(ancien)
        .bind(a)
        .execute(&app.state.db)
        .await
        .unwrap();
    // 15 élèves anciens ; 5 actifs hier : 10 sans activité, arrondis à 10, sur 15.
    let hier = dashu::time::now() / 86_400 - 1;
    for email in [A1, A2, A3, "autre0@ecole-a.test", "autre1@ecole-a.test"] {
        sqlx::query(
            "INSERT INTO activite_jour (user_id, jour) SELECT id, ? FROM users WHERE email = ?",
        )
        .bind(hier)
        .bind(email)
        .execute(&app.state.db)
        .await
        .unwrap();
    }
    let mut admin = app.logged_in(ADMIN_A).await;
    let page = admin.get("/ecole").await.body;
    assert!(
        page.contains("environ <strong>10</strong> sur 15"),
        "{page}"
    );
    // Tous inactifs : masqué (0 ou tous ne se montrent pas).
    sqlx::query("DELETE FROM activite_jour")
        .execute(&app.state.db)
        .await
        .unwrap();
    let page = admin.get("/ecole").await.body;
    assert!(!page.contains("environ <strong>"), "{page}");
    assert!(page.contains("<strong>—</strong>"));
}

#[tokio::test]
async fn le_lien_actif_est_montre_sans_son_adresse_et_sans_celui_de_l_autre_ecole() {
    let (app, a, b) = ecoles().await;
    let mut admin = app.logged_in(ADMIN_A).await;
    assert!(admin.get("/ecole").await.body.contains("Aucun lien actif"));
    let clair = organisations::lien_creer(&app.state.db, a, 60, 150)
        .await
        .unwrap();
    organisations::lien_creer(&app.state.db, b, 10, 80)
        .await
        .unwrap();
    let page = admin.get("/ecole").await.body;
    assert_eq!(page.matches("Actif jusqu'au").count(), 1, "{page}");
    assert!(page.contains("150 demandes par jour au plus") && !page.contains("80 demandes"));
    assert!(!page.contains(&clair), "jeton rendu");
    // Révoqué : plus rien.
    organisations::lien_revoquer(&app.state.db, a)
        .await
        .unwrap();
    assert!(admin.get("/ecole").await.body.contains("Aucun lien actif"));
}

#[tokio::test]
async fn l_etat_de_microsoft_est_dit() {
    let (app, a, _) = ecoles().await;
    let mut admin = app.logged_in(ADMIN_A).await;
    assert!(admin.get("/ecole").await.body.contains("Pas activée"));
    organisations::microsoft(&app.state.db, a, TID_A)
        .await
        .unwrap();
    let page = admin.get("/ecole").await.body;
    assert!(page.contains("<strong>Activée</strong>") && !page.contains("uniquement"));
    // Aucun élève lié : un total sur moins de 5 personnes n'est pas montré.
    assert!(page.contains("n'est pas montré"), "{page}");
    assert!(!page.contains("comptes connectés par Microsoft."));
    // « Microsoft seul » ferme la session ouverte par mot de passe : sa ligne
    // (« uniquement ») n'est pas testée ici, faute d'une session Microsoft.
}

/// La page Confidentialité dit ce que « Gérer l'école » montre : plus de « aucun
/// accès » à l'école, et le bloc des nombres à la place.
#[tokio::test]
async fn la_confidentialite_decrit_la_page_gerer_l_ecole() {
    let app = TestApp::new().await;
    let page = app.client().get("/confidentialite").await.body;
    assert!(
        !page.contains("aucun accès</strong> à ton compte"),
        "ancienne phrase"
    );
    assert!(page.contains("page «\u{a0}Gérer l'école\u{a0}» qui ne montre que des"));
    assert!(page.contains("Jamais un nom, une adresse ou ce que fait une personne."));
    assert!(page.contains("sur moins de 5 personnes"));
    // Ce qui reste vrai : elle ne voit pas le contenu.
    assert!(page.contains("ne peut ni ouvrir ton compte ni lire ce qu'il contient"));
}
