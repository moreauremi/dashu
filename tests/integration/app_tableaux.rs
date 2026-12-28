//! Les tableaux dans l'app iPhone (src/appli/tableaux.rs, ios/ARCHITECTURE.md
//! § 3.6) : leur API, sous `/api/app/v1` seulement, et la vue web, dont la
//! session n'ouvre qu'un tableau. L'inventaire des routes (t02), l'accès croisé
//! (t09) et la portée de la session (t10) sont dans `app_connexion`.

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::app_connexion::{executer, telephone, vue_web};
use crate::common::{ALICE, API_TOKEN, BOB, TestApp};
use crate::tableaux::{attendre, attendre_la_fin, canal, enregistrer, envoyer, objet, refus};

async fn appeler(
    app: &TestApp,
    acces: &str,
    methode: Method,
    chemin: &str,
    corps: Option<Value>,
) -> (StatusCode, Value) {
    app.api(methode, &format!("/api/app/v1{chemin}"), corps, Some(acces))
        .await
}

/// Un téléphone, module allumé.
async fn allume(app: &TestApp, email: &str) -> String {
    let (acces, _) = telephone(app, email).await;
    regler(app, &acces, true).await;
    acces
}

async fn regler(app: &TestApp, acces: &str, allumer: bool) {
    let corps = json!({ "enabled": allumer });
    let (statut, recu) = appeler(
        app,
        acces,
        Method::PUT,
        "/settings/modules/tableaux",
        Some(corps),
    )
    .await;
    assert_eq!(statut, StatusCode::OK, "{recu}");
}

async fn creer(app: &TestApp, acces: &str, titre: &str) -> i64 {
    let corps = json!({ "title": titre, "space": "ecole" });
    let (statut, recu) = appeler(app, acces, Method::POST, "/tableaux", Some(corps)).await;
    assert_eq!(statut, StatusCode::CREATED, "{recu}");
    recu["id"].as_i64().unwrap()
}

