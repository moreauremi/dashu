//! Fenêtre de profil de la première connexion (src/profil.rs) : quand elle
//! s'ouvre, ce qu'elle enregistre, ce qu'un refus laisse intact, et la visite
//! guidée qui ne part qu'après.

use crate::common::{ALICE, BOB, TestApp};
use crate::organisations::{A1, deux_ecoles};
use axum::http::StatusCode;
use dashu::noms::REFUS;

/// Le texte tel que le gabarit l'écrit (apostrophe échappée).
fn html(texte: &str) -> String {
    texte.replace('\'', "&#39;")
}

async fn colonnes(app: &TestApp, email: &str) -> (Option<String>, String, String) {
    sqlx::query_as("SELECT username, first_name, last_name FROM users WHERE email = ?")
        .bind(email)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn regler(app: &TestApp, email: &str, nom: Option<&str>, visite_vue: bool) {
    sqlx::query(
        "UPDATE users SET username = ?, visite_vue_le = CASE WHEN ? THEN 1 ELSE NULL END WHERE email = ?",
    )
    .bind(nom)
    .bind(visite_vue)
    .bind(email)
    .execute(&app.state.db)
    .await
    .unwrap();
}

#[tokio::test]
async fn sans_nom_la_fenetre_s_ouvre_et_la_visite_attend() {
    let app = TestApp::new().await;
    regler(&app, ALICE, None, false).await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/").await.body;
    assert!(page.contains("data-profil"), "fenêtre absente");
    assert!(page.contains("Bienvenue sur Survol"));
    // Compte sans école : « proches ». Nom proposé d'après l'adresse.
    assert!(page.contains("à tes proches de t'ajouter"));
    assert!(page.contains("value=\"alice\""));
    assert!(page.contains("autofocus"));
    // La visite guidée ne part pas en même temps, ni sur une autre page.
    assert!(!page.contains("data-tour"));
    assert!(!alice.get("/notes").await.body.contains("data-tour"));
    // L'ancien bandeau n'existe plus.
    assert!(!page.contains("Choisir mon nom"));
}

#[tokio::test]
async fn un_compte_d_ecole_voit_camarades() {
    let (app, _, _) = deux_ecoles().await;
    regler(&app, A1, None, false).await;
    let mut eleve = app.logged_in(A1).await;
    let page = eleve.get("/").await.body;
    assert!(page.contains("à tes camarades de t'ajouter"));
    assert!(!page.contains("à tes proches"));
}

#[tokio::test]
async fn enregistrer_pose_le_nom_les_prenoms_puis_la_visite_part() {
    let app = TestApp::new().await;
    regler(&app, ALICE, None, false).await;
    let mut alice = app.logged_in(ALICE).await;
    let response = alice
        .post(
            "/profil/premiere",
            &[
                ("first_name", "  Léa "),
                ("last_name", "Martin"),
                ("username", "@Lea.Martin"),
            ],
        )
        .await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    assert_eq!(response.location(), "/");
    assert_eq!(
        colonnes(&app, ALICE).await,
        (Some("lea.martin".into()), "Léa".into(), "Martin".into())
    );
    // Le premier choix n'est pas un « changement » : le délai de 30 jours ne court pas.
    let horloge: Option<i64> =
        sqlx::query_scalar("SELECT username_change_le FROM users WHERE email = ?")
            .bind(ALICE)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(horloge, None);
    let page = alice.get("/").await.body;
    assert!(!page.contains("data-profil"));
    assert!(page.contains("data-tour"), "la visite doit partir ensuite");
    alice.post("/visite", &[]).await;
    let page = alice.get("/").await.body;
    assert!(!page.contains("data-profil") && !page.contains("data-tour"));
}

#[tokio::test]
async fn un_nom_pris_rouvre_la_fenetre_et_n_ecrit_rien() {
    let app = TestApp::new().await;
    regler(&app, ALICE, None, false).await;
    regler(&app, BOB, Some("pris"), true).await;
    let mut alice = app.logged_in(ALICE).await;
    let response = alice
        .post(
            "/profil/premiere",
            &[
                ("first_name", "Léa"),
                ("last_name", "Martin"),
                ("username", "pris"),
            ],
        )
        .await;
    assert_eq!(response.status, StatusCode::OK);
    assert!(response.body.contains(&html(REFUS)));
    assert!(response.body.contains("aria-invalid=\"true\""));
    // Ce qui était tapé reste dans les champs.
    assert!(response.body.contains("value=\"Léa\""));
    assert!(response.body.contains("value=\"pris\""));
    assert!(response.body.contains("data-profil"));
    assert_eq!(
        colonnes(&app, ALICE).await,
        (None, String::new(), String::new())
    );
    assert!(!alice.get("/").await.body.contains("data-tour"));
}

#[tokio::test]
async fn un_nom_vide_ou_interdit_est_refuse() {
    let app = TestApp::new().await;
    regler(&app, ALICE, None, false).await;
    let mut alice = app.logged_in(ALICE).await;
    for brut in ["", "ab", "admin", "Mot avec espace"] {
        let response = alice
            .post(
                "/profil/premiere",
                &[("first_name", ""), ("last_name", ""), ("username", brut)],
            )
            .await;
        assert_eq!(response.status, StatusCode::OK, "{brut:?}");
        assert!(response.body.contains(&html(REFUS)), "{brut:?}");
        assert_eq!(colonnes(&app, ALICE).await.0, None, "{brut:?}");
    }
}

#[tokio::test]
async fn un_prenom_trop_long_est_refuse_sans_rien_ecrire() {
    let app = TestApp::new().await;
    regler(&app, ALICE, None, false).await;
    let mut alice = app.logged_in(ALICE).await;
    let long = "x".repeat(41);
    let response = alice
        .post(
            "/profil/premiere",
            &[
                ("first_name", long.as_str()),
                ("last_name", ""),
                ("username", "alice.m"),
            ],
        )
        .await;
    assert_eq!(response.status, StatusCode::OK);
    assert!(response.body.contains("tiennent en 40 caractères"));
    assert_eq!(
        colonnes(&app, ALICE).await,
        (None, String::new(), String::new())
    );
}

#[tokio::test]
async fn un_compte_deja_nomme_voit_la_fenetre_une_fois_avant_la_visite() {
    let app = TestApp::new().await;
    regler(&app, ALICE, Some("alice.a"), false).await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/").await.body;
    assert!(page.contains("data-profil"));
    assert!(page.contains("value=\"alice.a\""));
    assert!(!page.contains("data-tour"));
    assert!(!alice.get("/notes").await.body.contains("data-tour"));
    // Même nom confirmé : accepté, rien ne change côté délai.
    let response = alice
        .post(
            "/profil/premiere",
            &[
                ("first_name", "Alice"),
                ("last_name", ""),
                ("username", "alice.a"),
            ],
        )
        .await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    assert_eq!(colonnes(&app, ALICE).await.1, "Alice");
    let page = alice.get("/").await.body;
    assert!(!page.contains("data-profil") && page.contains("data-tour"));
}

#[tokio::test]
async fn nom_et_visite_deja_faits_pas_de_fenetre() {
    let app = TestApp::new().await;
    regler(&app, ALICE, Some("alice.a"), true).await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/").await.body;
    assert!(!page.contains("data-profil") && !page.contains("data-tour"));
}

#[tokio::test]
async fn visite_faite_mais_sans_nom_la_fenetre_s_ouvre() {
    let app = TestApp::new().await;
    regler(&app, ALICE, None, true).await;
    let mut alice = app.logged_in(ALICE).await;
    assert!(alice.get("/").await.body.contains("data-profil"));
    alice
        .post(
            "/profil/premiere",
            &[
                ("first_name", ""),
                ("last_name", ""),
                ("username", "alice.b"),
            ],
        )
        .await;
    let page = alice.get("/").await.body;
    assert!(!page.contains("data-profil") && !page.contains("data-tour"));
}

#[tokio::test]
async fn sans_jeton_csrf_rien_n_est_ecrit() {
    let app = TestApp::new().await;
    regler(&app, ALICE, None, false).await;
    let mut alice = app.logged_in(ALICE).await;
    let response = alice
        .post_without_csrf(
            "/profil/premiere",
            &[
                ("first_name", "Léa"),
                ("last_name", ""),
                ("username", "lea"),
            ],
        )
        .await;
    assert_eq!(response.status, StatusCode::FORBIDDEN);
    assert_eq!(
        colonnes(&app, ALICE).await,
        (None, String::new(), String::new())
    );
}

/// Sans JavaScript, le formulaire envoie le jeton dans son champ caché.
#[tokio::test]
async fn le_champ_cache_porte_le_jeton_sans_javascript() {
    let app = TestApp::new().await;
    regler(&app, ALICE, None, false).await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/").await.body;
    let (_, reste) = page.split_once("name=\"_csrf\" value=\"").unwrap();
    let jeton = reste.split('"').next().unwrap().to_string();
    let response = alice
        .post_without_csrf(
            "/profil/premiere",
            &[
                ("_csrf", jeton.as_str()),
                ("first_name", ""),
                ("last_name", ""),
                ("username", "sans.js"),
            ],
        )
        .await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    assert_eq!(colonnes(&app, ALICE).await.0.as_deref(), Some("sans.js"));
}

#[tokio::test]
async fn sans_connexion_la_route_renvoie_a_la_connexion() {
    let app = TestApp::new().await;
    let mut anonyme = app.client();
    let response = anonyme
        .post(
            "/profil/premiere",
            &[("first_name", ""), ("last_name", ""), ("username", "x.y.z")],
        )
        .await;
    assert_ne!(response.status, StatusCode::OK);
    assert_eq!(colonnes(&app, ALICE).await.0.as_deref(), None);
}

/// Une photo arrivée d'un fournisseur : la fenêtre la montre avec « Retirer » ;
/// après le retrait, plus de photo, et ce qui était tapé revient.
#[tokio::test]
async fn une_photo_deja_la_se_retire_depuis_la_fenetre() {
    let app = TestApp::new().await;
    regler(&app, ALICE, None, false).await;
    sqlx::query("UPDATE users SET avatar = x'ffd8ffd9', avatar_version = 1 WHERE email = ?")
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/").await.body;
    assert!(page.contains("data-profil-retirer"), "« Retirer » absent");
    assert!(page.contains("Changer la photo"));
    // Le bouton est dans le formulaire sans en être le bouton d'envoi.
    assert!(page.contains("type=\"button\" data-profil-retirer"));

    let response = alice
        .post(
            "/profil/photo/retirer",
            &[
                ("first_name", "Léa"),
                ("last_name", ""),
                ("username", "lea.m"),
            ],
        )
        .await;
    assert_eq!(response.status, StatusCode::OK);
    assert!(!response.body.contains("data-profil-retirer"));
    assert!(response.body.contains("Ajouter une photo"));
    assert!(response.body.contains("value=\"Léa\"") && response.body.contains("value=\"lea.m\""));
    // Rien d'autre n'est écrit : ni nom d'utilisateur ni prénom.
    assert_eq!(
        colonnes(&app, ALICE).await,
        (None, String::new(), String::new())
    );
    let a_photo: bool = sqlx::query_scalar("SELECT avatar IS NOT NULL FROM users WHERE email = ?")
        .bind(ALICE)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert!(!a_photo);
    assert!(!alice.get("/").await.body.contains("data-profil-retirer"));
}

#[tokio::test]
async fn sans_photo_pas_de_retirer_et_csrf_exigee() {
    let app = TestApp::new().await;
    regler(&app, ALICE, None, false).await;
    let mut alice = app.logged_in(ALICE).await;
    assert!(!alice.get("/").await.body.contains("data-profil-retirer"));
    let response = alice
        .post_without_csrf(
            "/profil/photo/retirer",
            &[("first_name", ""), ("last_name", ""), ("username", "")],
        )
        .await;
    assert_eq!(response.status, StatusCode::FORBIDDEN);
}

const MENTION_GOOGLE: &str = "Rempli avec ton compte Google, tu peux le modifier.";
const MENTION_MICROSOFT: &str = "Rempli avec ton compte Microsoft, tu peux le modifier.";

/// Ce que `auth::profil_externe` laisse : date de tentative et prénom.
async fn pre_rempli(app: &TestApp, email: &str, tentative: bool, prenom: &str) {
    sqlx::query(
        "UPDATE users SET profil_externe_le = CASE WHEN ? THEN 1 ELSE NULL END, first_name = ? WHERE email = ?",
    )
    .bind(tentative)
    .bind(prenom)
    .bind(email)
    .execute(&app.state.db)
    .await
    .unwrap();
}

#[tokio::test]
async fn la_mention_nomme_google_pour_un_compte_pre_rempli_sans_lien_microsoft() {
    let app = TestApp::new().await;
    regler(&app, ALICE, None, false).await;
    pre_rempli(&app, ALICE, true, "Léa").await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/").await.body;
    assert!(page.contains(MENTION_GOOGLE), "mention absente");
    assert!(!page.contains("compte Microsoft"));
    assert!(page.contains("value=\"Léa\""));
}

#[tokio::test]
async fn la_mention_nomme_microsoft_pour_un_compte_lie() {
    let (app, ecole, _) = deux_ecoles().await;
    dashu::organisations::microsoft(&app.state.db, ecole, crate::common::entra::TID_A)
        .await
        .unwrap();
    regler(&app, A1, None, false).await;
    sqlx::query("UPDATE users SET entra_tid = ?, entra_oid = 'oid-eleve-1' WHERE email = ?")
        .bind(crate::common::entra::TID_A)
        .bind(A1)
        .execute(&app.state.db)
        .await
        .unwrap();
    pre_rempli(&app, A1, true, "Léa").await;
    let mut eleve = app.logged_in(A1).await;
    let page = eleve.get("/").await.body;
    assert!(page.contains(MENTION_MICROSOFT), "mention absente");
    assert!(!page.contains("compte Google"));
}

#[tokio::test]
async fn la_mention_vient_avec_la_photo_seule() {
    let app = TestApp::new().await;
    regler(&app, ALICE, None, false).await;
    pre_rempli(&app, ALICE, true, "").await;
    sqlx::query("UPDATE users SET avatar = x'ffd8ffd9', avatar_version = 1 WHERE email = ?")
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    let mut alice = app.logged_in(ALICE).await;
    assert!(alice.get("/").await.body.contains(MENTION_GOOGLE));
}

#[tokio::test]
async fn pas_de_mention_si_rien_n_a_ete_rempli() {
    let app = TestApp::new().await;
    regler(&app, ALICE, None, false).await;
    // Tentative faite, rien n'est venu.
    pre_rempli(&app, ALICE, true, "").await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/").await.body;
    assert!(page.contains("data-profil") && !page.contains("Rempli avec ton compte"));

    // Un prénom saisi à la main, sans tentative d'un fournisseur : pas de mention.
    pre_rempli(&app, ALICE, false, "Léa").await;
    let page = alice.get("/").await.body;
    assert!(page.contains("data-profil") && !page.contains("Rempli avec ton compte"));
}
