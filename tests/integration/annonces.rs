//! Les annonces à tous les comptes (src/annonces.rs, migration 0072 ; SPEC,
//! « Annonces »).

use std::time::Duration;

use axum::http::{Method, StatusCode};
use dashu::annonces::envoyer_a_tous;
use dashu::courrier::{Echec, Plafond};
use serde_json::json;

use crate::app_connexion::telephone;
use crate::common::smtp::FauxSmtp;
use crate::common::{ALICE, BOB, TestApp, between, captured_logs};
use crate::mcp::{call, create_token, rpc};

const ADMIN: &str = "/settings/instance/annonces";
const TITRE: &str = "Survol change bientôt";
const JAMAIS: &str = "2099-01-01";

async fn executer(app: &TestApp, sql: &str) {
    sqlx::query(sql).execute(&app.state.db).await.unwrap();
}

async fn nombre(app: &TestApp, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Publie par la page de l'administrateur (Alice) ; rend le numéro.
async fn publier(app: &TestApp, texte: &str, effet: &str) -> i64 {
    let mut alice = app.logged_in(ALICE).await;
    alice.get(ADMIN).await;
    let r = alice
        .post(
            ADMIN,
            &[
                ("titre", TITRE),
                ("texte", texte),
                ("lien", "/cgu"),
                ("effet", effet),
                ("fin", JAMAIS),
            ],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    nombre(app, "SELECT max(id) FROM annonces").await
}

#[tokio::test]
async fn le_bandeau_se_reduit_apres_j_ai_compris_et_garde_la_date() {
    let app = TestApp::new().await;
    let id = publier(&app, "Un <b>texte</b>\nsur deux lignes", JAMAIS).await;
    let mut bob = app.logged_in(BOB).await;
    let page = bob.get("/").await.body;
    assert!(page.contains(TITRE));
    assert!(page.contains("compris</button>"));
    // Texte brut, échappé.
    assert!(!page.contains("<b>texte</b>"));
    assert_eq!(nombre(&app, "SELECT affichages FROM annonces").await, 1);
    bob.get("/").await;
    assert_eq!(nombre(&app, "SELECT affichages FROM annonces").await, 1);

    let numero = id.to_string();
    let r = bob.post("/annonces", &[("id", &numero)]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    executer(&app, "UPDATE annonce_lectures SET lue_le = 5").await;
    // Une seconde fois : la première date reste.
    bob.post("/annonces", &[("id", &numero)]).await;
    assert_eq!(nombre(&app, "SELECT lue_le FROM annonce_lectures").await, 5);

    // Une ligne, jusqu'à la date d'effet ; puis plus rien, sauf sur sa page.
    let page = bob.get("/").await.body;
    assert!(page.contains("annonce-reduite"));
    assert!(!page.contains("compris</button>"));
    // Avant-hier, et non 1970 : 12 mois après, l'annonce ne se montre plus à
    // personne.
    executer(
        &app,
        "UPDATE annonces SET effet_le = unixepoch() - 2 * 86400",
    )
    .await;
    assert!(!bob.get("/").await.body.contains(TITRE));
    assert!(bob.get("/annonces").await.body.contains(TITRE));

    // Isolement : la réponse de Bob ne change rien pour Alice.
    let mut alice = app.logged_in(ALICE).await;
    assert!(alice.get("/").await.body.contains("compris</button>"));
}

#[tokio::test]
async fn ni_un_compte_cree_apres_ni_une_annonce_finie() {
    let app = TestApp::new().await;
    let id = publier(&app, "Texte", "").await.to_string();
    executer(
        &app,
        &format!("UPDATE users SET created_at = 4000000000 WHERE email = '{BOB}'"),
    )
    .await;
    let mut bob = app.logged_in(BOB).await;
    assert!(!bob.get("/").await.body.contains(TITRE));
    assert!(!bob.get("/annonces").await.body.contains(TITRE));
    let r = bob.post("/annonces", &[("id", &id)]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    executer(&app, "UPDATE annonces SET publiee_le = 1, fin_le = 2").await;
    executer(&app, "UPDATE users SET created_at = 1").await;
    assert!(!bob.get("/").await.body.contains(TITRE));
    assert!(bob.get("/annonces").await.body.contains(TITRE));
}

#[tokio::test]
async fn un_compte_en_lecture_seule_ou_suspendu_lit_et_repond() {
    let app = TestApp::new().await.avec_paiement().await;
    let id = publier(&app, "Texte", "").await.to_string();
    executer(
        &app,
        &format!("UPDATE users SET essai_jusqu_au = 1 WHERE email = '{BOB}'"),
    )
    .await;
    let mut bob = app.logged_in(BOB).await;
    assert!(bob.get("/").await.body.contains(TITRE));
    let r = bob.post("/annonces", &[("id", &id)]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);

    executer(&app, "DELETE FROM annonce_lectures").await;
    executer(
        &app,
        &format!(
            "UPDATE users SET suspended_at = 1, suspension_motif = 'essai' WHERE email = '{BOB}'"
        ),
    )
    .await;
    assert_eq!(bob.get("/").await.location(), "/suspendu");
    assert!(bob.get("/suspendu").await.body.contains(TITRE));
    assert!(bob.get("/annonces").await.body.contains(TITRE));
    let r = bob.post("/annonces", &[("id", &id)]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert_eq!(
        nombre(&app, "SELECT count(lue_le) FROM annonce_lectures").await,
        1
    );
}

#[tokio::test]
async fn seul_l_administrateur_publie_et_envoie() {
    let app = TestApp::new().await;
    let id = publier(&app, "Texte", "").await;
    let mut bob = app.logged_in(BOB).await;
    bob.get("/").await;
    assert_eq!(bob.get(ADMIN).await.status, StatusCode::NOT_FOUND);
    let form = [("titre", "x"), ("texte", "x"), ("fin", JAMAIS)];
    assert_eq!(bob.post(ADMIN, &form).await.status, StatusCode::NOT_FOUND);
    let envoi = format!("{ADMIN}/{id}/envoyer");
    assert_eq!(bob.post(&envoi, &[]).await.status, StatusCode::NOT_FOUND);
    assert_eq!(nombre(&app, "SELECT count(*) FROM annonces").await, 1);

    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get(ADMIN).await.body;
    assert!(page.contains("E-mails à envoyer\u{a0}: 2"), "{page}");
    // Un lien vers un autre site ne se publie pas.
    let form = [
        ("titre", "x"),
        ("texte", "x"),
        ("lien", "//ailleurs.test"),
        ("fin", JAMAIS),
    ];
    let r = alice.post(ADMIN, &form).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn l_app_lit_et_acquitte_meme_en_lecture_seule() {
    let app = TestApp::new().await.avec_paiement().await;
    let (acces, _) = telephone(&app, BOB).await;
    let id = publier(&app, "Texte", JAMAIS).await;
    executer(
        &app,
        &format!("UPDATE users SET essai_jusqu_au = 1 WHERE email = '{BOB}'"),
    )
    .await;
    let liste = "/api/app/v1/annonces";
    let (statut, corps) = app.api(Method::GET, liste, None, Some(&acces)).await;
    assert_eq!(statut, StatusCode::OK, "{corps}");
    let annonce = &corps["annonces"][0];
    assert_eq!(annonce["id"], id);
    assert_eq!(annonce["lien"], "/cgu");
    assert_eq!(annonce["a_lire"], true);
    let lue = format!("{liste}/{id}/lue");
    let (statut, corps) = app.api(Method::POST, &lue, None, Some(&acces)).await;
    assert_eq!(statut, StatusCode::OK, "{corps}");
    let (_, corps) = app.api(Method::GET, liste, None, Some(&acces)).await;
    let annonce = &corps["annonces"][0];
    assert!(annonce["lue_le"].is_string(), "{corps}");
    assert_eq!(annonce["a_lire"], false);
    assert_eq!(annonce["reduite"], true);
    let inconnue = format!("{liste}/999/lue");
    let (statut, _) = app.api(Method::POST, &inconnue, None, Some(&acces)).await;
    assert_eq!(statut, StatusCode::NOT_FOUND);
    // La lecture seule tient pour le reste.
    let (statut, _) = app
        .api(
            Method::DELETE,
            "/api/app/v1/settings/avatar",
            None,
            Some(&acces),
        )
        .await;
    assert_ne!(statut, StatusCode::OK);
}

#[tokio::test]
async fn l_envoi_reprend_sans_doublon_et_garde_la_preuve() {
    captured_logs();
    let faux = FauxSmtp::demarrer().await;
    let app = TestApp::with_smtp(faux.config()).await;
    app.add_user("caro@example.test").await;
    let id = publier(&app, "Première ligne\nSeconde ligne", JAMAIS).await;
    // Publier n'envoie rien.
    assert!(faux.messages().is_empty());

    // Bob est refusé pour de bon ; Alice et Caro reçoivent chacune le leur.
    faux.etat()
        .rcpt
        .insert(BOB.into(), "550 5.1.1 inconnue".into());
    envoyer_a_tous(&app.state, id, Duration::ZERO)
        .await
        .unwrap();
    let messages = faux.messages();
    assert_eq!(messages.len(), 2);
    assert!(messages.iter().all(|m| m.a.len() == 1));
    assert_eq!(messages[0].objet(), TITRE);
    assert!(messages[0].corps().contains("Seconde ligne"));

    // Relancer n'écrit à personne une seconde fois.
    executer(&app, "DELETE FROM courrier_envois").await;
    envoyer_a_tous(&app.state, id, Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(faux.messages().len(), 2);

    // Arrêt au milieu : Alice est faite, Caro coupée pendant son message
    // (jamais renvoyé), Bob pas commencé : seul Bob reçoit le sien.
    executer(
        &app,
        &format!(
            "DELETE FROM annonce_envois
              WHERE user_id = (SELECT id FROM users WHERE email = '{BOB}')"
        ),
    )
    .await;
    // L'adresse est liée en paramètre : écrite dans le SQL, elle serait gardée
    // par les journaux de sqlx, et le contrôle de fin de test la prendrait
    // pour une fuite.
    sqlx::query(
        "UPDATE annonce_envois SET envoye_le = NULL
          WHERE user_id = (SELECT id FROM users WHERE email = ?)",
    )
    .bind("caro@example.test")
    .execute(&app.state.db)
    .await
    .unwrap();
    faux.etat().rcpt.clear();
    envoyer_a_tous(&app.state, id, Duration::ZERO)
        .await
        .unwrap();
    let messages = faux.messages();
    assert_eq!(messages.len(), 3);
    assert!(messages[2].a[0].contains(BOB));

    // Le nombre de comptes prévenus reste après une suppression.
    assert_eq!(nombre(&app, "SELECT courriels FROM annonces").await, 3);
    executer(&app, &format!("DELETE FROM users WHERE email = '{BOB}'")).await;
    assert_eq!(nombre(&app, "SELECT courriels FROM annonces").await, 3);
    assert_eq!(nombre(&app, "SELECT comptes FROM annonces").await, 3);
    assert_eq!(nombre(&app, "SELECT count(*) FROM annonce_envois").await, 2);

    let journaux = String::from_utf8_lossy(&captured_logs().0.lock().unwrap()).into_owned();
    assert!(!journaux.contains("caro@example.test"));
}

#[tokio::test]
async fn l_envoi_laisse_une_part_du_plafond_du_jour_aux_autres_courriels() {
    let faux = FauxSmtp::demarrer().await;
    let mut smtp = faux.config();
    smtp.max_per_day = 5;
    let app = TestApp::with_smtp(smtp).await;
    for n in 0..4 {
        app.add_user(&format!("p{n}@example.test")).await;
    }
    let id = publier(&app, "Texte", "").await;
    let arret = envoyer_a_tous(&app.state, id, Duration::ZERO).await;
    assert!(
        matches!(arret, Err(Echec::Plafond(Plafond::Jour))),
        "{arret:?}"
    );
    // Plafond 5 : 3 places pour les autres courriels, moins 1 pour que
    // l'annonce n'en prenne pas toute la part : 2 places pour elle.
    assert_eq!(faux.messages().len(), 2);
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get(ADMIN).await.body;
    assert!(page.contains("E-mails à envoyer\u{a0}: 4"), "{page}");
    assert!(page.contains("reprends demain"));
    assert!(page.contains("mots de passe oubliés"));
    // Chaque lendemain, la reprise en envoie encore 2, jusqu'à la fin.
    executer(&app, "DELETE FROM courrier_envois").await;
    let encore = envoyer_a_tous(&app.state, id, Duration::ZERO).await;
    assert!(matches!(encore, Err(Echec::Plafond(Plafond::Jour))));
    assert_eq!(faux.messages().len(), 4);
    executer(&app, "DELETE FROM courrier_envois").await;
    envoyer_a_tous(&app.state, id, Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(faux.messages().len(), 6);
}

#[tokio::test]
async fn une_annonce_arretee_laisse_partir_un_mot_de_passe_oublie_puis_une_inscription() {
    let faux = FauxSmtp::demarrer().await;
    let mut smtp = faux.config();
    smtp.max_per_day = 10;
    let app = TestApp::with_smtp(smtp).await;
    for n in 0..6 {
        app.add_user(&format!("p{n}@example.test")).await;
    }
    let id = publier(&app, "Texte", "").await;
    // Plafond 10 : 6 places pour les autres courriels, 4 pour l'annonce.
    let arret = envoyer_a_tous(&app.state, id, Duration::ZERO).await;
    assert!(
        matches!(arret, Err(Echec::Plafond(Plafond::Jour))),
        "{arret:?}"
    );
    assert_eq!(faux.messages().len(), 4);
    // Le dernier compte n'a pas reçu l'annonce : son « mot de passe oublié » part.
    let (courrier, db, base) = (
        &app.state.courrier,
        &app.state.db,
        &app.state.config.base_url,
    );
    let (pas_prevenu, user): (String, i64) =
        sqlx::query_as("SELECT email, id FROM users ORDER BY id DESC LIMIT 1")
            .fetch_one(db)
            .await
            .unwrap();
    let now = dashu::time::now();
    dashu::courrier::envoyer_reinit(courrier, db, base, now, &pas_prevenu, user)
        .await
        .expect("mot de passe oublié");
    // Puis une inscription.
    dashu::courrier::envoyer_verification(
        courrier,
        db,
        base,
        now,
        "nouvelle@example.test",
        None,
        None,
    )
    .await
    .expect("inscription");
    assert_eq!(faux.messages().len(), 6);
    // L'annonce, elle, reste arrêtée jusqu'à la remise à zéro.
    let toujours = envoyer_a_tous(&app.state, id, Duration::ZERO).await;
    assert!(matches!(toujours, Err(Echec::Plafond(Plafond::Jour))));
    assert_eq!(faux.messages().len(), 6);
}

#[tokio::test]
async fn un_double_envoi_du_formulaire_ne_publie_qu_une_fois() {
    let app = TestApp::new().await;
    publier(&app, "Texte", "").await;
    publier(&app, "Texte", "").await;
    assert_eq!(nombre(&app, "SELECT count(*) FROM annonces").await, 1);
    publier(&app, "Autre texte", "").await;
    assert_eq!(nombre(&app, "SELECT count(*) FROM annonces").await, 2);
    // Passé 10 minutes, c'est un choix.
    executer(&app, "UPDATE annonces SET publiee_le = publiee_le - 601").await;
    publier(&app, "Texte", "").await;
    assert_eq!(nombre(&app, "SELECT count(*) FROM annonces").await, 3);
}

#[tokio::test]
async fn un_seul_envoi_a_la_fois() {
    let faux = FauxSmtp::demarrer().await;
    let app = TestApp::with_smtp(faux.config()).await;
    let id = publier(&app, "Texte", "").await;
    let envoi = format!("{ADMIN}/{id}/envoyer");
    let mut alice = app.logged_in(ALICE).await;
    alice.get(ADMIN).await;

    let tenu = app.state.envoi_annonce.clone().lock_owned().await;
    alice.post(&envoi, &[]).await;
    assert!(alice.get(ADMIN).await.body.contains("Envoi déjà en cours"));
    assert!(faux.messages().is_empty());

    drop(tenu);
    alice.post(&envoi, &[]).await;
    assert!(alice.get(ADMIN).await.body.contains("Envoi commencé"));
    // Pris par la tâche de fond, qui attend 2 s entre deux personnes.
    assert!(app.state.envoi_annonce.try_lock().is_err());
}

#[tokio::test]
async fn les_dates_s_effacent_a_12_mois_et_ne_reviennent_pas() {
    let faux = FauxSmtp::demarrer().await;
    let app = TestApp::with_smtp(faux.config()).await;
    let id = publier(&app, "Texte", JAMAIS).await;
    let mut bob = app.logged_in(BOB).await;
    bob.get("/").await;
    let numero = id.to_string();
    bob.post("/annonces", &[("id", &numero)]).await;
    envoyer_a_tous(&app.state, id, Duration::ZERO)
        .await
        .unwrap();
    let lignes = "SELECT (SELECT count(*) FROM annonce_lectures)
                       + (SELECT count(*) FROM annonce_envois)";
    let gardees = nombre(&app, lignes).await;
    assert!(gardees >= 3, "{gardees}");
    let affichages = nombre(&app, "SELECT affichages FROM annonces").await;

    // La date d'effet compte, même si l'affichage dure encore ; sans elle, la
    // fin de l'affichage. Un jour avant 12 mois : rien ne part.
    let now = dashu::time::now();
    let an = 365 * 86_400;
    let veille = now - an + 86_400;
    for dates in [
        format!("effet_le = {veille}"),
        format!("effet_le = NULL, fin_le = {veille}"),
    ] {
        executer(
            &app,
            &format!("UPDATE annonces SET publiee_le = 1, {dates}"),
        )
        .await;
        dashu::annonces::purger(&app.state.db, now).await.unwrap();
        assert_eq!(nombre(&app, lignes).await, gardees, "{dates}");
    }
    executer(
        &app,
        &format!(
            "UPDATE annonces SET effet_le = {}, fin_le = {}",
            now - an - 1,
            now + 86_400
        ),
    )
    .await;
    executer(&app, "UPDATE users SET created_at = 1").await;
    dashu::annonces::purger(&app.state.db, now).await.unwrap();
    assert_eq!(nombre(&app, lignes).await, 0);

    // Relire, répondre ou renvoyer n'inscrit plus rien.
    assert!(bob.get("/annonces").await.body.contains(TITRE));
    assert!(!bob.get("/").await.body.contains(TITRE));
    let r = bob.post("/annonces", &[("id", &numero)]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get(ADMIN).await.body;
    assert!(page.contains("Dates par compte effacées"));
    assert!(!page.contains("/envoyer"));
    let r = alice.post(&format!("{ADMIN}/{id}/envoyer"), &[]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(nombre(&app, lignes).await, 0);
    // Les nombres restent.
    assert_eq!(
        nombre(&app, "SELECT affichages FROM annonces").await,
        affichages
    );
    assert_eq!(nombre(&app, "SELECT courriels FROM annonces").await, 2);
    assert_eq!(nombre(&app, "SELECT comptes FROM annonces").await, 2);
}

#[tokio::test]
async fn claude_depose_un_brouillon_que_seul_l_administrateur_publie() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let admin = create_token(&mut alice, "Claude").await;
    let autre = create_token(&mut bob, "Claude").await;
    let brouillon = json!({ "titre": TITRE, "texte": "Trois <coupons>", "fin": JAMAIS, "animation": "confettis" });

    // Un autre compte : ni dans sa liste, ni permis.
    for (jeton, vu) in [(&admin, true), (&autre, false)] {
        let (_, corps) = rpc(&app, Some(jeton), "tools/list", json!({})).await;
        assert_eq!(corps.to_string().contains("preparer_annonce"), vu);
    }
    let r = call(&app, &autre, "preparer_annonce", brouillon.clone()).await;
    assert_eq!(r["isError"], true, "{r}");
    let r = call(
        &app,
        &admin,
        "preparer_annonce",
        json!({ "titre": "x", "texte": "x", "fin": JAMAIS, "animation": "neige" }),
    )
    .await;
    assert_eq!(r["isError"], true, "{r}");
    assert_eq!(
        nombre(&app, "SELECT count(*) FROM annonce_brouillon").await,
        0
    );

    let r = call(&app, &admin, "preparer_annonce", brouillon).await;
    assert_eq!(r["isError"], false, "{r}");
    // Rien n'est publié : personne ne le voit, sauf le formulaire.
    assert_eq!(nombre(&app, "SELECT count(*) FROM annonces").await, 0);
    assert!(!bob.get("/").await.body.contains(TITRE));
    let page = alice.get(ADMIN).await.body;
    assert!(page.contains(&format!("value=\"{TITRE}\"")), "{page}");
    assert!(page.contains("value=\"confettis\" selected"), "{page}");
    assert!(!page.contains("<coupons>"));

    // Remplacé pendant la relecture : publier l'ancien laisse le nouveau.
    let version = between(&page, "name=\"version\" value=\"", "\"")
        .unwrap()
        .to_string();
    let second = json!({ "titre": "Autre", "texte": "Autre", "fin": JAMAIS });
    call(&app, &admin, "preparer_annonce", second).await;
    let form = [
        ("titre", TITRE),
        ("texte", "Trois coupons"),
        ("fin", JAMAIS),
        ("animation", "confettis"),
        ("version", version.as_str()),
    ];
    let r = alice.post(ADMIN, &form).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert_eq!(
        nombre(&app, "SELECT count(*) FROM annonce_brouillon").await,
        1
    );

    // La fenêtre de profil passe avant ; puis l'annonce, jusqu'à « J'ai compris ».
    assert!(!bob.get("/").await.body.contains("data-animation"));
    executer(
        &app,
        "UPDATE users SET username = 'bob.test' WHERE username IS NULL AND email LIKE 'bob%'",
    )
    .await;
    let page = bob.get("/").await.body;
    assert!(page.contains("data-animation=\"confettis\""), "{page}");
    let id = nombre(&app, "SELECT max(id) FROM annonces")
        .await
        .to_string();
    bob.post("/annonces", &[("id", &id)]).await;
    assert!(!bob.get("/").await.body.contains("data-animation"));

    let page = alice.get(ADMIN).await.body;
    let version = between(&page, "name=\"version\" value=\"", "\"")
        .unwrap()
        .to_string();
    let form = [
        ("titre", "Autre"),
        ("texte", "Autre"),
        ("fin", JAMAIS),
        ("version", version.as_str()),
    ];
    alice.post(ADMIN, &form).await;
    assert_eq!(
        nombre(&app, "SELECT count(*) FROM annonce_brouillon").await,
        0
    );
}

#[tokio::test]
async fn la_case_e_mail_lance_l_envoi_a_la_publication() {
    let faux = FauxSmtp::demarrer().await;
    let app = TestApp::with_smtp(faux.config()).await;
    let mut alice = app.logged_in(ALICE).await;
    alice.get(ADMIN).await;
    let form = [
        ("titre", TITRE),
        ("texte", "Texte"),
        ("fin", JAMAIS),
        ("courriel", "1"),
    ];
    assert_eq!(alice.post(ADMIN, &form).await.status, StatusCode::SEE_OTHER);
    // L'envoi tourne en tâche de fond.
    for _ in 0..50 {
        if !faux.messages().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(faux.messages()[0].objet(), TITRE);
}
