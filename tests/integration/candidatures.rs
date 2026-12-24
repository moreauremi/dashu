//! Candidatures (SPEC, « Candidatures ») : un module que chaque compte allume
//! lui-même (Réglages › Modules), éteint au départ ; personnel (jamais lisible
//! par un autre compte, ni par l'école, ni par un espace partagé) ; ses données
//! restent quand on l'éteint, sortent avec l'export et partent avec le compte.
//!
//! Dépôt public : noms d'entreprises et de personnes fictifs.

use crate::common::{ALICE, BOB, Client, PASSWORD, TestApp, between, token};
use crate::mcp::rpc;
use axum::http::{Method, StatusCode};
use chrono::Duration;
use dashu::organisations::{self, Refusees};
use serde_json::{Value, json};

const ORGANISME: &str = "Acme-Alice";
const CONTACT: &str = "Jean-Recruteur";

/// Les adresses du module, avec une candidature d'identifiant `id`.
fn adresses(id: i64) -> Vec<String> {
    vec![
        "/candidatures".into(),
        format!("/candidatures/{id}"),
        "/api/v1/candidatures".into(),
        format!("/api/v1/candidatures/{id}"),
    ]
}

fn ecritures(id: i64) -> Vec<String> {
    [
        "",
        "/etape",
        "/supprimer",
        "/relance",
        "/entretien",
        "/fichiers",
        "/fichiers/1/retirer",
    ]
    .iter()
    .map(|fin| format!("/candidatures/{id}{fin}"))
    .collect()
}

async fn allumer(client: &mut Client) {
    let r = client
        .post("/settings/modules/candidatures", &[("actif", "1")])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
}

