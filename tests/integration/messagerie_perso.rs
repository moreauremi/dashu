//! La messagerie entre comptes personnels, et l'accord de chacun
//! (src/messagerie, src/messagerie/accord.rs, migration 0073 ; SPEC,
//! « Messagerie »). Les règles communes sont dans messagerie.rs.

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use dashu::messagerie::accord::VERSION;
use serde_json::{Value, json};

use crate::app_connexion::telephone;
use crate::common::{ALICE, BOB, Client, TestApp, between};
use crate::messagerie::{API, a_deux, compter, corps, dire, envoyer, lire, liste, repondre};
use crate::organisations::{A1, A2, deux_ecoles};

pub(crate) const CARO: &str = "caro@example.test";

/// Alice (administratrice de Survol), Bob et Caro, personnels ; Alice partage
/// un espace avec Bob, un autre avec Caro. L'accord vaut pour tous.
pub(crate) async fn personnels() -> TestApp {
    let app = TestApp::with_emails(&[CARO]).await;
    app.add_user(CARO).await;
    for (email, prenom) in [(ALICE, "Alice"), (BOB, "Bob"), (CARO, "Caro")] {
        app.logged_in(email).await;
        sqlx::query(
            "UPDATE users SET first_name = ?, last_name = 'Test', username = ? WHERE email = ?",
        )
        .bind(prenom)
        .bind(format!("{}.test", prenom.to_lowercase()))
        .bind(email)
        .execute(&app.state.db)
        .await
        .unwrap();
    }
    app.share_space(ALICE, "ecole", BOB).await;
    app.share_space(ALICE, "perso", CARO).await;
    app.avec_messagerie().await
}

/// Personne n'a encore répondu ; la date où tous sont joignables est `le`.
async fn sans_reponse(mut app: TestApp, le: i64) -> TestApp {
    executer(&app, "DROP TRIGGER accord_des_tests").await;
    executer(&app, "UPDATE users SET messages_accord_le = NULL").await;
    Arc::make_mut(&mut app.state.config).messagerie_pour_tous = le;
    app.refaire_le_routeur();
    app
}

/// Une date qui n'est pas encore venue.
const PLUS_TARD: i64 = 4_000_000_000;

pub(crate) async fn executer(app: &TestApp, sql: &str) {
    sqlx::query(sql).execute(&app.state.db).await.unwrap();
}

pub(crate) async fn navigateur(app: &TestApp, email: &str) -> Client {
    let mut client = app.logged_in(email).await;
    client.get("/settings/compte").await;
    client
}

async fn gens(moi: &mut Client) -> String {
    moi.get(&format!("{API}/people")).await.body
}

async fn ecrire_a(app: &TestApp, moi: &mut Client, autre: &str) -> StatusCode {
    let user = app.user_id(autre).await;
    moi.post_json(&format!("{API}/conversations"), &json!({ "user": user }))
        .await
        .status
}

async fn accepter(moi: &mut Client) {
    let r = moi
        .json(
            Method::PUT,
            &format!("{API}/agreement"),
            &json!({ "version": VERSION }),
        )
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
}

#[tokio::test]
async fn un_espace_commun_ouvre_la_messagerie_et_elle_continue_apres() {
    let app = personnels().await;
    let mut bob = navigateur(&app, BOB).await;
    // Bob ne connaît qu'Alice ; Caro n'existe pas pour lui.
    let noms = gens(&mut bob).await;
    assert!(noms.contains("Alice") && !noms.contains("Caro"), "{noms}");
    assert_eq!(ecrire_a(&app, &mut bob, CARO).await, StatusCode::NOT_FOUND);
    assert!(bob.get("/plus").await.body.contains("href=\"/messages\""));
    let page = bob.get("/messages").await.body;
    assert!(page.contains("Écris à une personne avec qui tu partages un espace, ou"));

    let c = a_deux(&app, &mut bob, ALICE).await;
    dire(&mut bob, c, "avant le départ").await;
    // Bob quitte l'espace : la conversation continue, comme à l'école quand on
    // sort de l'annuaire ; une nouvelle ne se commence plus.
    executer(&app, "DELETE FROM space_members").await;
    dire(&mut bob, c, "après le départ").await;
    assert!(bob.get("/plus").await.body.contains("href=\"/messages\""));
    assert!(!gens(&mut bob).await.contains("Alice"));
    // Caro n'a plus d'espace partagé : Messages reste, pour les demandes.
    let mut caro = navigateur(&app, CARO).await;
    assert_eq!(caro.get("/messages").await.status, StatusCode::OK);
    assert_eq!(gens(&mut caro).await, "[]");
}

