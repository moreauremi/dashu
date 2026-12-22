//! « Mot de passe oublié » : lien à usage unique (genre `reinit`), réponse
//! neutre, plafonds d'envoi, sessions fermées au changement.

use axum::http::StatusCode;
use dashu::courrier::jetons::{self, Genre};

use crate::common::smtp::FauxSmtp;
use crate::common::{ALICE, BOB, Client, PASSWORD, TestApp, TestResponse, token};
use crate::rejoindre::{attendre, csrf_de, jeton_du, pas_plus_de};

pub(crate) const NOUVEAU: &str = "un autre mot de passe tout neuf";
const INCONNU: &str = "personne@example.test";

pub(crate) async fn app() -> (TestApp, FauxSmtp) {
    let faux = FauxSmtp::demarrer().await;
    let app = TestApp::pilote(faux.config()).await;
    (app, faux)
}

/// Ouvre la page puis envoie le formulaire, avec un navigateur neuf.
pub(crate) async fn demander(app: &TestApp, email: &str) -> TestResponse {
    let mut c = app.client();
    let page = c.get("/mot-de-passe-oublie").await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.header("referrer-policy"), "no-referrer");
    let csrf = csrf_de(&page);
    c.post_without_csrf(
        "/mot-de-passe-oublie",
        &[("_csrf", csrf.as_str()), ("email", email)],
    )
    .await
}

pub(crate) async fn changer(c: &mut Client, jeton: &str, p1: &str, p2: &str) -> TestResponse {
    let page = c.get(&format!("/mot-de-passe/nouveau?t={jeton}")).await;
    if page.status != StatusCode::OK {
        return page;
    }
    let csrf = csrf_de(&page);
    c.post_without_csrf(
        "/mot-de-passe/nouveau",
        &[
            ("_csrf", csrf.as_str()),
            ("t", jeton),
            ("password", p1),
            ("password2", p2),
        ],
    )
    .await
}

