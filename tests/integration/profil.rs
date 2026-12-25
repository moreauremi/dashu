//! Fenêtre de profil de la première connexion (src/profil.rs) : quand elle
//! s'ouvre (jamais pour un compte qui a déjà son nom d'utilisateur), ce qu'elle
//! enregistre et ce qu'un refus laisse intact.

use crate::common::{ALICE, BOB, TestApp};
use crate::organisations::{A1, deux_ecoles};
use axum::http::StatusCode;
use dashu::noms::{REFUS, VIDE};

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
async fn sans_nom_la_fenetre_s_ouvre() {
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
async fn enregistrer_pose_le_nom_et_les_prenoms() {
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
    // « Pour commencer » montre le nom choisi ; rien ne part tout seul.
    assert!(page.contains("@lea.martin") && !page.contains("data-tour"));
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
        // Rien de tapé : son propre message ; les autres refus gardent le leur.
        let attendu = if brut.is_empty() { VIDE } else { REFUS };
        assert!(response.body.contains(&html(attendu)), "{brut:?}");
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

/// Le nom choisi à l'inscription n'est pas redemandé, bloc de départ fermé ou
/// non, à cette connexion ou à la suivante.
#[tokio::test]
async fn un_compte_deja_nomme_ne_voit_jamais_la_fenetre() {
    let app = TestApp::new().await;
    for depart_ferme in [false, true] {
        regler(&app, ALICE, Some("alice.a"), depart_ferme).await;
        let mut alice = app.logged_in(ALICE).await;
        let page = alice.get("/").await.body;
        assert!(!page.contains("data-profil"), "{depart_ferme}");
        assert_eq!(page.contains("@alice.a"), !depart_ferme);
    }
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
    assert!(!alice.get("/").await.body.contains("data-profil"));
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

/// Un compte qui a déjà son nom d'utilisateur (lien d'école, Microsoft) ne voit
/// pas la fenêtre : la mention se lit dans Réglages › Compte.
#[tokio::test]
async fn la_mention_se_lit_dans_les_reglages_sans_la_fenetre() {
    let (app, ecole, _) = deux_ecoles().await;
    dashu::organisations::microsoft(&app.state.db, ecole, crate::common::entra::TID_A)
        .await
        .unwrap();
    regler(&app, A1, Some("lea.eleve"), false).await;
    sqlx::query("UPDATE users SET entra_tid = ?, entra_oid = 'oid-eleve-1' WHERE email = ?")
        .bind(crate::common::entra::TID_A)
        .bind(A1)
        .execute(&app.state.db)
        .await
        .unwrap();
    let mut eleve = app.logged_in(A1).await;
    // Rien n'est venu du fournisseur : pas de mention.
    pre_rempli(&app, A1, false, "Léa").await;
    let page = eleve.get("/settings/compte").await.body;
    assert!(!page.contains("Rempli avec ton compte"));

    pre_rempli(&app, A1, true, "Léa").await;
    assert!(!eleve.get("/").await.body.contains("data-profil"));
    let page = eleve.get("/settings/compte").await.body;
    assert!(page.contains(MENTION_MICROSOFT), "mention absente");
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