#[tokio::test]
async fn ecole_et_personnel_ne_se_parlent_dans_aucun_sens() {
    let (app, a, _) = deux_ecoles().await;
    dashu::messagerie::regler(&app.state.db, a, true)
        .await
        .unwrap();
    app.logged_in(BOB).await;
    app.logged_in(ALICE).await;
    app.share_space(ALICE, "ecole", BOB).await;
    // Un espace commun entre une école et un compte personnel n'existe pas
    // (0052) ; même forcé dans la base, il n'ouvre rien.
    let espace = app.space_id(ALICE, "ecole").await;
    app.logged_in(A1).await;
    executer(&app, "DROP TRIGGER space_members_meme_org").await;
    executer(
        &app,
        &format!(
            "INSERT INTO space_members (space_id, user_id, slug, position, joined_at)
             SELECT {espace}, id, 'force', 100, 0 FROM users WHERE email = '{A1}'"
        ),
    )
    .await;
    let app = app.avec_messagerie().await;
    let (mut aline, mut bob) = (navigateur(&app, A1).await, navigateur(&app, BOB).await);
    assert_eq!(ecrire_a(&app, &mut aline, BOB).await, StatusCode::NOT_FOUND);
    assert_eq!(ecrire_a(&app, &mut bob, A1).await, StatusCode::NOT_FOUND);
    let id = app.user_id(A1).await;
    assert!(!gens(&mut bob).await.contains(&format!("\"id\":{id},")));

    // La base refuse aussi, dans les deux sens.
    let perso = a_deux(&app, &mut bob, ALICE).await;
    executer(
        &app,
        &format!(
            "INSERT INTO conversations (id, organisation_id, genre, created_at, dernier_at)
             VALUES (900, {a}, 'groupe', 1, 1)"
        ),
    )
    .await;
    for (conversation, email) in [(perso, A1), (900, BOB)] {
        let force = sqlx::query(
            "INSERT INTO conversation_membres (conversation_id, user_id, created_at)
             SELECT ?, id, 0 FROM users WHERE email = ?",
        )
        .bind(conversation)
        .bind(email)
        .execute(&app.state.db)
        .await;
        assert!(force.is_err(), "{email}");
    }
    // Un compte qui a des conversations ne change pas d'école.
    let entree = sqlx::query("UPDATE users SET organisation_id = ? WHERE email = ?")
        .bind(a)
        .bind(BOB)
        .execute(&app.state.db)
        .await;
    assert!(entree.is_err());
}

#[tokio::test]
async fn une_ecole_ouvre_sa_messagerie_elle_meme() {
    let (app, a, _) = deux_ecoles().await;
    dashu::annuaire::regler(&app.state.db, a, true)
        .await
        .unwrap();
    let app = app.avec_messagerie().await;
    let mut aline = navigateur(&app, A1).await;
    assert_eq!(aline.get("/messages").await.status, StatusCode::NOT_FOUND);
    assert!(!aline.get("/plus").await.body.contains("href=\"/messages\""));
    dashu::messagerie::regler(&app.state.db, a, true)
        .await
        .unwrap();
    assert_eq!(aline.get("/messages").await.status, StatusCode::OK);
    dashu::messagerie::regler(&app.state.db, a, false)
        .await
        .unwrap();
    assert_eq!(
        aline.get(&format!("{API}/conversations")).await.status,
        StatusCode::NOT_FOUND
    );
    assert!(
        dashu::messagerie::regler(&app.state.db, 99, true)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn un_groupe_a_trois_demande_que_chacun_se_connaisse() {
    let app = personnels().await;
    let mut alice = navigateur(&app, ALICE).await;
    let users = [app.user_id(BOB).await, app.user_id(CARO).await];
    let creer = json!({ "title": "Vacances", "users": users });
    let chemin = format!("{API}/groups");
    // Bob et Caro ne partagent rien entre eux.
    let r = alice.post_json(&chemin, &creer).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("partager un espace"), "{}", r.body);
    assert_eq!(compter(&app, "SELECT count(*) FROM conversations").await, 0);

    app.share_space(BOB, "perso", CARO).await;
    let r = alice.post_json(&chemin, &creer).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let g = corps(&r)["id"].as_i64().unwrap();
    let mut bob = navigateur(&app, BOB).await;
    let mut caro = navigateur(&app, CARO).await;
    for membre in [&mut bob, &mut caro] {
        assert_eq!(repondre(membre, g, true).await, StatusCode::NO_CONTENT);
    }
    dire(&mut caro, g, "bonjour").await;
    let vue = lire(&mut bob, g).await;
    assert!(vue.to_string().contains("bonjour"));
}

#[tokio::test]
async fn bloquer_ou_suspendre_arrete_un_compte_personnel() {
    let app = personnels().await;
    let mut alice = navigateur(&app, ALICE).await;
    let mut bob = navigateur(&app, BOB).await;
    let c = a_deux(&app, &mut bob, ALICE).await;
    dire(&mut bob, c, "un").await;
    let id_bob = app.user_id(BOB).await;
    alice.post(&format!("/bloquer/{id_bob}"), &[]).await;
    let r = envoyer(&mut bob, c, "deux", "cle-bloquee").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    // L'ancien se lit, sans dire pourquoi rien ne part.
    assert_eq!(lire(&mut bob, c).await["state"], "open");
    assert_eq!(lire(&mut alice, c).await["state"], "blocked");

    let mut caro = navigateur(&app, CARO).await;
    let d = a_deux(&app, &mut caro, ALICE).await;
    dire(&mut caro, d, "un").await;
    executer(
        &app,
        &format!("UPDATE users SET suspended_at = 1 WHERE email = '{CARO}'"),
    )
    .await;
    let r = envoyer(&mut alice, d, "deux", "cle-suspendue").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        caro.get(&format!("{API}/conversations")).await.status,
        StatusCode::SEE_OTHER
    );
}