async fn nombre(app: &TestApp, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn la_reponse_ne_dit_pas_si_le_compte_existe() {
    let (app, faux) = app().await;
    let connu = demander(&app, ALICE).await;
    let inconnu = demander(&app, INCONNU).await;
    assert_eq!((connu.status, &connu.body), (inconnu.status, &inconnu.body));
    let messages = attendre(&faux, 1).await;
    pas_plus_de(&faux, 1).await;
    assert_eq!(messages[0].a, [ALICE]);
    // Seule l'empreinte du jeton est gardée.
    let jeton = jeton_du(&messages[0]);
    assert_eq!(
        nombre(
            &app,
            &format!("SELECT count(*) FROM email_tokens WHERE token_hash = '{jeton}'")
        )
        .await,
        0
    );
    assert_eq!(
        nombre(
            &app,
            "SELECT count(*) FROM email_tokens WHERE kind = 'reinit' AND user_id IS NOT NULL"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn le_nouveau_mot_de_passe_ferme_les_autres_sessions_et_le_lien_ne_sert_qu_une_fois() {
    let (app, faux) = app().await;
    let mut ancienne = app.logged_in(ALICE).await;
    assert_eq!(ancienne.get("/").await.status, StatusCode::OK);
    // Un jeton d'accès (connecteur Claude, application) : révoqué aussi.
    token(&app, ALICE, "Claude").await;
    let jetons = "SELECT count(*) FROM access_tokens";
    assert_eq!(nombre(&app, jetons).await, 1);
    demander(&app, ALICE).await;
    let jeton = jeton_du(&attendre(&faux, 1).await[0]);

    // `GET` ne consomme pas ; un mot de passe refusé non plus.
    let mut c = app.client();
    for _ in 0..2 {
        assert_eq!(
            c.get(&format!("/mot-de-passe/nouveau?t={jeton}"))
                .await
                .status,
            StatusCode::OK
        );
    }
    let court = changer(&mut c, &jeton, "trop court", "trop court").await;
    assert_eq!(court.status, StatusCode::BAD_REQUEST);
    let different = changer(&mut c, &jeton, NOUVEAU, "pas le même mot de passe").await;
    assert_eq!(different.status, StatusCode::BAD_REQUEST);

    let fait = changer(&mut c, &jeton, NOUVEAU, NOUVEAU).await;
    assert_eq!(fait.status, StatusCode::SEE_OTHER, "{}", fait.body);
    // La personne est connectée ; l'ancienne session ne vaut plus rien.
    assert_eq!(c.get("/").await.status, StatusCode::OK);
    assert_eq!(ancienne.get("/").await.status, StatusCode::SEE_OTHER);
    // L'ancien mot de passe est refusé, le nouveau accepté.
    assert_eq!(
        app.client().login(ALICE, PASSWORD).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.client().login(ALICE, NOUVEAU).await.status,
        StatusCode::SEE_OTHER
    );

    assert_eq!(nombre(&app, jetons).await, 0);

    // Le lien est mort : page et envoi répondent 404.
    let mut autre = app.client();
    assert_eq!(
        changer(&mut autre, &jeton, NOUVEAU, NOUVEAU).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn jeton_expire_ou_d_un_autre_genre_refuse() {
    let (app, _faux) = app().await;
    let db = &app.state.db;
    let alice = app.user_id(ALICE).await;
    let now = dashu::time::now();
    let expire = jetons::creer(db, Genre::Reinit, ALICE, Some(alice), None, now - 4000)
        .await
        .unwrap();
    let mut c = app.client();
    assert_eq!(
        changer(&mut c, &expire, NOUVEAU, NOUVEAU).await.status,
        StatusCode::NOT_FOUND
    );
    // Un jeton d'inscription ne change aucun mot de passe.
    let inscription = jetons::creer(db, Genre::InscriptionOrg, ALICE, None, None, now)
        .await
        .unwrap();
    assert_eq!(
        changer(&mut c, &inscription, NOUVEAU, NOUVEAU).await.status,
        StatusCode::NOT_FOUND
    );
    // Et un jeton de réinitialisation n'ouvre pas la page d'inscription.
    let valable = jetons::creer(db, Genre::Reinit, ALICE, Some(alice), None, now)
        .await
        .unwrap();
    assert_eq!(
        c.get(&format!("/inscription/confirmer?t={valable}"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    // Le mot de passe d'Alice n'a pas bougé.
    assert_eq!(
        app.client().login(ALICE, PASSWORD).await.status,
        StatusCode::SEE_OTHER
    );
}

#[tokio::test]
async fn plafonds_par_adresse_dix_minutes_et_trois_par_jour() {
    let (app, faux) = app().await;
    demander(&app, ALICE).await;
    attendre(&faux, 1).await;
    // Dans les 10 minutes : rien ne part, et la réponse reste la même.
    demander(&app, ALICE).await;
    pas_plus_de(&faux, 1).await;
    for n in 2..=3 {
        sqlx::query("UPDATE courrier_envois SET envoye_le = envoye_le - 700")
            .execute(&app.state.db)
            .await
            .unwrap();
        demander(&app, ALICE).await;
        attendre(&faux, n).await;
    }
    sqlx::query("UPDATE courrier_envois SET envoye_le = envoye_le - 700")
        .execute(&app.state.db)
        .await
        .unwrap();
    demander(&app, ALICE).await;
    pas_plus_de(&faux, 3).await;
}

/// B2 : un compte suspendu garde ce chemin vers ses données, et rien d'autre.
#[tokio::test]
async fn un_compte_suspendu_retrouve_son_mot_de_passe_pour_partir() {
    let (app, faux) = app().await;
    sqlx::query("UPDATE users SET suspended_at = 1, suspension_motif = 'raison' WHERE email = ?")
        .bind(BOB)
        .execute(&app.state.db)
        .await
        .unwrap();
    demander(&app, BOB).await;
    let jeton = jeton_du(&attendre(&faux, 1).await[0]);
    let mut c = app.client();
    let fait = changer(&mut c, &jeton, NOUVEAU, NOUVEAU).await;
    assert_eq!(fait.status, StatusCode::SEE_OTHER, "{}", fait.body);
    assert_eq!(c.get("/").await.location(), "/suspendu");
    assert!(c.get("/suspendu").await.body.contains("raison"));
}