async fn eteindre(client: &mut Client) {
    let r = client.post("/settings/modules/candidatures", &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
}

/// Ajoute une candidature par le site et rend son identifiant.
async fn ajouter(client: &mut Client, organisme: &str) -> i64 {
    let r = client
        .post(
            "/candidatures",
            &[("organisme", organisme), ("poste", "Alternance")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    r.location()
        .rsplit('/')
        .next()
        .and_then(|id| id.parse().ok())
        .expect("la fiche de la candidature")
}

fn aujourdhui() -> chrono::NaiveDate {
    dashu::time::paris_date(dashu::time::now())
}

fn il_y_a(jours: i64) -> String {
    (aujourdhui() - Duration::days(jours))
        .format("%Y-%m-%d")
        .to_string()
}

async fn etape_de(app: &TestApp, id: i64) -> String {
    sqlx::query_scalar("SELECT etape FROM cand_candidatures WHERE id = ?")
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn lignes(app: &TestApp, email: &str) -> i64 {
    let user = app.user_id(email).await;
    sqlx::query_scalar("SELECT count(*) FROM cand_candidatures WHERE user_id = ?")
        .bind(user)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Une fiche complète, avec un contact (donnée d'un tiers).
async fn remplir(client: &mut Client, id: i64, etape: &str, envoye: &str) {
    let r = client
        .post(
            &format!("/candidatures/{id}"),
            &[
                ("organisme", ORGANISME),
                ("poste", "Alternance développeur"),
                ("lien", "https://exemple.test/offre/12"),
                ("etape", etape),
                ("envoye_le", envoye),
                ("entretien_le", ""),
                ("entretien_a", ""),
                ("reponse_le", ""),
                ("contact_nom", CONTACT),
                ("contact_email", "rh@exemple.test"),
                ("note", "=SOMME(1;1)"),
            ],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
}

#[tokio::test]
async fn un_compte_qui_n_a_pas_active_le_module_recoit_404_partout() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let id = ajouter(&mut alice, ORGANISME).await;

    let mut bob = app.logged_in(BOB).await;
    let inexistante = bob.get("/nulle-part").await;
    for adresse in adresses(id).iter().filter(|a| !a.starts_with("/api")) {
        let r = bob.get(adresse).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{adresse}");
        assert_eq!(r.body, inexistante.body, "{adresse}");
    }
    for adresse in ecritures(id) {
        let r = bob
            .post(&adresse, &[("organisme", "x"), ("status", "reponse")])
            .await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{adresse}");
        assert_eq!(r.body, inexistante.body, "{adresse}");
    }
    // L'API aussi : 404 en JSON, et le connecteur Claude ne connaît rien du module.
    let jeton = token(&app, BOB, "essai").await;
    for adresse in adresses(id).iter().filter(|a| a.starts_with("/api")) {
        let (status, _) = app.api(Method::GET, adresse, None, Some(&jeton)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{adresse}");
    }
    let (_, liste) = rpc(&app, Some(&jeton), "tools/list", json!({})).await;
    assert!(!liste.to_string().to_lowercase().contains("candidature"));
    assert_eq!(lignes(&app, BOB).await, 0);

    // Ni dans Plus ; dans Réglages › Modules, l'interrupteur est décoché.
    assert!(!bob.get("/plus").await.body.contains("/candidatures"));
    let page = bob.get("/settings/modules").await;
    let form = between(
        &page.body,
        r#"action="/settings/modules/candidatures""#,
        "</form>",
    )
    .unwrap();
    assert!(!form.contains(" checked"), "{form}");
}

#[tokio::test]
async fn allumer_puis_eteindre_garde_les_donnees() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let id = ajouter(&mut alice, ORGANISME).await;
    assert!(alice.get("/plus").await.body.contains("/candidatures"));
    assert!(alice.get("/candidatures").await.body.contains(ORGANISME));

    eteindre(&mut alice).await;
    assert_eq!(
        alice.get("/candidatures").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(lignes(&app, ALICE).await, 1);
    allumer(&mut alice).await;
    assert!(
        alice
            .get(&format!("/candidatures/{id}"))
            .await
            .body
            .contains(ORGANISME)
    );
}

#[tokio::test]
async fn le_tableau_a_quatre_colonnes_et_deplace_les_cartes() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let id = ajouter(&mut alice, ORGANISME).await;

    let page = alice.get("/candidatures").await;
    assert_eq!(page.status, StatusCode::OK);
    for colonne in ["a_envoyer", "envoyee", "entretien", "reponse"] {
        assert!(
            page.body.contains(&format!("data-status=\"{colonne}\"")),
            "{colonne}"
        );
    }
    // Le composant des Tâches : mêmes classes, même script, adresse et message du module.
    assert!(page.body.contains("class=\"board board-4\""));
    assert!(
        page.body
            .contains("data-deplacer=\"/candidatures/{id}/etape\"")
    );
    assert!(page.body.contains("/static/js/tasks."));

    // Le glisser (tasks.js) et le menu envoient `status`.
    let r = alice
        .post(
            &format!("/candidatures/{id}/etape"),
            &[("status", "envoyee")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert_eq!(etape_de(&app, id).await, "envoyee");
    // L'envoi prend la date du jour ; la réponse aussi.
    let (envoye,): (Option<String>,) =
        sqlx::query_as("SELECT envoye_le FROM cand_candidatures WHERE id = ?")
            .bind(id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(envoye, Some(il_y_a(0)));
    alice
        .post(
            &format!("/candidatures/{id}/etape"),
            &[("status", "reponse")],
        )
        .await;
    assert_eq!(etape_de(&app, id).await, "reponse");
    // Une étape inconnue est refusée, la carte ne bouge pas.
    let r = alice
        .post(
            &format!("/candidatures/{id}/etape"),
            &[("status", "perdue")],
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(etape_de(&app, id).await, "reponse");
}

#[tokio::test]
async fn une_candidature_sans_reponse_depuis_dix_jours_remonte_et_la_relance_cree_la_tache() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let dix = ajouter(&mut alice, "Dix-Jours").await;
    let neuf = ajouter(&mut alice, "Neuf-Jours").await;
    let entretien = ajouter(&mut alice, "Deja-Entretien").await;
    for (id, nom, etape, jours) in [
        (dix, "Dix-Jours", "envoyee", 10),
        (neuf, "Neuf-Jours", "envoyee", 9),
        (entretien, "Deja-Entretien", "entretien", 30),
    ] {
        let r = alice
            .post(
                &format!("/candidatures/{id}"),
                &[
                    ("organisme", nom),
                    ("etape", etape),
                    ("envoye_le", &il_y_a(jours)),
                ],
            )
            .await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    }
    let page = alice.get("/candidatures").await;
    let relances = between(&page.body, "cand-relances-t", "</section>").expect("section");
    assert!(relances.contains("Dix-Jours") && relances.contains("Sans réponse depuis 10 jours"));
    assert!(!relances.contains("Neuf-Jours") && !relances.contains("Deja-Entretien"));

    // Le bouton crée la tâche dans l'espace choisi, pour aujourd'hui…
    let perso = app.space_id(ALICE, "perso").await;
    let r = alice
        .post(
            &format!("/candidatures/{dix}/relance"),
            &[("space_id", &perso.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let (titre, jour, espace): (String, String, i64) =
        sqlx::query_as("SELECT title, due_date, space_id FROM tasks WHERE title LIKE 'Relancer%'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(
        (titre.as_str(), jour, espace),
        ("Relancer Dix-Jours", il_y_a(0), perso)
    );
    // … et la candidature quitte la liste pour dix jours (une seule tâche par relance).
    let page = alice.get("/candidatures").await;
    assert!(!page.body.contains("cand-relances-t"));
    // Un espace qui n'est pas au compte est refusé.
    app.logged_in(BOB).await;
    let autre = app.space_id(BOB, "perso").await;
    let r = alice
        .post(
            &format!("/candidatures/{neuf}/relance"),
            &[("space_id", &autre.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let taches: i64 = sqlx::query_scalar("SELECT count(*) FROM tasks")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(taches, 1);
}

#[tokio::test]
async fn l_entretien_cree_l_evenement_de_l_agenda() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let id = ajouter(&mut alice, ORGANISME).await;
    let perso = app.space_id(ALICE, "perso").await.to_string();
    // Sans jour d'entretien : refusé, rien n'est créé.
    let r = alice
        .post(
            &format!("/candidatures/{id}/entretien"),
            &[("space_id", &perso)],
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    alice
        .post(
            &format!("/candidatures/{id}"),
            &[
                ("organisme", ORGANISME),
                ("etape", "entretien"),
                ("entretien_le", "2027-01-12"),
                ("entretien_a", "14:30"),
            ],
        )
        .await;
    let r = alice
        .post(
            &format!("/candidatures/{id}/entretien"),
            &[("space_id", &perso)],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let (titre, debut, fin, journee): (String, i64, i64, bool) =
        sqlx::query_as("SELECT title, starts_at, ends_at, all_day FROM events")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(titre, format!("Entretien : {ORGANISME}"));
    assert_eq!((fin - debut, journee), (3600, false));
}

#[tokio::test]
async fn les_regles_de_saisie() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let id = ajouter(&mut alice, ORGANISME).await;
    let essai = |champ: &'static str, valeur: String| {
        vec![("organisme", ORGANISME.to_string()), (champ, valeur)]
    };
    for (champ, valeur) in [
        ("lien", "javascript:alert(1)".to_string()),
        ("lien", "https://a b.test".to_string()),
        ("contact_email", "pas-une-adresse".to_string()),
        ("envoye_le", "15/12/2026".to_string()),
        ("entretien_a", "14:30".to_string()), // une heure sans jour
        ("poste", "p".repeat(121)),
        ("note", "n".repeat(2001)),
        ("etape", "perdue".to_string()),
    ] {
        let form = essai(champ, valeur.clone());
        let form: Vec<(&str, &str)> = form.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let r = alice.post(&format!("/candidatures/{id}"), &form).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{champ} = {valeur}");
    }
    // Rien n'a changé, et l'organisme reste obligatoire.
    assert_eq!(lignes(&app, ALICE).await, 1);
    let r = alice.post("/candidatures", &[("organisme", "  ")]).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    // Un lien est affiché avec rel="noopener noreferrer".
    remplir(&mut alice, id, "envoyee", &il_y_a(2)).await;
    let fiche = alice.get(&format!("/candidatures/{id}")).await;
    assert!(fiche.body.contains("rel=\"noopener noreferrer\""));
    // Le texte du contact est échappé.
    alice
        .post(
            &format!("/candidatures/{id}"),
            &[("organisme", "<script>x</script>")],
        )
        .await;
    let fiche = alice.get(&format!("/candidatures/{id}")).await;
    assert!(!fiche.body.contains("<script>x</script>"));
}

#[tokio::test]
async fn bob_ne_voit_ni_ne_touche_rien_d_alice() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    allumer(&mut bob).await;
    let id = ajouter(&mut alice, ORGANISME).await;
    remplir(&mut alice, id, "envoyee", &il_y_a(12)).await;
    let id_bob = ajouter(&mut bob, "Acme-Bob").await;

    // Accès croisé : 404 sur la fiche et sur chaque écriture, rien ne change.
    assert_eq!(
        bob.get(&format!("/candidatures/{id}")).await.status,
        StatusCode::NOT_FOUND
    );
    let perso_bob = app.space_id(BOB, "perso").await.to_string();
    for adresse in ecritures(id) {
        let r = bob
            .post(
                &adresse,
                &[
                    ("organisme", "piraté"),
                    ("status", "reponse"),
                    ("space_id", &perso_bob),
                    ("file_id", "1"),
                ],
            )
            .await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{adresse}");
    }
    assert_eq!(etape_de(&app, id).await, "envoyee");
    let (organisme,): (String,) =
        sqlx::query_as("SELECT organisme FROM cand_candidatures WHERE id = ?")
            .bind(id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(organisme, ORGANISME);

    // Ses pages ne montrent que les siennes ; jamais le contact d'Alice.
    let tableau = bob.get("/candidatures").await.body;
    assert!(
        tableau.contains("Acme-Bob") && !tableau.contains(ORGANISME) && !tableau.contains(CONTACT)
    );
    let export = bob.get("/settings/donnees/export.zip").await;
    if let Some(entries) = crate::export::read_zip(&export.bytes) {
        assert!(!String::from_utf8_lossy(&entries["candidatures.csv"]).contains(CONTACT));
    }

    // L'API : seulement les siennes.
    let jeton = token(&app, BOB, "essai").await;
    let (status, liste) = app
        .api(Method::GET, "/api/v1/candidatures", None, Some(&jeton))
        .await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<i64> = liste
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, vec![id_bob]);
    for (methode, corps) in [
        (Method::GET, None),
        (Method::PATCH, Some(json!({ "stage": "answered" }))),
        (Method::DELETE, None),
    ] {
        let (status, _) = app
            .api(
                methode.clone(),
                &format!("/api/v1/candidatures/{id}"),
                corps,
                Some(&jeton),
            )
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{methode}");
    }
    assert_eq!(lignes(&app, ALICE).await, 1);
}

#[tokio::test]
async fn un_espace_partage_ne_voit_jamais_une_candidature() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    allumer(&mut bob).await;
    let id = ajouter(&mut alice, ORGANISME).await;
    remplir(&mut alice, id, "envoyee", &il_y_a(12)).await;
    let slug_bob = app.share_space(ALICE, "ecole", BOB).await;

    // Bob est membre de l'espace d'Alice : pages, agenda, tâches, export.
    for adresse in [
        "/candidatures".to_string(),
        format!("/e/{slug_bob}/tasks"),
        format!("/e/{slug_bob}/calendar"),
        "/".to_string(),
    ] {
        let r = bob.get(&adresse).await;
        assert!(
            !r.body.contains(ORGANISME) && !r.body.contains(CONTACT),
            "{adresse}"
        );
    }
    // Ce que l'utilisateur sort lui-même vers un espace, lui, est dit sur l'écran.
    let fiche = alice.get(&format!("/candidatures/{id}")).await.body;
    assert!(fiche.contains("est visible des membres de l'espace choisi"));
    let tableau = alice.get("/candidatures").await.body;
    assert!(tableau.contains("ses membres la voient"));
    // La tâche créée dans l'espace partagé porte le titre, mais ni le contact ni la note.
    let ecole = app.space_id(ALICE, "ecole").await.to_string();
    alice
        .post(
            &format!("/candidatures/{id}/relance"),
            &[("space_id", &ecole)],
        )
        .await;
    let taches = bob.get(&format!("/e/{slug_bob}/tasks")).await.body;
    assert!(taches.contains(&format!("Relancer {ORGANISME}")));
    assert!(!taches.contains(CONTACT) && !taches.contains("SOMME"));
}

#[tokio::test]
async fn les_fichiers_joints_sont_des_liens_vers_ses_fichiers() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    alice.upload("cv-alice.pdf", b"%PDF-1.4 cv").await;
    bob.upload("cv-bob.pdf", b"%PDF-1.4 bob").await;
    let fichier = |nom: &'static str| {
        let db = app.state.db.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT id FROM files WHERE name = ?")
                .bind(nom)
                .fetch_one(&db)
                .await
                .unwrap()
        }
    };
    let (cv, cv_bob) = (fichier("cv-alice.pdf").await, fichier("cv-bob.pdf").await);
    let id = ajouter(&mut alice, ORGANISME).await;
    assert!(
        alice
            .get(&format!("/candidatures/{id}"))
            .await
            .body
            .contains("cv-alice.pdf")
    );

    let r = alice
        .post(
            &format!("/candidatures/{id}/fichiers"),
            &[("file_id", &cv.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let fiche = alice.get(&format!("/candidatures/{id}")).await.body;
    assert!(
        between(&fiche, "cand-fichiers-t", "</section>")
            .unwrap()
            .contains(&format!("/files/{cv}"))
    );
    // Le fichier d'un autre compte n'est pas joignable (404, rien n'est écrit).
    let r = alice
        .post(
            &format!("/candidatures/{id}/fichiers"),
            &[("file_id", &cv_bob.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let liens: i64 = sqlx::query_scalar("SELECT count(*) FROM cand_fichiers")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(liens, 1);
    // Retirer le lien garde le fichier ; effacer la candidature aussi.
    alice
        .post(&format!("/candidatures/{id}/fichiers/{cv}/retirer"), &[])
        .await;
    let restants: i64 = sqlx::query_scalar("SELECT count(*) FROM files WHERE id = ?")
        .bind(cv)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(restants, 1);
    alice
        .post(
            &format!("/candidatures/{id}/fichiers"),
            &[("file_id", &cv.to_string())],
        )
        .await;
    alice
        .post(&format!("/candidatures/{id}/supprimer"), &[])
        .await;
    let liens: i64 = sqlx::query_scalar("SELECT count(*) FROM cand_fichiers")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(liens, 0);
    // Cinq fichiers au plus par candidature.
    let id = ajouter(&mut alice, "Cinq-Fichiers").await;
    for n in 0..6 {
        let nom = format!("piece-{n}.pdf");
        alice.upload(&nom, b"%PDF-1.4 x").await;
        let fid: i64 = sqlx::query_scalar("SELECT id FROM files WHERE name = ?")
            .bind(&nom)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
        let r = alice
            .post(
                &format!("/candidatures/{id}/fichiers"),
                &[("file_id", &fid.to_string())],
            )
            .await;
        assert_eq!(
            r.status,
            if n < 5 {
                StatusCode::SEE_OTHER
            } else {
                StatusCode::BAD_REQUEST
            },
            "{n}"
        );
    }
}

#[tokio::test]
async fn un_fichier_de_temporaire_ne_se_joint_que_par_son_auteur() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    allumer(&mut bob).await;
    app.share_space(ALICE, "ecole", BOB).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    // Bob dépose dans l'onglet Outils, depuis l'espace partagé.
    let envoi = bob
        .post(
            &format!("/files/uploads?name=brouillon-bob.pdf&size=4&tools=1&space={ecole}"),
            &[],
        )
        .await;
    assert_eq!(envoi.status, StatusCode::CREATED, "{}", envoi.body);
    let recu = bob.put_chunk(&envoi.body, 0, b"%PDF", true).await;
    assert_eq!(recu.status, StatusCode::CREATED, "{}", recu.body);
    let (fichier, espace): (i64, i64) =
        sqlx::query_as("SELECT id, space_id FROM files WHERE name = 'brouillon-bob.pdf'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(espace, ecole);

    let chez_alice = ajouter(&mut alice, ORGANISME).await;
    let page = alice.get(&format!("/candidatures/{chez_alice}")).await;
    assert!(!page.body.contains("brouillon-bob.pdf"));
    let fichier = fichier.to_string();
    let joint = [("file_id", fichier.as_str())];
    let r = alice
        .post(&format!("/candidatures/{chez_alice}/fichiers"), &joint)
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    let chez_bob = ajouter(&mut bob, "Chez-Bob").await;
    let page = bob.get(&format!("/candidatures/{chez_bob}")).await;
    assert!(page.body.contains("brouillon-bob.pdf"));
    let r = bob
        .post(&format!("/candidatures/{chez_bob}/fichiers"), &joint)
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
}

#[tokio::test]
async fn l_api_cree_lit_modifie_et_efface() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let jeton = token(&app, ALICE, "app").await;
    let api = |methode: Method, chemin: String, corps: Option<Value>| {
        let (app, jeton) = (&app, jeton.clone());
        async move { app.api(methode, &chemin, corps, Some(&jeton)).await }
    };

    let (status, cree) = api(
        Method::POST,
        "/api/v1/candidatures".into(),
        Some(json!({ "organization": "Acme", "stage": "sent", "sent_on": il_y_a(11) })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{cree}");
    assert_eq!(
        (cree["stage"].as_str(), cree["needs_follow_up"].as_bool()),
        (Some("sent"), Some(true))
    );
    assert_eq!(cree["days_without_answer"], 11);
    assert_eq!(cree["organization"], "Acme");
    // Clés et étapes en anglais : plus rien de français dans la réponse.
    for ancienne in ["organisme", "etape", "a_relancer", "envoye_le"] {
        assert!(cree.get(ancienne).is_none(), "{ancienne}");
    }
    let id = cree["id"].as_i64().unwrap();

    // Un changement partiel : l'étape suit le glisser de l'app, la date vient d'elle.
    let (status, moins) = api(
        Method::PATCH,
        format!("/api/v1/candidatures/{id}"),
        Some(json!({ "stage": "answered", "note": "refus poli" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{moins}");
    assert_eq!(
        (
            moins["stage"].as_str(),
            moins["note"].as_str(),
            moins["needs_follow_up"].as_bool()
        ),
        (Some("answered"), Some("refus poli"), Some(false))
    );
    assert_eq!(moins["answered_on"], il_y_a(0));
    assert_eq!(moins["organization"], "Acme");

    // Les refus sont du JSON en français, avec le même contrôle que le site.
    for corps in [
        json!({ "organization": "" }),
        json!({ "link": "javascript:x" }),
        json!({ "stage": "perdue" }),
        // Les anciens noms français ne sont plus des étapes.
        json!({ "stage": "envoyee" }),
    ] {
        let (status, erreur) = api(
            Method::PATCH,
            format!("/api/v1/candidatures/{id}"),
            Some(corps),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(erreur["error"].is_string());
    }
    let (status, _) = app
        .api(Method::GET, "/api/v1/candidatures", None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = api(Method::DELETE, format!("/api/v1/candidatures/{id}"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, liste) = api(Method::GET, "/api/v1/candidatures".into(), None).await;
    assert_eq!((status, liste), (StatusCode::OK, json!([])));
}

#[tokio::test]
async fn un_compte_d_ecole_a_le_module_et_l_ecole_n_en_voit_pas_le_contenu() {
    let app = TestApp::with_emails(&[
        "direction@ecole-a.test",
        "eleve1@ecole-a.test",
        "eleve2@ecole-a.test",
    ])
    .await;
    let org = organisations::creer(
        &app.state.db,
        "École A",
        "ecole-a.test",
        "direction@ecole-a.test",
        &Refusees::default(),
    )
    .await
    .unwrap();
    for email in ["eleve1@ecole-a.test", "eleve2@ecole-a.test"] {
        app.add_user(email).await;
        sqlx::query("UPDATE users SET organisation_id = ? WHERE email = ?")
            .bind(org)
            .bind(email)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    dashu::auth::set_password(&app.state.db, "direction@ecole-a.test", PASSWORD.into())
        .await
        .unwrap();
    let mut eleve = app.logged_in("eleve1@ecole-a.test").await;
    let mut autre = app.logged_in("eleve2@ecole-a.test").await;
    let mut direction = app.logged_in("direction@ecole-a.test").await;
    allumer(&mut eleve).await;
    allumer(&mut autre).await;
    let id = ajouter(&mut eleve, ORGANISME).await;
    remplir(&mut eleve, id, "entretien", &il_y_a(3)).await;
    assert!(
        eleve
            .get(&format!("/candidatures/{id}"))
            .await
            .body
            .contains(CONTACT)
    );

    // Ni l'autre élève, ni la direction, ni les pages de l'école ne voient la candidature.
    assert_eq!(
        autre.get(&format!("/candidatures/{id}")).await.status,
        StatusCode::NOT_FOUND
    );
    for adresse in [
        "/candidatures",
        "/ecole",
        "/mon-ecole",
        "/mon-ecole/liste",
        "/",
    ] {
        for client in [&mut direction, &mut autre] {
            let r = client.get(adresse).await;
            assert!(
                !r.body.contains(ORGANISME) && !r.body.contains(CONTACT),
                "{adresse}"
            );
        }
    }
    assert!(
        organisations::croisements(&app.state.db)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn l_export_du_compte_contient_les_candidatures_meme_eteintes() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    allumer(&mut bob).await;
    let id = ajouter(&mut alice, ORGANISME).await;
    remplir(&mut alice, id, "envoyee", &il_y_a(5)).await;
    ajouter(&mut bob, "Acme-Bob").await;
    eteindre(&mut alice).await;

    let zip = alice.get("/settings/donnees/export.zip").await;
    assert_eq!(zip.status, StatusCode::OK);
    let Some(entries) = crate::export::read_zip(&zip.bytes) else {
        eprintln!("python3 absent : archive non vérifiée");
        return;
    };
    let csv = String::from_utf8(entries["candidatures.csv"].clone()).unwrap();
    assert!(
        csv.starts_with("\u{feff}organisme;poste;lien;étape;"),
        "{csv}"
    );
    // Le contact saisi par le compte sort avec lui ; une formule de tableur est neutralisée ; rien de Bob.
    assert!(
        csv.contains(ORGANISME) && csv.contains(CONTACT) && csv.contains("rh@exemple.test"),
        "{csv}"
    );
    assert!(
        csv.contains("'=SOMME(1;1)") && !csv.contains("Acme-Bob"),
        "{csv}"
    );
    let lisez_moi = String::from_utf8(entries["LISEZMOI.txt"].clone()).unwrap();
    assert!(lisez_moi.contains("candidatures.csv"));

    // Sans ligne, pas de fichier.
    let vide = TestApp::new().await;
    let mut seule = vide.logged_in(ALICE).await;
    let zip = seule.get("/settings/donnees/export.zip").await;
    if let Some(entries) = crate::export::read_zip(&zip.bytes) {
        assert!(!entries.contains_key("candidatures.csv"));
    }
}

#[tokio::test]
async fn supprimer_le_compte_efface_les_candidatures_et_le_contact() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    allumer(&mut bob).await;
    ajouter(&mut alice, ORGANISME).await;
    let id_bob = ajouter(&mut bob, "Acme-Bob").await;
    remplir(&mut bob, id_bob, "envoyee", &il_y_a(1)).await;
    bob.upload("cv-bob.pdf", b"%PDF-1.4 bob").await;
    let fid: i64 = sqlx::query_scalar("SELECT id FROM files WHERE name = 'cv-bob.pdf'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    bob.post(
        &format!("/candidatures/{id_bob}/fichiers"),
        &[("file_id", &fid.to_string())],
    )
    .await;
    assert_eq!((lignes(&app, ALICE).await, lignes(&app, BOB).await), (1, 1));

    // Alice est l'administratrice (elle ne se supprime pas) : c'est Bob qui part.
    let done = bob
        .post("/settings/donnees/supprimer", &[("password", PASSWORD)])
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    let restant: i64 = sqlx::query_scalar("SELECT count(*) FROM cand_candidatures")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(restant, 1, "seule la ligne d'Alice reste");
    let contacts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM cand_candidatures WHERE contact_nom <> '' OR contact_email <> ''",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(contacts, 0, "le contact d'un tiers part avec le compte");
    let liens: i64 = sqlx::query_scalar("SELECT count(*) FROM cand_fichiers")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(liens, 0);
}