/// Sans école, un signalement va à l'administrateur de Survol ; s'il est en
/// cause ou membre du groupe, à personne, et la page donne les contacts.
#[tokio::test]
async fn signaler_sans_ecole() {
    let app = personnels().await;
    app.share_space(BOB, "perso", CARO).await;
    let mut alice = navigateur(&app, ALICE).await;
    let mut bob = navigateur(&app, BOB).await;
    let mut caro = navigateur(&app, CARO).await;
    let c = a_deux(&app, &mut caro, BOB).await;
    dire(&mut caro, c, "message pénible").await;
    let motif = [("motif", "harcelement")];
    let quoi = format!("/signaler/conversation/{c}");
    let page = bob.get(&quoi).await.body;
    assert!(page.contains("Envoyer le signalement"));
    assert!(!page.contains("mon école"));
    bob.post(&quoi, &motif).await;
    let admin = "SELECT count(*) FROM signalements_admin";
    assert_eq!(compter(&app, admin).await, 1);

    // Alice est l'administratrice : à deux, puis dans un groupe.
    let d = a_deux(&app, &mut bob, ALICE).await;
    dire(&mut bob, d, "bonjour").await;
    let users = [app.user_id(BOB).await, app.user_id(CARO).await];
    let r = alice
        .post_json(
            &format!("{API}/groups"),
            &json!({ "title": "À trois", "users": users }),
        )
        .await;
    let g = corps(&r)["id"].as_i64().unwrap();
    repondre(&mut bob, g, true).await;
    for conversation in [d, g] {
        let quoi = format!("/signaler/conversation/{conversation}");
        let page = bob.get(&quoi).await.body;
        assert!(page.contains("internet-signalement.gouv.fr"));
        assert!(page.contains("3018"));
        assert!(!page.contains("Envoyer le signalement"));
        bob.post(&quoi, &motif).await;
    }
    assert_eq!(compter(&app, "SELECT count(*) FROM signalements").await, 1);
}

