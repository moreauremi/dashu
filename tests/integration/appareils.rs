//! Appareils connectés (SPEC, « Réglages en menus », lot 5) : la liste des
//! sessions du compte, et les couper pour de vrai.

use crate::common::{ALICE, BOB, Client, PASSWORD, TestApp, TestResponse};
use axum::http::StatusCode;

const IPHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1";
const MAC: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const WINDOWS: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:133.0) Gecko/20100101 Firefox/133.0";

/// Une requête de ce navigateur, avec son User-Agent.
async fn visit(client: &mut Client, user_agent: &str, path: &str) -> TestResponse {
    client.with_header("user-agent", user_agent);
    client.get(path).await
}

/// Connecté à son compte ? (une page, pas un renvoi vers la connexion)
async fn signed_in(client: &mut Client, user_agent: &str) -> bool {
    let response = visit(client, user_agent, "/").await;
    match response.status {
        StatusCode::OK => true,
        StatusCode::SEE_OTHER => {
            assert!(
                response.location().starts_with("/login"),
                "{}",
                response.location()
            );
            false
        }
        other => panic!("réponse inattendue : {other}"),
    }
}

async fn row_of(app: &TestApp, user_agent: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM user_sessions WHERE user_agent = ?")
        .bind(user_agent)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn les_appareils_du_compte_et_seulement_eux() {
    let app = TestApp::new().await;
    let mut phone = app.logged_in(ALICE).await;
    let mut mac = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    visit(&mut phone, IPHONE, "/").await;
    visit(&mut bob, WINDOWS, "/").await;

    let page = visit(&mut mac, MAC, "/settings/compte").await;
    let card = crate::common::between(&page.body, "id=\"appareils\"", "</section>").expect("carte");
    assert!(card.contains("iPhone · Safari"), "{card}");
    assert!(
        card.contains("Mac · Chrome <span class=\"space-tag\">cet appareil</span>"),
        "{card}"
    );
    assert_eq!(card.matches("cet appareil").count(), 1);
    assert!(!card.contains("Windows"), "rien de Bob");
    // Un bouton par autre appareil, jamais l'identifiant de session.
    assert_eq!(card.matches("/revoke\"").count(), 1);
    let session_ids: Vec<String> = sqlx::query_scalar("SELECT session_id FROM user_sessions")
        .fetch_all(&app.state.db)
        .await
        .unwrap();
    for id in session_ids {
        assert!(
            !page.body.contains(&id),
            "identifiant de session dans la page"
        );
    }
}

#[tokio::test]
async fn deconnecter_un_appareil_coupe_vraiment_sa_session() {
    let app = TestApp::new().await;
    let mut phone = app.logged_in(ALICE).await;
    let mut mac = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    visit(&mut phone, IPHONE, "/").await;
    visit(&mut mac, MAC, "/").await;
    let phone_row = row_of(&app, IPHONE).await;
    let mac_row = row_of(&app, MAC).await;

    // Bob ne coupe pas une session d'Alice : 404, et rien ne change.
    let response = bob
        .post(&format!("/settings/sessions/{phone_row}/revoke"), &[])
        .await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
    assert!(signed_in(&mut phone, IPHONE).await);

    // Sa propre session : refusé, avec le message.
    mac.with_header("user-agent", MAC);
    let response = mac
        .post(&format!("/settings/sessions/{mac_row}/revoke"), &[])
        .await;
    assert_eq!(response.location(), "/settings/compte");
    let page = visit(&mut mac, MAC, "/settings/compte").await;
    assert!(
        page.body
            .contains("appareil que tu utilises : pour le déconnecter"),
        "message du refus"
    );
    assert!(signed_in(&mut mac, MAC).await);

    // L'iPhone, depuis le Mac : sa page suivante redemande la connexion.
    mac.with_header("user-agent", MAC);
    let response = mac
        .post(&format!("/settings/sessions/{phone_row}/revoke"), &[])
        .await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    assert_eq!(response.location(), "/settings/compte");
    assert!(!signed_in(&mut phone, IPHONE).await);
    assert!(signed_in(&mut mac, MAC).await);
    assert!(signed_in(&mut bob, WINDOWS).await);
}

#[tokio::test]
async fn tous_les_autres_meme_ceux_pas_encore_vus() {
    let app = TestApp::new().await;
    let mut mac = app.logged_in(ALICE).await;
    let mut phone = app.logged_in(ALICE).await;
    let mut old = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    visit(&mut mac, MAC, "/").await;
    visit(&mut phone, IPHONE, "/").await;
    // Une session d'avant la mise à jour : jamais notée.
    visit(&mut old, WINDOWS, "/").await;
    sqlx::query("DELETE FROM user_sessions WHERE user_agent = ?")
        .bind(WINDOWS)
        .execute(&app.state.db)
        .await
        .unwrap();

    mac.with_header("user-agent", MAC);
    let response = mac.post("/settings/sessions/revoke-others", &[]).await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    assert!(signed_in(&mut mac, MAC).await, "celle qui demande reste");
    assert!(!signed_in(&mut phone, IPHONE).await);
    assert!(!signed_in(&mut old, WINDOWS).await, "même pas encore vue");
    assert!(
        signed_in(&mut bob, WINDOWS).await,
        "les autres comptes ne bougent pas"
    );
    // Une nouvelle connexion marche, avec la nouvelle génération.
    let mut again = app.logged_in(ALICE).await;
    assert!(signed_in(&mut again, IPHONE).await);
}

#[tokio::test]
async fn changer_son_mot_de_passe_coupe_les_autres() {
    let app = TestApp::new().await;
    let mut mac = app.logged_in(ALICE).await;
    let mut phone = app.logged_in(ALICE).await;
    visit(&mut phone, IPHONE, "/").await;
    mac.with_header("user-agent", MAC);
    let new_password = "un nouveau mot de passe solide";
    let response = mac
        .post(
            "/settings/password",
            &[
                ("current", PASSWORD),
                ("new", new_password),
                ("confirm", new_password),
            ],
        )
        .await;
    assert_eq!(response.location(), "/settings/compte");
    let page = visit(&mut mac, MAC, "/settings/compte").await;
    assert!(page.body.contains("les autres appareils sont déconnectés"));
    assert!(!signed_in(&mut phone, IPHONE).await);
    // Un mot de passe refusé ne coupe rien.
    let mut tablet = app.client();
    tablet.login(ALICE, new_password).await;
    mac.with_header("user-agent", MAC);
    let other = "x".repeat(20);
    mac.post(
        "/settings/password",
        &[("current", "faux"), ("new", &other), ("confirm", &other)],
    )
    .await;
    assert!(signed_in(&mut tablet, IPHONE).await);
}

#[tokio::test]
async fn le_menage_efface_les_sessions_disparues() {
    let app = TestApp::new().await;
    let mut mac = app.logged_in(ALICE).await;
    visit(&mut mac, MAC, "/").await;
    let alice = app.user_id(ALICE).await;
    sqlx::query(
        "INSERT INTO user_sessions (session_id, user_id, created_at, last_seen_at, user_agent)
         VALUES ('disparue', ?, 0, 0, 'vieux')",
    )
    .bind(alice)
    .execute(&app.state.db)
    .await
    .unwrap();
    dashu::settings::appareils::prune(&app.state.db)
        .await
        .unwrap();
    let left: Vec<String> = sqlx::query_scalar("SELECT user_agent FROM user_sessions")
        .fetch_all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(left, vec![MAC.to_string()]);
}