#[tokio::test]
async fn lister_creer_renommer_jeter_et_reprendre() {
    let app = TestApp::new().await;
    let acces = allume(&app, ALICE).await;
    let corps = json!({ "space": "ecole" });
    let (statut, neuf) = appeler(&app, &acces, Method::POST, "/tableaux", Some(corps)).await;
    assert_eq!(statut, StatusCode::CREATED);
    assert_eq!(neuf["title"], "Sans titre");
    assert_eq!(neuf["space"], "ecole");
    let id = neuf["id"].as_i64().unwrap();
    let un = format!("/tableaux/{id}");

    let corps = json!({ "title": " VLAN\n10 " });
    let (_, renomme) = appeler(&app, &acces, Method::PATCH, &un, Some(corps)).await;
    assert_eq!(renomme["title"], "VLAN 10");
    let (_, liste) = appeler(&app, &acces, Method::GET, "/tableaux", None).await;
    assert_eq!(liste, json!([renomme]));
    let (_, ailleurs) = appeler(&app, &acces, Method::GET, "/tableaux?space=perso", None).await;
    assert_eq!(ailleurs, json!([]));
    let (statut, _) = appeler(&app, &acces, Method::GET, "/tableaux?space=zzz", None).await;
    assert_eq!(statut, StatusCode::BAD_REQUEST);

    let (statut, _) = appeler(&app, &acces, Method::DELETE, &un, None).await;
    assert_eq!(statut, StatusCode::NO_CONTENT);
    let (_, corbeille) = appeler(&app, &acces, Method::GET, "/trash", None).await;
    assert_eq!(corbeille[0]["kind"], "tableau");
    assert_eq!(corbeille[0]["name"], "VLAN 10");
    let reprendre = format!("/trash/tableau/{id}/restore");
    // L'API d'un jeton personnel n'en voit rien, corbeille comprise.
    let api = async |methode: Method, chemin: &str| {
        app.api(methode, &format!("/api/v1{chemin}"), None, Some(API_TOKEN))
            .await
    };
    assert_eq!(api(Method::GET, "/trash").await.1, json!([]));
    assert_eq!(
        api(Method::POST, &reprendre).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(api(Method::GET, "/tableaux").await.0, StatusCode::NOT_FOUND);

    let (statut, repris) = appeler(&app, &acces, Method::POST, &reprendre, None).await;
    assert_eq!(statut, StatusCode::OK, "{repris}");
    assert_eq!(repris["restored"], "VLAN 10");
    let (_, liste) = appeler(&app, &acces, Method::GET, "/tableaux", None).await;
    assert_eq!(liste[0]["id"], id);

    // Éteint : tout répond 404, la corbeille n'en montre plus.
    regler(&app, &acces, false).await;
    for (methode, chemin) in [
        (Method::GET, "/tableaux".to_string()),
        (Method::PATCH, un.clone()),
        (Method::DELETE, un.clone()),
        (Method::POST, format!("{un}/editeur")),
    ] {
        let corps = Some(json!({ "title": "x" }));
        let (statut, _) = appeler(&app, &acces, methode, &chemin, corps).await;
        assert_eq!(statut, StatusCode::NOT_FOUND, "{chemin}");
    }
}

#[tokio::test]
async fn la_vue_web_dessine_et_suit_le_titre() {
    let app = TestApp::new().await;
    let acces = allume(&app, ALICE).await;
    let id = creer(&app, &acces, "Plan").await;
    let mut vue = vue_web(&app, &acces, "tableaux", id).await;
    let page = vue.get(&format!("/app/tableaux/{id}")).await;
    assert_eq!(page.header("cache-control"), "no-store");
    let csp = page.header("content-security-policy");
    assert!(csp.contains("default-src 'none'") && !csp.contains("https:"));
    // Ni titre, ni jeton, ni barre dans la page.
    assert!(page.body.contains("data-pont") && !page.body.contains("Plan"));
    assert!(!page.body.contains("csrf") && !page.body.contains("data-lecture-seule"));

    let addr = app.serve().await;
    let (mut ws, accueil) = canal(addr, &vue, id).await;
    assert_eq!(accueil["titre"], "Plan");
    enregistrer(&mut ws, 1, vec![objet("1", 1, 1)]).await;
    let corps = Some(json!({ "title": "Autre" }));
    appeler(
        &app,
        &acces,
        Method::PATCH,
        &format!("/tableaux/{id}"),
        corps,
    )
    .await;
    assert_eq!(attendre(&mut ws, "titre").await["titre"], "Autre");
}

#[tokio::test]
async fn chaque_retrait_ferme_la_vue_web() {
    let app = TestApp::new().await;
    let alice = allume(&app, ALICE).await;
    app.share_space(ALICE, "ecole", BOB).await;
    let id = creer(&app, &alice, "Plan").await;
    let addr = app.serve().await;
    let id_bob = app.user_id(BOB).await;
    // Ce qui est retiré à Bob, ce que répond ensuite sa page, et comment le lui
    // rendre avant l'essai suivant.
    let module = format!("DELETE FROM tool_grants WHERE user_id = {id_bob} AND tool = 'tableaux'");
    let espace = format!("DELETE FROM space_members WHERE user_id = {id_bob}");
    let essais = [
        (module.as_str(), StatusCode::NOT_FOUND),
        (espace.as_str(), StatusCode::NOT_FOUND),
        ("DELETE FROM app_autorisations", StatusCode::UNAUTHORIZED),
        (
            "UPDATE users SET suspended_at = 1 WHERE email = 'bob@example.test'",
            StatusCode::UNAUTHORIZED,
        ),
    ];
    for (retrait, attendu) in essais {
        let acces = allume(&app, BOB).await;
        executer(
            &app,
            &format!("DELETE FROM space_members WHERE user_id = {id_bob}"),
        )
        .await;
        app.share_space(ALICE, "ecole", BOB).await;
        let mut vue = vue_web(&app, &acces, "tableaux", id).await;
        let (mut ws, _) = canal(addr, &vue, id).await;
        enregistrer(&mut ws, 1, vec![objet("1", 1, 1)]).await;

        executer(&app, retrait).await;
        envoyer(&mut ws, 2, vec![objet("2", 1, 1)]).await;
        attendre_la_fin(&mut ws).await;
        assert!(refus(addr, &vue, id).await.is_some(), "{retrait}");
        let page = vue.get(&format!("/app/tableaux/{id}")).await;
        assert_eq!(page.status, attendu, "{retrait}");
    }
    let contenu = dashu::tableaux::fichier(&app.state.db, id).await.unwrap();
    let fichier: Value = serde_json::from_str(&contenu).unwrap();
    assert_eq!(fichier["elements"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn en_lecture_seule_le_tableau_se_lit() {
    let app = TestApp::new().await.avec_paiement().await;
    let acces = allume(&app, ALICE).await;
    let id = creer(&app, &acces, "Plan").await;
    executer(&app, "UPDATE users SET essai_jusqu_au = 1").await;
    for (methode, chemin) in [
        (Method::POST, "/tableaux".to_string()),
        (Method::PATCH, format!("/tableaux/{id}")),
        (Method::DELETE, format!("/tableaux/{id}")),
    ] {
        let corps = Some(json!({ "title": "x", "space": "ecole" }));
        let (statut, _) = appeler(&app, &acces, methode, &chemin, corps).await;
        assert_eq!(statut, StatusCode::FORBIDDEN, "{chemin}");
    }
    let mut vue = vue_web(&app, &acces, "tableaux", id).await;
    let page = vue.get(&format!("/app/tableaux/{id}")).await;
    assert!(page.body.contains("data-lecture-seule"));
    let r = vue.get(&format!("/tableaux/{id}/export")).await;
    assert_eq!(r.status, StatusCode::OK);
    let addr = app.serve().await;
    assert_eq!(refus(addr, &vue, id).await, Some(StatusCode::FORBIDDEN));
}