#[tokio::test]
async fn sans_accord_ni_page_ni_joignable_ni_visible() {
    let app = sans_reponse(personnels().await, PLUS_TARD).await;
    let mut alice = navigateur(&app, ALICE).await;
    let mut bob = navigateur(&app, BOB).await;
    // L'entrée est là, et ouvre la page de l'accord.
    assert!(bob.get("/plus").await.body.contains("href=\"/messages\""));
    let page = bob.get("/messages").await.body;
    assert!(page.contains(
        "Les messages ne sont pas chiffrés comme tes notes, et s&#39;effacent après 12 mois. Rémi"
    ));
    assert!(page.contains("accepte dès maintenant"));
    // Trois lignes, puis tout le texte replié ; ce qui engage reste hors du pli, avec son lien.
    let bref = between(&page, "class=\"msg-bref\"", "</ul>").expect("trois lignes");
    assert_eq!(bref.matches("<li>").count(), 3);
    assert!(bref.contains("pourrait les lire"));
    let pli = between(&page, "class=\"msg-tout\"", "</details>").expect("tout lire");
    assert_eq!(pli.matches("<p>").count(), 7);
    let visible = page.replace(pli, "");
    let cgu = between(&visible, "class=\"msg-cgu\"", "J&#39;accepte").expect("conditions");
    assert!(cgu.contains("utilisation du 23 décembre 2026") && cgu.contains("href=\"/cgu\""));
    assert!(page.contains("avec qui tu partages un espace") && !page.contains("ton école"));
    let vue = liste(&mut bob).await;
    assert_eq!(vue["conversations"], json!([]));
    assert_eq!(vue["agreement"]["version"], VERSION);
    assert!(vue["agreement"]["decline"].is_string());
    for chemin in ["/people", "/settings", "/live"] {
        let r = bob.get(&format!("{API}{chemin}")).await;
        assert!(r.status.is_client_error(), "{chemin} : {}", r.status);
    }

    // Des conditions dépassées ne s'acceptent pas.
    let r = alice
        .json(
            Method::PUT,
            &format!("{API}/agreement"),
            &json!({ "version": "2020-01-01" }),
        )
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    accepter(&mut alice).await;
    let vue = liste(&mut alice).await;
    assert!(vue["agreement"].is_null(), "{vue}");
    // Bob n'a pas accepté : absent, et introuvable comme un inconnu.
    assert_eq!(gens(&mut alice).await, "[]");
    assert_eq!(ecrire_a(&app, &mut alice, BOB).await, StatusCode::NOT_FOUND);
    let r = alice
        .post_json(
            &format!("{API}/groups"),
            &json!({ "title": "Duo", "users": [app.user_id(BOB).await] }),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    // Par la page du site, avec la version lue.
    let r = bob.post("/messages/accord", &[("version", VERSION)]).await;
    assert_eq!(r.location(), "/messages");
    assert!(gens(&mut alice).await.contains("Bob"));
    let accords = "SELECT count(*) FROM users WHERE messages_accord_le > 0
                     AND messages_accord_version IS NOT NULL";
    assert_eq!(compter(&app, accords).await, 2);
    let zip = bob.get("/settings/donnees/export.zip").await;
    if let Some(fichiers) = crate::export::read_zip(&zip.bytes) {
        let csv = String::from_utf8(fichiers["messages-accord.csv"].clone()).unwrap();
        assert!(csv.contains(VERSION), "{csv}");
    }
}

#[tokio::test]
async fn retirer_son_accord_quitte_les_groupes_et_ferme_les_conversations() {
    let app = personnels().await;
    let mut alice = navigateur(&app, ALICE).await;
    let mut bob = navigateur(&app, BOB).await;
    let c = a_deux(&app, &mut bob, ALICE).await;
    dire(&mut bob, c, "un").await;
    dire(&mut alice, c, "non lu").await;
    let users = json!([app.user_id(BOB).await]);
    let mut groupes = Vec::new();
    for titre in ["Rejoint", "Invité"] {
        let r = alice
            .post_json(
                &format!("{API}/groups"),
                &json!({ "title": titre, "users": users }),
            )
            .await;
        groupes.extend(corps(&r)["id"].as_i64());
    }
    repondre(&mut bob, groupes[0], true).await;

    let reglages = bob.get("/settings/compte").await.body;
    assert!(reglages.contains("Fermer Messages"));
    let r = bob.post("/messages/retrait", &[]).await;
    assert_eq!(r.location(), "/settings/compte");
    // Chez Bob : plus d'entrée, plus de conversation, et de quoi rouvrir.
    assert!(!bob.get("/plus").await.body.contains("href=\"/messages\""));
    let vue = liste(&mut bob).await;
    assert_eq!(vue["conversations"], json!([]));
    assert_eq!(vue["agreement"]["decline"], Value::Null);
    assert_eq!(vue["unread"], 0, "pas de pastille sur une page fermée");
    let r = bob.get(&format!("{API}/conversations/{c}")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert!(
        bob.get("/settings/compte")
            .await
            .body
            .contains("Ouvrir Messages")
    );
    // Chez Alice : les anciens messages, un refus neutre, plus de Bob dans les
    // groupes ni dans la liste des personnes.
    let vue = lire(&mut alice, c).await;
    assert_eq!(vue["state"], "open");
    assert!(vue.to_string().contains("\"un\""));
    let r = envoyer(&mut alice, c, "tu es là ?", "cle-retrait").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(!r.body.contains("accord") && !r.body.contains("accept"));
    for g in groupes {
        let membres = lire(&mut alice, g).await["members"].clone();
        assert_eq!(membres.as_array().unwrap().len(), 1, "{membres}");
    }
    assert!(!gens(&mut alice).await.contains("Bob"));

    // La preuve de l'accord reste ; accepter de nouveau la remplace.
    let preuve = format!(
        "SELECT count(*) FROM users WHERE email = '{BOB}' AND messages_accord_le = 1
            AND messages_retrait_le IS NOT NULL"
    );
    assert_eq!(compter(&app, &preuve).await, 1);
    // Elle s'efface 12 mois après le retrait ; le refus, lui, reste. Celle
    // d'Alice, toujours dans Messages, n'est pas touchée.
    let (now, an) = (dashu::time::now(), 365 * 86_400);
    let menage = dashu::messagerie::accord::purger;
    menage(&app.state.db, now + an - 60, 0).await.unwrap();
    assert_eq!(compter(&app, &preuve).await, 1);
    menage(&app.state.db, now + an + 60, now + 86_400)
        .await
        .unwrap();
    assert_eq!(compter(&app, &preuve).await, 1, "jamais avant la date");
    menage(&app.state.db, now + an + 60, 0).await.unwrap();
    assert_eq!(compter(&app, &preuve).await, 0);
    let encore = "SELECT count(*) FROM users WHERE messages_accord_le = 1";
    assert_eq!(compter(&app, encore).await, 2);
    assert!(liste(&mut bob).await["agreement"].is_object());
    // Le refus tient même quand tous sont joignables ; accepter rend tout.
    accepter(&mut bob).await;
    dire(&mut alice, c, "de retour").await;
    assert!(lire(&mut bob, c).await.to_string().contains("de retour"));
}

#[tokio::test]
async fn l_app_demande_l_accord_meme_en_lecture_seule() {
    let app = sans_reponse(personnels().await, PLUS_TARD)
        .await
        .avec_paiement()
        .await;
    let (acces, _) = telephone(&app, BOB).await;
    executer(
        &app,
        &format!("UPDATE users SET essai_jusqu_au = 1 WHERE email = '{BOB}'"),
    )
    .await;
    const APP: &str = "/api/app/v1/messaging";
    let appel = async |methode: Method, chemin: &str, corps: Option<Value>| {
        app.api(methode, &format!("{APP}{chemin}"), corps, Some(&acces))
            .await
    };
    let (statut, vue) = appel(Method::GET, "/conversations", None).await;
    assert_eq!(statut, StatusCode::OK);
    let version = vue["agreement"]["version"].clone();
    let (statut, _) = appel(Method::GET, "/settings", None).await;
    assert_eq!(statut, StatusCode::NOT_FOUND);
    let accord = json!({ "version": version });
    let (statut, _) = appel(Method::PUT, "/agreement", Some(accord)).await;
    assert_eq!(statut, StatusCode::NO_CONTENT);
    let (_, reglages) = appel(Method::GET, "/settings", None).await;
    assert!(reglages["agreement"]["accepted_at"].is_i64(), "{reglages}");
    assert!(reglages["agreement"]["withdraw"].is_string());
    let (statut, _) = appel(Method::DELETE, "/agreement", None).await;
    assert_eq!(statut, StatusCode::NO_CONTENT);
    let (_, vue) = appel(Method::GET, "/conversations", None).await;
    assert!(vue["agreement"].is_object());
}

#[tokio::test]
async fn eteinte_404_pour_un_compte_personnel() {
    let app = TestApp::new().await;
    app.logged_in(BOB).await;
    app.logged_in(ALICE).await;
    app.share_space(ALICE, "ecole", BOB).await;
    let mut bob = navigateur(&app, BOB).await;
    for chemin in ["/messages", "/messages/api/conversations"] {
        assert_eq!(bob.get(chemin).await.status, StatusCode::NOT_FOUND);
    }
    for chemin in ["/messages/accord", "/messages/retrait"] {
        let r = bob.post(chemin, &[("version", VERSION)]).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{chemin}");
    }
    assert!(!bob.get("/plus").await.body.contains("href=\"/messages\""));
}

/// À l'école, « Écrire » dans l'annuaire vers quelqu'un qui n'a pas accepté :
/// un refus neutre, pas une page d'erreur.
#[tokio::test]
async fn ecrire_depuis_l_annuaire_reste_neutre() {
    let (app, a, _) = deux_ecoles().await;
    dashu::messagerie::regler(&app.state.db, a, true)
        .await
        .unwrap();
    let app = sans_reponse(app.avec_messagerie().await, PLUS_TARD).await;
    let mut aline = navigateur(&app, A1).await;
    let ecrire = format!("/messages/ecrire/{}", app.user_id(A2).await);
    assert_eq!(aline.post(&ecrire, &[]).await.location(), "/messages");
    accepter(&mut aline).await;
    assert_eq!(aline.post(&ecrire, &[]).await.location(), "/mon-ecole");
    let page = aline.get("/settings/compte").await.body;
    assert!(page.contains("pas joignable"));
}

/// Passé la date, un compte qui n'a rien répondu est joignable ; sa première
/// ouverture montre quand même les conditions.
#[tokio::test]
async fn apres_la_date_joignable_mais_les_conditions_d_abord() {
    let app = sans_reponse(personnels().await, 0).await;
    let mut alice = navigateur(&app, ALICE).await;
    let mut bob = navigateur(&app, BOB).await;
    accepter(&mut alice).await;
    assert!(gens(&mut alice).await.contains("Bob"));
    let c = a_deux(&app, &mut alice, BOB).await;
    dire(&mut alice, c, "tu es là").await;

    let page = bob.get("/messages").await.body;
    assert!(page.contains("ai compris, ouvrir Messages"));
    assert!(page.contains("Ne pas ouvrir Messages"));
    assert!(!page.contains("tu es là") && !page.contains("dès maintenant"));
    let vue = liste(&mut bob).await;
    assert_eq!(vue["conversations"], json!([]));
    assert_eq!(vue["unread"], 1);
    assert!(vue["agreement"].is_object());
    let lecture = format!("{API}/conversations/{c}");
    assert_eq!(bob.get(&lecture).await.status, StatusCode::NOT_FOUND);

    accepter(&mut bob).await;
    assert!(lire(&mut bob, c).await.to_string().contains("tu es là"));

    // Caro refuse sans jamais avoir accepté : plus joignable.
    let mut caro = navigateur(&app, CARO).await;
    assert!(gens(&mut alice).await.contains("Caro"));
    caro.post("/messages/retrait", &[]).await;
    assert!(!gens(&mut alice).await.contains("Caro"));
}

/// Sans espace partagé, un compte personnel peut refuser : il n'est jamais
/// joignable, même quand un espace arrive et que la date est passée.
#[tokio::test]
async fn refuser_sans_espace_partage() {
    let app = sans_reponse(personnels().await, 0).await;
    executer(&app, "DELETE FROM space_members").await;
    let mut caro = navigateur(&app, CARO).await;
    let page = caro.get("/messages").await.body;
    assert!(page.contains("Ne pas ouvrir Messages"));
    let r = caro.post("/messages/retrait", &[]).await;
    assert_eq!(r.location(), "/settings/compte");
    let reglages = caro.get("/settings/compte").await.body;
    assert!(reglages.contains("Tu as choisi de ne pas ouvrir Messages"));

    app.share_space(ALICE, "ecole", CARO).await;
    let mut alice = navigateur(&app, ALICE).await;
    accepter(&mut alice).await;
    assert!(!gens(&mut alice).await.contains("Caro"));
    accepter(&mut caro).await;
    assert!(gens(&mut alice).await.contains("Caro"));
}

/// Pas de suspension avant la date promise pour un compte d'avant le 23
/// décembre 2026 qui n'a pas accepté, sauf urgence confirmée.
#[tokio::test]
async fn pas_de_suspension_avant_la_date_sans_accord() {
    let app = sans_reponse(personnels().await, PLUS_TARD).await;
    app.share_space(BOB, "perso", CARO).await;
    executer(&app, "UPDATE users SET created_at = 1").await;
    let mut alice = navigateur(&app, ALICE).await;
    let mut bob = navigateur(&app, BOB).await;
    let id_caro = app.user_id(CARO).await;
    bob.post(
        &format!("/signaler/profil/{id_caro}"),
        &[("motif", "danger")],
    )
    .await;
    let id = compter(&app, "SELECT max(id) FROM signalements").await;
    let admin = "/settings/instance/signalements";
    assert!(alice.get(admin).await.body.contains("name=\"urgence\""));
    let decision = format!("{admin}/{id}");
    let suspendus = "SELECT count(*) FROM users WHERE suspended_at IS NOT NULL";
    let form = [("action", "suspendre"), ("raison", "Menaces")];
    alice.post(&decision, &form).await;
    assert_eq!(compter(&app, suspendus).await, 0);
    assert!(
        alice
            .get(admin)
            .await
            .body
            .contains("pas de suspension avant")
    );

    let mut urgente = form.to_vec();
    urgente.extend([("urgence", "1")]);
    alice.post(&decision, &urgente).await;
    assert_eq!(compter(&app, suspendus).await, 1);
    // Un compte qui a accepté, lui, est tenu par les conditions.
    executer(&app, "UPDATE users SET suspended_at = NULL").await;
    executer(&app, "UPDATE users SET messages_accord_le = 1").await;
    alice.post(&decision, &form).await;
    assert_eq!(compter(&app, suspendus).await, 1);
}

// ---------------------------------------------------------------------
// Demandes par @nom (src/messagerie/demandes.rs, migration 0078)
// ---------------------------------------------------------------------

/// Bob et Caro ne partagent rien entre eux (chacun partage un espace avec
/// Alice, pas le même) ; Caro reçoit les demandes.
async fn sans_espace() -> TestApp {
    let app = personnels().await;
    executer(
        &app,
        &format!("UPDATE users SET messages_demandes = 1 WHERE email = '{CARO}'"),
    )
    .await;
    let communs = format!(
        "SELECT count(*) FROM space_access a JOIN space_access b ON b.space_id = a.space_id
          WHERE a.user_id = (SELECT id FROM users WHERE email = '{BOB}')
            AND b.user_id = (SELECT id FROM users WHERE email = '{CARO}')"
    );
    assert_eq!(compter(&app, &communs).await, 0, "aucun espace commun");
    app
}

async fn demander(moi: &mut Client, nom: &str) -> crate::common::TestResponse {
    moi.post_json(&format!("{API}/requests"), &json!({ "username": nom }))
        .await
}

async fn repondre_demande(moi: &mut Client, id: i64, accept: bool) -> Value {
    let r = moi
        .post_json(
            &format!("{API}/requests/{id}/answer"),
            &json!({ "accept": accept }),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    corps(&r)
}

/// Tout ce que l'expéditeur peut lire de ses demandes : la liste, la page et
/// l'export, sans le nom tapé.
async fn vu_par_l_expediteur(moi: &mut Client, nom: &str) -> Vec<String> {
    let page = moi.get("/messages").await.body;
    let donnees = crate::common::between(&page, "data-demandes=\"", "\"")
        .expect("demandes de la page")
        .to_string();
    let mut vu = vec![liste(moi).await.to_string(), donnees];
    let zip = moi.get("/settings/donnees/export.zip").await;
    let fichiers = crate::export::read_zip(&zip.bytes);
    // Sans Python l'export n'est pas comparé : permis chez soi, pas dans la CI.
    assert!(fichiers.is_some() || std::env::var_os("CI").is_none());
    if let Some(fichiers) = fichiers {
        vu.extend([String::from_utf8(fichiers["messages-demandes.csv"].clone()).unwrap()]);
    }
    vu.iter().map(|v| v.replace(nom, "NOM")).collect()
}

/// Le cœur de la règle : dans chaque cas, la réponse et tout ce que
/// l'expéditeur peut lire ensuite sont les mêmes, à l'octet près.
#[tokio::test]
async fn l_expediteur_ne_distingue_aucun_cas() {
    let app = sans_espace().await;
    let mut bob = navigateur(&app, BOB).await;
    let cas = format!("UPDATE users SET {{}} WHERE email = '{CARO}'");
    let (id_bob, id_caro) = (app.user_id(BOB).await, app.user_id(CARO).await);
    let mut attendu: Option<(String, Vec<String>)> = None;
    for (nom, mise_en_place, remise, arrive) in [
        ("caro.test", String::new(), String::new(), true),
        ("personne.ici", String::new(), String::new(), false),
        (
            "caro.test",
            cas.replace("{}", "messages_demandes = 0"),
            cas.replace("{}", "messages_demandes = 1"),
            false,
        ),
        (
            "caro.test",
            cas.replace("{}", "messages_demandes = NULL"),
            cas.replace("{}", "messages_demandes = 1"),
            false,
        ),
        (
            "caro.test",
            cas.replace("{}", "trouvable = 0"),
            cas.replace("{}", "trouvable = 1"),
            false,
        ),
        (
            "caro.test",
            cas.replace("{}", "suspended_at = 1"),
            cas.replace("{}", "suspended_at = NULL"),
            false,
        ),
        (
            "caro.test",
            cas.replace("{}", "messages_retrait_le = 1"),
            cas.replace("{}", "messages_retrait_le = NULL"),
            false,
        ),
        (
            "caro.test",
            format!("INSERT INTO blocages VALUES ({id_caro}, {id_bob}, 1)"),
            "DELETE FROM blocages".into(),
            false,
        ),
        // Déjà demandée, sous un nom qu'elle a changé depuis.
        (
            "caro.test",
            format!(
                "INSERT INTO message_demandes (de_id, nom, pour_id, created_at, reponse)
                 VALUES ({id_bob}, 'ancien.nom', {id_caro}, 1, 'refusee')"
            ),
            String::new(),
            false,
        ),
        // Trop de demandes reçues.
        (
            "caro.test",
            format!(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 30)
                 INSERT INTO message_demandes (de_id, nom, pour_id, created_at)
                 SELECT (SELECT id FROM users WHERE email = '{ALICE}'), 'n' || i, {id_caro},
                        4000000000 FROM n"
            ),
            String::new(),
            false,
        ),
    ] {
        executer(&app, "DELETE FROM message_demandes").await;
        if !mise_en_place.is_empty() {
            executer(&app, &mise_en_place).await;
        }
        let r = demander(&mut bob, &format!("@{nom}")).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        let recue = format!(
            "SELECT count(*) FROM message_demandes WHERE de_id = {id_bob} AND nom = '{nom}'
                AND pour_id = {id_caro}"
        );
        assert_eq!(
            compter(&app, &recue).await,
            i64::from(arrive),
            "{mise_en_place}"
        );
        // Même date partout : seule l'heure de l'essai les séparerait. Celle
        // d'un ancien nom, expirée, n'est plus dans la liste ; on l'ôte de l'export.
        executer(
            &app,
            "UPDATE message_demandes SET created_at = unixepoch() / 86400 * 86400",
        )
        .await;
        executer(
            &app,
            "DELETE FROM message_demandes WHERE nom = 'ancien.nom'",
        )
        .await;
        let mut vu = vu_par_l_expediteur(&mut bob, nom).await;
        vu.extend([demander(&mut bob, nom).await.body.replace(nom, "NOM")]);
        match &attendu {
            None => attendu = Some((r.body, vu)),
            Some((reponse, lu)) => {
                assert_eq!(&r.body, reponse, "{mise_en_place}");
                assert_eq!(&vu, lu, "{mise_en_place}");
            }
        }
        if !remise.is_empty() {
            executer(&app, &remise).await;
        }
    }

    // Ce qui arrive ensuite ne se voit pas non plus.
    executer(&app, "DELETE FROM message_demandes").await;
    demander(&mut bob, "@caro.test").await;
    let avant = vu_par_l_expediteur(&mut bob, "caro.test").await;
    let mut caro = navigateur(&app, CARO).await;
    let vue = liste(&mut caro).await;
    assert_eq!(vue["unread"], 1);
    let recue = &vue["requests"]["received"][0];
    assert_eq!(recue["username"], "bob.test");
    assert!(!vue.to_string().contains(BOB), "jamais l'adresse");
    let id = recue["id"].as_i64().unwrap();
    assert_eq!(
        repondre_demande(&mut caro, id, false).await["conversation"],
        Value::Null
    );
    assert_eq!(vu_par_l_expediteur(&mut bob, "caro.test").await, avant);
    caro.post(&format!("/bloquer/{id_bob}"), &[]).await;
    assert_eq!(vu_par_l_expediteur(&mut bob, "caro.test").await, avant);
    executer(&app, &format!("DELETE FROM users WHERE id = {id_caro}")).await;
    assert_eq!(vu_par_l_expediteur(&mut bob, "caro.test").await, avant);
}

#[tokio::test]
async fn une_demande_acceptee_ouvre_une_conversation_et_rien_d_autre() {
    let app = sans_espace().await;
    let mut bob = navigateur(&app, BOB).await;
    let mut caro = navigateur(&app, CARO).await;
    demander(&mut bob, "@Caro.Test").await;
    let id = liste(&mut caro).await["requests"]["received"][0]["id"]
        .as_i64()
        .unwrap();
    // Pas à quelqu'un d'autre, ni à l'expéditeur.
    let mut alice = navigateur(&app, ALICE).await;
    for autre in [&mut alice, &mut bob] {
        let r = autre
            .post_json(
                &format!("{API}/requests/{id}/answer"),
                &json!({ "accept": true }),
            )
            .await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
    let c = repondre_demande(&mut caro, id, true).await["conversation"]
        .as_i64()
        .unwrap();
    // Visible des deux côtés avant le premier message, et la demande est finie.
    for client in [&mut bob, &mut caro] {
        let vue = liste(client).await;
        assert_eq!(vue["conversations"][0]["id"], c, "{vue}");
        assert_eq!(vue["requests"]["received"], json!([]));
        assert_eq!(vue["requests"]["sent"], json!([]));
    }
    dire(&mut bob, c, "merci").await;
    assert!(lire(&mut caro, c).await.to_string().contains("merci"));
    // Redemander retrouve la conversation ; un groupe demande toujours un espace.
    let r = demander(&mut bob, "@caro.test").await;
    assert_eq!(corps(&r)["conversation"], c);
    let users = json!([app.user_id(CARO).await]);
    let r = bob
        .post_json(
            &format!("{API}/groups"),
            &json!({ "title": "Duo", "users": users }),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn deux_demandes_croisees_font_une_conversation() {
    let app = sans_espace().await;
    executer(&app, "UPDATE users SET messages_demandes = 1").await;
    let mut bob = navigateur(&app, BOB).await;
    let mut caro = navigateur(&app, CARO).await;
    demander(&mut bob, "@caro.test").await;
    demander(&mut caro, "@bob.test").await;
    let id = liste(&mut caro).await["requests"]["received"][0]["id"]
        .as_i64()
        .unwrap();
    repondre_demande(&mut caro, id, true).await;
    let vue = liste(&mut bob).await;
    assert_eq!(vue["requests"]["received"], json!([]), "{vue}");
    assert_eq!(vue["unread"], 0);
    assert_eq!(compter(&app, "SELECT count(*) FROM conversations").await, 1);
}

/// Ma demande refusée, ou jamais reçue, ne reste pas affichée quand l'autre me
/// demande à son tour et que j'accepte : elle dirait ce qu'elle est devenue.
#[tokio::test]
async fn une_demande_croisee_ne_dit_pas_le_refus() {
    for refusee in [true, false] {
        let app = sans_espace().await;
        executer(&app, "UPDATE users SET messages_demandes = 1").await;
        let mut bob = navigateur(&app, BOB).await;
        let mut caro = navigateur(&app, CARO).await;
        if refusee {
            demander(&mut bob, "@caro.test").await;
            let vue = liste(&mut caro).await;
            let id = vue["requests"]["received"][0]["id"].as_i64().unwrap();
            repondre_demande(&mut caro, id, false).await;
        } else {
            let eteint = "UPDATE users SET messages_demandes = 0 WHERE username = 'caro.test'";
            executer(&app, eteint).await;
            demander(&mut bob, "@caro.test").await;
        }
        let r = demander(&mut caro, "@bob.test").await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        let vue = liste(&mut bob).await;
        assert_eq!(vue["requests"]["sent"].as_array().unwrap().len(), 1);
        let id = vue["requests"]["received"][0]["id"].as_i64().unwrap();
        repondre_demande(&mut bob, id, true).await;
        let vue = liste(&mut bob).await;
        assert_eq!(vue["requests"]["sent"], json!([]), "refusée : {refusee}");
    }
}

#[tokio::test]
async fn les_demandes_ont_des_limites_et_une_fin() {
    let app = sans_espace().await;
    let mut bob = navigateur(&app, BOB).await;
    for mauvais in ["@ca", "caro test", "", "@bob.test"] {
        let r = demander(&mut bob, mauvais).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{mauvais}");
    }
    demander(&mut bob, "@caro.test").await;
    let r = demander(&mut bob, "@caro.test").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("déjà envoyé"), "{}", r.body);
    // Dix par jour, qu'elles arrivent ou non.
    for n in 1..10 {
        let r = demander(&mut bob, &format!("@inconnu{n}")).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    }
    let r = demander(&mut bob, "@inconnu10").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        compter(&app, "SELECT count(*) FROM message_demandes").await,
        10
    );
    // Vingt en attente.
    executer(
        &app,
        "UPDATE message_demandes SET created_at = created_at - 2 * 86400",
    )
    .await;
    for n in 11..21 {
        demander(&mut bob, &format!("@inconnu{n}")).await;
    }
    executer(
        &app,
        "UPDATE message_demandes SET created_at = created_at - 2 * 86400",
    )
    .await;
    let r = demander(&mut bob, "@inconnu21").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("20 demandes"), "{}", r.body);

    // Après 30 jours, elle ne se voit ni ne s'accepte plus ; à 60, effacée.
    let mut caro = navigateur(&app, CARO).await;
    let id = liste(&mut caro).await["requests"]["received"][0]["id"].clone();
    executer(
        &app,
        "UPDATE message_demandes SET created_at = unixepoch() - 31 * 86400",
    )
    .await;
    assert_eq!(liste(&mut caro).await["requests"]["received"], json!([]));
    assert_eq!(liste(&mut bob).await["requests"]["sent"], json!([]));
    let r = caro
        .post_json(
            &format!("{API}/requests/{id}/answer"),
            &json!({ "accept": true }),
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let now = dashu::time::now();
    dashu::messagerie::purger(&app.state.db, now).await.unwrap();
    assert_eq!(
        compter(&app, "SELECT count(*) FROM message_demandes").await,
        20
    );
    dashu::messagerie::purger(&app.state.db, now + 30 * 86_400)
        .await
        .unwrap();
    assert_eq!(
        compter(&app, "SELECT count(*) FROM message_demandes").await,
        0
    );
}

/// Un compte d'école n'envoie ni ne reçoit de demande.
#[tokio::test]
async fn pas_de_demande_avec_une_ecole() {
    let (app, a, _) = deux_ecoles().await;
    dashu::messagerie::regler(&app.state.db, a, true)
        .await
        .unwrap();
    let app = app.avec_messagerie().await;
    executer(
        &app,
        &format!(
            "UPDATE users SET username = 'aline.un', messages_demandes = 1 WHERE email = '{A1}'"
        ),
    )
    .await;
    executer(
        &app,
        &format!("UPDATE users SET username = 'bob.test' WHERE email = '{BOB}'"),
    )
    .await;
    let mut aline = navigateur(&app, A1).await;
    let r = demander(&mut aline, "@bob.test").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert!(liste(&mut aline).await["requests"].is_null());
    let mut bob = navigateur(&app, BOB).await;
    let r = demander(&mut bob, "@aline.un").await;
    assert_eq!(corps(&r)["conversation"], Value::Null);
    let recues = "SELECT count(*) FROM message_demandes WHERE pour_id IS NOT NULL";
    assert_eq!(compter(&app, recues).await, 0);
}

/// Éteint tant qu'on n'a pas dit oui ; la question se pose une fois.
#[tokio::test]
async fn recevoir_des_demandes_se_choisit() {
    let app = sans_reponse(personnels().await, 0).await;
    let mut caro = navigateur(&app, CARO).await;
    let page = caro.get("/messages").await.body;
    assert!(page.contains("Oui, par mon @nom") && page.contains("Non, seulement mes espaces"));
    // Accepter sans répondre : la question revient dans Messages.
    accepter(&mut caro).await;
    let vue = liste(&mut caro).await;
    assert_eq!(vue["requests"]["enabled"], false);
    assert!(vue["requests"]["question"].is_object());
    let reglage = format!("{API}/settings");
    let r = caro
        .json(Method::PUT, &reglage, &json!({ "requests": true }))
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    let vue = liste(&mut caro).await;
    assert_eq!(vue["requests"]["enabled"], true);
    assert!(vue["requests"]["question"].is_null());
    let reglages = corps(&caro.get(&reglage).await);
    assert_eq!(reglages["requests"], true);
    assert_eq!(reglages["read_receipts"], true, "inchangé");
    caro.post("/settings/profil/messages-demandes", &[]).await;
    assert_eq!(liste(&mut caro).await["requests"]["enabled"], false);
    // La réponse donnée sur la page d'accord compte aussi.
    let mut bob = navigateur(&app, BOB).await;
    let form = [("version", VERSION), ("demandes", "oui")];
    bob.post("/messages/accord", &form).await;
    let vue = liste(&mut bob).await;
    assert_eq!(vue["requests"]["enabled"], true);
    assert!(vue["requests"]["question"].is_null());
}

/// Signaler et bloquer depuis la demande, sans l'accepter ; l'inverse, non.
#[tokio::test]
async fn une_demande_se_signale_et_se_bloque() {
    let app = sans_espace().await;
    let mut bob = navigateur(&app, BOB).await;
    let mut caro = navigateur(&app, CARO).await;
    let (id_bob, id_caro) = (app.user_id(BOB).await, app.user_id(CARO).await);
    let profil = format!("/signaler/profil/{id_bob}");
    assert_eq!(caro.get(&profil).await.status, StatusCode::NOT_FOUND);
    demander(&mut bob, "@caro.test").await;
    assert_eq!(caro.get(&profil).await.status, StatusCode::OK);
    caro.post(&profil, &[("motif", "harcelement")]).await;
    assert_eq!(compter(&app, "SELECT count(*) FROM signalements").await, 1);
    let r = bob.get(&format!("/signaler/profil/{id_caro}")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    caro.post(&format!("/bloquer/{id_bob}"), &[]).await;
    let vue = liste(&mut caro).await;
    assert_eq!(vue["requests"]["received"], json!([]));
    assert_eq!(vue["unread"], 0);
}
