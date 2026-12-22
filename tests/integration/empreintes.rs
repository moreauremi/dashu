//! Un compte suspendu puis supprimé ne se rouvre pas avec la même adresse
//! (src/empreintes.rs, migration 0069). Les voies d'inscription ont leur test
//! dans `rejoindre`, `parrainage`, `microsoft` et `auth::google`.

use crate::common::{ALICE, BOB, PASSWORD, TestApp, test_key_file};
use crate::organisations::{A1, B1, deux_ecoles};
use axum::http::StatusCode;
use dashu::empreintes;

const AN: i64 = 365 * 86_400;

async fn combien(app: &TestApp) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM empreintes_suspension")
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn suspendre(app: &TestApp, email: &str, le: i64) {
    sqlx::query("UPDATE users SET suspended_at = ?, suspension_motif = 'raison' WHERE email = ?")
        .bind(le)
        .bind(email)
        .execute(&app.state.db)
        .await
        .unwrap();
}

/// Le compte se supprime lui-même, par le site.
async fn partir(app: &TestApp, email: &str) {
    let mut client = app.logged_in(email).await;
    client.get("/settings/donnees/supprimer").await;
    let fait = client
        .post("/settings/donnees/supprimer", &[("password", PASSWORD)])
        .await;
    assert_eq!(fait.status, StatusCode::SEE_OTHER, "{}", fait.body);
    let reste: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE email = ?")
        .bind(email)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(reste, 0, "{email} supprimé");
}

/// Crée `email` (dans l'école donnée), le suspend et le supprime : il ne reste
/// que son empreinte. Pour les tests de chaque voie d'inscription.
pub(crate) async fn suspendu_puis_parti(app: &TestApp, email: &str, ecole: Option<i64>) {
    app.add_user(email).await;
    sqlx::query("UPDATE users SET organisation_id = ? WHERE email = ?")
        .bind(ecole)
        .bind(email)
        .execute(&app.state.db)
        .await
        .unwrap();
    dashu::instance::allow(&app.state.db, email, None)
        .await
        .unwrap();
    suspendre(app, email, dashu::time::now()).await;
    partir(app, email).await;
    assert_eq!(combien(app).await, 1);
}

async fn refusee(app: &TestApp, email: &str, now: i64) -> bool {
    let mut db = app.state.db.acquire().await.unwrap();
    empreintes::refusee(&mut db, email, now).await.unwrap()
}

#[tokio::test]
async fn l_empreinte_ne_garde_ni_adresse_ni_nom_ni_raison() {
    let app = TestApp::new().await.avec_signalement();
    let now = dashu::time::now();
    suspendre(&app, BOB, now).await;
    partir(&app, BOB).await;
    let (empreinte, le, ecole): (String, i64, Option<i64>) =
        sqlx::query_as("SELECT * FROM empreintes_suspension")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!((le, ecole), (now, None));
    assert!(empreinte.len() == 64 && empreinte.chars().all(|c| c.is_ascii_hexdigit()));
    // Une simple empreinte se retrouverait en essayant des adresses : la clé
    // du serveur est nécessaire.
    use sha2::Digest as _;
    let simple = format!("{:x}", sha2::Sha256::digest(BOB.as_bytes()));
    assert_ne!(empreinte, simple);
    // La même boîte, quels que soient la casse et l'alias ; pas une autre.
    for meme in [BOB, "Bob@Example.test", "bob+2@example.test"] {
        assert!(refusee(&app, meme, now).await, "{meme}");
    }
    assert!(!refusee(&app, "bobby@example.test", now).await);
    // Un compte qui existe n'est pas concerné.
    assert!(!refusee(&app, ALICE, now).await);
}

#[tokio::test]
async fn rien_n_est_garde_pour_un_compte_non_suspendu() {
    let app = TestApp::new().await.avec_signalement();
    partir(&app, BOB).await;
    assert_eq!(combien(&app).await, 0);
    assert!(!refusee(&app, BOB, dashu::time::now()).await);
}

#[tokio::test]
async fn effacee_douze_mois_apres_la_suspension() {
    let app = TestApp::new().await.avec_signalement();
    // Suspendu il y a onze mois, supprimé aujourd'hui.
    let now = dashu::time::now();
    let le = now - AN + 30 * 86_400;
    suspendre(&app, BOB, le).await;
    partir(&app, BOB).await;
    assert!(refusee(&app, BOB, now).await);
    let purger = |at| empreintes::purger(&app.state.db, at);
    assert_eq!(purger(le + AN - 1).await.unwrap(), 0);
    // Déjà sans effet à la date, même si le ménage n'est pas encore passé.
    assert!(!refusee(&app, BOB, le + AN).await);
    assert_eq!(purger(le + AN).await.unwrap(), 1);
}

#[tokio::test]
async fn une_suspension_de_plus_de_douze_mois_ne_laisse_rien() {
    let app = TestApp::new().await.avec_signalement();
    suspendre(&app, BOB, dashu::time::now() - AN - 1).await;
    partir(&app, BOB).await;
    assert_eq!(combien(&app).await, 0);
}

#[tokio::test]
async fn effacee_a_la_cloture_de_l_ecole_sans_en_recreer() {
    let (app, a, b) = deux_ecoles().await;
    let app = app.avec_signalement();
    let now = dashu::time::now();
    suspendre(&app, A1, now).await;
    suspendre(&app, B1, now).await;
    partir(&app, A1).await;
    partir(&app, B1).await;
    // Encore suspendu quand l'école ferme : la clôture le supprime sans trace.
    suspendre(&app, crate::organisations::A2, now).await;
    assert_eq!(combien(&app).await, 2);
    dashu::organisations::fermer(&app.state, a, true)
        .await
        .unwrap();
    let restes: Vec<i64> = sqlx::query_scalar("SELECT organisation_id FROM empreintes_suspension")
        .fetch_all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(restes, [b]);
}

#[tokio::test]
async fn effacee_a_la_levee_par_la_console() {
    let app = TestApp::new().await.avec_signalement();
    let now = dashu::time::now();
    suspendre(&app, BOB, now).await;
    partir(&app, BOB).await;
    let lever = |adresse: &str| {
        std::process::Command::new(env!("CARGO_BIN_EXE_dashu"))
            .args(["organisation", "lever-suspension", adresse])
            .env("DATABASE_URL", app.database_url())
            .env("NOTES_KEY_FILE", test_key_file(&app.database_url()))
            .current_dir(std::env::temp_dir())
            .output()
            .unwrap()
    };
    let rien = lever("personne@example.test");
    assert!(!rien.status.success());
    assert!(refusee(&app, BOB, now).await);
    let fait = lever("bob+essai@example.test");
    assert!(
        fait.status.success(),
        "{}",
        String::from_utf8_lossy(&fait.stderr)
    );
    assert_eq!(combien(&app).await, 0);
    assert!(!refusee(&app, BOB, now).await);
}

#[tokio::test]
async fn les_pages_previennent_un_compte_suspendu_et_lui_seul() {
    let app = TestApp::new().await.avec_signalement();
    let ligne = "une empreinte de ton adresse e-mail sera gardée";
    let mut bob = app.logged_in(BOB).await;
    let page = bob.get("/settings/donnees/supprimer").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.body.contains(ligne));
    assert_eq!(bob.get("/suspendu").await.location(), "/");

    suspendre(&app, BOB, dashu::time::now()).await;
    let page = bob.get("/settings/donnees/supprimer").await.body;
    assert!(page.contains(ligne));
    let page = bob.get("/suspendu").await.body;
    for texte in [
        "Survol garde une empreinte de ton adresse e-mail",
        "au plus tard 12 mois après la suspension",
        "te répond sous un mois au plus",
        "cnil.fr",
    ] {
        assert!(page.contains(texte), "{texte}");
    }
}

/// Éteint : l'empreinte n'est pas annoncée, donc pas gardée.
#[tokio::test]
async fn eteint_un_compte_suspendu_part_sans_empreinte() {
    let app = TestApp::new().await;
    suspendre(&app, BOB, dashu::time::now()).await;
    let mut bob = app.logged_in(BOB).await;
    for chemin in ["/suspendu", "/settings/donnees/supprimer"] {
        let page = bob.get(chemin).await;
        assert_eq!(page.status, StatusCode::OK, "{chemin}");
        assert!(!page.body.contains("empreinte de ton adresse"), "{chemin}");
    }
    partir(&app, BOB).await;
    assert_eq!(combien(&app).await, 0);
}
