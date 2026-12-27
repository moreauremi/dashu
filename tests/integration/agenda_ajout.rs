//! Ajouter son emploi du temps (`src/calendar/ajout.rs`) : le lien collé, la
//! réponse, et chaque refus. Le site n'accepte que des adresses publiques : ce
//! qui demande un vrai flux passe par `ajout::ajouter`, sur un serveur local.

use crate::common::{ALICE, BOB, Client, PASSWORD, TestApp, captured_logs, token};
use axum::http::{Method, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::get;
use dashu::calendar::ajout::{self, Refus};
use dashu::time;
use serde_json::json;

const PAGE: &str = "/calendar/ajouter";
const SECRET: &str = "jetontressecret";

async fn sources(app: &TestApp) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM calendar_sources")
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Un flux de `n` cours d'une heure, le premier demain à midi.
fn flux(n: i64) -> String {
    let demain = time::paris_date(time::now()) + chrono::Duration::days(1);
    let mut ics = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//essai//FR\r\n");
    for i in 0..n {
        let jour = (demain + chrono::Duration::days(i)).format("%Y%m%d");
        ics += &format!(
            "BEGIN:VEVENT\r\nUID:cours-{i}\r\nDTSTART;TZID=Europe/Paris:{jour}T120000\r\n\
             DTEND;TZID=Europe/Paris:{jour}T130000\r\nSUMMARY:DROIT - MARTIN M.\r\nEND:VEVENT\r\n"
        );
    }
    ics + "END:VCALENDAR\r\n"
}

/// Un site d'école local ; rend son origine.
async fn ecole_en_ligne() -> String {
    let router = axum::Router::new()
        .route("/pronote/edt.ics", get(|| async { flux(3) }))
        .route("/vide.ics", get(|| async { flux(0) }))
        .route(
            "/page",
            get(|| async { "<!doctype html><title>Connexion</title>" }),
        )
        .route("/refus", get(|| async { StatusCode::FORBIDDEN }))
        .route("/panne", get(|| async { StatusCode::BAD_GATEWAY }))
        .route(
            "/gros.ics",
            get(|| async { "BEGIN:VCALENDAR\r\n".repeat(400_000) }),
        )
        .route(
            "/renvoi",
            get(|| async {
                (
                    StatusCode::FOUND,
                    [(header::LOCATION, "http://127.0.0.1/interne.ics")],
                )
                    .into_response()
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origine = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    origine
}

#[tokio::test]
async fn un_lien_qui_marche_donne_le_nombre_de_cours_et_le_prochain() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (id, ecole) = (app.user_id(ALICE).await, app.space_id(ALICE, "ecole").await);
    let url = format!("{}/pronote/edt.ics?k={SECRET}", ecole_en_ligne().await);

    let source = ajout::ajouter(&app.state, id, ecole, &url)
        .await
        .unwrap()
        .expect("le lien marche");
    let chemin = format!("/calendar/sources/{source}");
    let page = alice.get(&chemin).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("3 dates trouvées"));
    assert!(
        page.body.contains("DROIT, demain à 12\u{a0}h"),
        "{}",
        page.body
    );
    // Le nom se devine ; le bouton mène à l'agenda, au jour du prochain cours.
    assert!(page.body.contains("value=\"Pronote\""));
    let demain = time::paris_date(time::now()) + chrono::Duration::days(1);
    assert!(
        page.body
            .contains(&format!("date={}", demain.format("%Y-%m-%d")))
    );
    assert!(!page.body.contains(SECRET));
    let agenda = alice
        .get(&format!(
            "/e/ecole/calendar?view=day&date={}",
            demain.format("%Y-%m-%d")
        ))
        .await;
    assert!(agenda.body.contains("DROIT"));

    // Le nom et l'espace se changent après.
    let perso = app.space_id(ALICE, "perso").await.to_string();
    let change = alice
        .post(&chemin, &[("name", "Mes cours"), ("space_id", &perso)])
        .await;
    assert_eq!(change.location(), chemin);
    let garde: (String, i64) =
        sqlx::query_as("SELECT name, space_id FROM calendar_sources WHERE id = ?")
            .bind(source)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(garde, ("Mes cours".into(), perso.parse().unwrap()));

    // Un autre compte ne la voit pas et n'y touche pas.
    let mut bob = app.logged_in(BOB).await;
    assert_eq!(bob.get(&chemin).await.status, StatusCode::NOT_FOUND);
    let perso_bob = app.space_id(BOB, "perso").await.to_string();
    let vol = bob
        .post(&chemin, &[("name", "x"), ("space_id", &perso_bob)])
        .await;
    assert_eq!(vol.status, StatusCode::NOT_FOUND);
    // Ni l'espace d'un autre, pour Alice.
    let ailleurs = alice
        .post(&chemin, &[("name", "x"), ("space_id", &perso_bob)])
        .await;
    assert_eq!(ailleurs.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn un_lien_qui_ne_marche_pas_dit_pourquoi_et_n_est_pas_garde() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    let (id, ecole) = (app.user_id(ALICE).await, app.space_id(ALICE, "ecole").await);
    let origine = ecole_en_ligne().await;
    for (chemin, titre) in [
        ("/page", "une page web"),
        ("/refus", "refuse l'accès"),
        ("/absent", "ne mène plus à rien"),
        ("/panne", "ne répond pas"),
        ("/gros.ics", "trop gros"),
        ("/renvoi", "n'ouvre pas"),
    ] {
        let refus = ajout::ajouter(
            &app.state,
            id,
            ecole,
            &format!("{origine}{chemin}?k={SECRET}"),
        )
        .await
        .unwrap()
        .expect_err(chemin);
        assert!(
            refus.titre().contains(titre),
            "{chemin} : {}",
            refus.titre()
        );
        assert!(!refus.conseil().is_empty() && !refus.conseil().contains(SECRET));
    }
    // Rien n'écoute sur le port 1.
    let refus = ajout::ajouter(&app.state, id, ecole, "http://127.0.0.1:1/a.ics")
        .await
        .unwrap()
        .expect_err("injoignable");
    assert!(refus.titre().contains("ne répond pas"));
    assert_eq!(sources(&app).await, 0, "un lien refusé n'est pas gardé");
}

/// Colle un texte et rend la page du refus.
async fn refuse(client: &mut Client, colle: &str) -> String {
    let page = client.post(PAGE, &[("lien", colle)]).await;
    assert_eq!(page.status, StatusCode::UNPROCESSABLE_ENTITY, "{colle}");
    assert!(page.body.contains("role=\"alert\""));
    page.body
}

#[tokio::test]
async fn les_adresses_refusees_le_sont_avant_tout_telechargement() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    for (colle, raison) in [
        ("", "pas de lien"),
        ("mon emploi du temps", "pas de lien"),
        (
            "https://a.example.test/a.ics et https://b.example.test/b.ics",
            "plusieurs liens",
        ),
        ("http://campus.example.test/a.ics", "doit commencer par"),
        ("https://127.0.0.1/a.ics", "réseau local"),
        ("webcal://192.168.1.10/a.ics", "réseau local"),
        ("https://localhost/a.ics", "réseau local"),
        ("https://[::1]/a.ics", "réseau local"),
    ] {
        let page = refuse(&mut alice, colle).await;
        assert!(page.contains(raison), "{colle}");
    }
    assert_eq!(sources(&app).await, 0);
}

#[tokio::test]
async fn un_lien_deja_ajoute_mene_a_son_emploi_du_temps() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let source: i64 = sqlx::query_scalar(
        "INSERT INTO calendar_sources (user_id, space_id, name, ical_url, created_at)
         VALUES (?, ?, 'Pronote', ?, 0) RETURNING id",
    )
    .bind(app.user_id(ALICE).await)
    .bind(app.space_id(ALICE, "ecole").await)
    .bind(format!("https://campus.example.test/a.ics?k={SECRET}"))
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    app.seal_plain_links().await;
    // Le même lien en webcal://, au milieu d'une phrase.
    let page = refuse(
        &mut alice,
        &format!("Voici : webcal://campus.example.test/a.ics?k={SECRET} (mes cours)"),
    )
    .await;
    assert!(page.contains("déjà dans Survol"));
    assert!(page.contains(&format!("/calendar/sources/{source}")));
    assert!(
        !page.contains(SECRET),
        "le lien ne revient pas dans la page"
    );
    assert_eq!(sources(&app).await, 1);
}

#[tokio::test]
async fn sans_jeton_csrf_ni_connexion_rien_n_est_ajoute() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let lien = [("lien", "https://campus.example.test/a.ics")];
    let sans = alice.post_without_csrf(PAGE, &lien).await;
    assert_eq!(sans.status, StatusCode::FORBIDDEN);
    assert_eq!(app.client().get(PAGE).await.location(), "/login");
    assert_eq!(sources(&app).await, 0);
}

#[tokio::test]
async fn un_agenda_encore_vide_ou_fini_est_garde_et_le_dit() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (id, ecole) = (app.user_id(ALICE).await, app.space_id(ALICE, "ecole").await);
    let url = format!("{}/vide.ics", ecole_en_ligne().await);
    let source = ajout::ajouter(&app.state, id, ecole, &url)
        .await
        .unwrap()
        .expect("un agenda vide est un vrai agenda");
    let chemin = format!("/calendar/sources/{source}");
    let page = alice.get(&chemin).await.body;
    assert!(page.contains("Ton agenda est ajouté"));
    assert!(page.contains("Aucune date pour l'instant\u{a0}: elles arriveront toutes seules."));

    // Que des cours passés.
    sqlx::query(
        "INSERT INTO calendar_events (source_id, uid, title, location, starts_at, ends_at, all_day)
         VALUES (?, 'passe', 'DROIT', '', 1000, 2000, 0)",
    )
    .bind(source)
    .execute(&app.state.db)
    .await
    .unwrap();
    let page = alice.get(&chemin).await.body;
    assert!(page.contains("1 date trouvée"));
    assert!(page.contains("Aucune date à venir pour l'instant."));
}

#[tokio::test]
async fn dix_liens_d_un_coup_puis_il_faut_attendre_partout() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let id = app.user_id(ALICE).await;
    let jeton = token(&app, ALICE, "Script").await;
    for essai in 0..10 {
        assert!(app.state.debit_flux.check_key(&id).is_ok(), "essai {essai}");
    }

    // La page, l'API et la barre de commandes : un seul compteur, rien n'est lu.
    let lien = "https://campus.example.test/a.ics";
    let page = refuse(&mut alice, lien).await;
    assert!(page.contains("Trop d&#39;essais") && page.contains("Réessaie dans "));
    let (status, _) = app
        .api(
            Method::POST,
            "/api/v1/calendar/sources",
            Some(json!({ "name": "Pronote", "space": "ecole", "url": lien })),
            Some(&jeton),
        )
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    alice
        .command(&format!("/add agenda {lien} @ecole Pronote"), "/")
        .await;
    assert!(
        alice
            .get("/settings")
            .await
            .body
            .contains("Trop d&#39;essais")
    );
    assert_eq!(sources(&app).await, 0);

    // Une faute de copie ne fait rien partir : elle garde son propre message.
    assert!(refuse(&mut alice, "Edt.ics").await.contains("pas de lien"));
    // Un autre compte n'est pas freiné.
    let bob = app.user_id(BOB).await;
    assert!(app.state.debit_flux.check_key(&bob).is_ok());
}

#[tokio::test]
async fn vingt_agendas_au_plus_par_compte() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (id, ecole) = (app.user_id(ALICE).await, app.space_id(ALICE, "ecole").await);
    let jeton = token(&app, ALICE, "Script").await;
    let garnir = async |n: std::ops::Range<i64>| {
        for i in n {
            sqlx::query(
                "INSERT INTO calendar_sources (user_id, space_id, name, ical_url, created_at)
                 VALUES (?, ?, 'Cours', ?, 0)",
            )
            .bind(id)
            .bind(ecole)
            .bind(format!("https://campus.example.test/{i}.ics"))
            .execute(&app.state.db)
            .await
            .unwrap();
        }
    };
    let nouveau = "https://campus.example.test/nouveau.ics";
    let corps = json!({ "name": "Pronote", "space": "ecole", "url": nouveau });
    let par_api = async || {
        app.api(
            Method::POST,
            "/api/v1/calendar/sources",
            Some(corps.clone()),
            Some(&jeton),
        )
        .await
    };

    // Le vingtième entre, le suivant est refusé partout avec la même phrase.
    garnir(0..19).await;
    assert_eq!(par_api().await.0, StatusCode::CREATED);
    let phrase = "20 agendas au plus";
    let (status, refus) = par_api().await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(refus["error"].as_str().unwrap().contains(phrase), "{refus}");
    let autre = "https://campus.example.test/autre.ics";
    assert!(refuse(&mut alice, autre).await.contains(phrase));
    alice
        .command(&format!("/add agenda {autre} @ecole Pronote"), "/")
        .await;
    assert!(alice.get("/settings").await.body.contains(phrase));
    // Un lien déjà là garde son propre message.
    assert!(refuse(&mut alice, nouveau).await.contains("déjà dans"));
    assert_eq!(sources(&app).await, 20);

    // Un compte qui en avait déjà plus garde les siens, sans pouvoir en ajouter.
    garnir(20..23).await;
    assert_eq!(par_api().await.0, StatusCode::BAD_REQUEST);
    assert_eq!(sources(&app).await, 23);

    // Un autre compte n'est pas concerné.
    let bob = token(&app, BOB, "Bob").await;
    let (status, _) = app
        .api(
            Method::POST,
            "/api/v1/calendar/sources",
            Some(corps.clone()),
            Some(&bob),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test]
async fn rafraichir_trop_souvent_attend_sur_le_site_et_par_l_api() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (id, ecole) = (app.user_id(ALICE).await, app.space_id(ALICE, "ecole").await);
    let jeton = token(&app, ALICE, "Script").await;
    let par_api = async || {
        app.api(Method::POST, "/api/v1/calendar/refresh", None, Some(&jeton))
            .await
    };
    // Sans agenda, rien ne part et rien n'est compté.
    for _ in 0..12 {
        assert_eq!(par_api().await.0, StatusCode::OK);
    }

    sqlx::query(
        "INSERT INTO calendar_sources (user_id, space_id, name, ical_url, created_at)
         VALUES (?, ?, 'Cours', 'https://127.0.0.1:1/a.ics', 0)",
    )
    .bind(id)
    .bind(ecole)
    .execute(&app.state.db)
    .await
    .unwrap();
    app.seal_plain_links().await;
    for essai in 0..10 {
        assert_eq!(par_api().await.0, StatusCode::OK, "essai {essai}");
    }
    let (status, refus) = par_api().await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(refus["error"].is_string());

    // Le site : la même page, avec la raison, et aucune lecture.
    sqlx::query("UPDATE calendar_sources SET last_attempt_at = NULL")
        .execute(&app.state.db)
        .await
        .unwrap();
    let retour = alice
        .post("/calendar/refresh", &[("next", "/calendar?view=day")])
        .await;
    assert_eq!(retour.location(), "/calendar?view=day");
    let page = alice.get("/calendar").await.body;
    assert!(page.contains("Trop de demandes d&#39;affilée"));
    let tente: Option<i64> = sqlx::query_scalar("SELECT last_attempt_at FROM calendar_sources")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(tente, None);
}

#[tokio::test]
async fn le_lien_n_est_jamais_dans_les_journaux() {
    let journaux = captured_logs();
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (id, ecole) = (app.user_id(ALICE).await, app.space_id(ALICE, "ecole").await);
    let secret = "lienjamaisjournalise";
    refuse(
        &mut alice,
        &format!("http://campus.example.test/?k={secret}"),
    )
    .await;
    let origine = ecole_en_ligne().await;
    for chemin in ["/pronote/edt.ics", "/page", "/refus", "/renvoi"] {
        let _ = ajout::ajouter(
            &app.state,
            id,
            ecole,
            &format!("{origine}{chemin}?k={secret}"),
        )
        .await
        .unwrap();
    }
    // Le niveau de la production ; en dessous, les bibliothèques parlent d'elles-mêmes.
    let journaux = String::from_utf8_lossy(&journaux.0.lock().unwrap()).into_owned();
    assert!(journaux.contains("agenda iCal ajouté"), "journaux vides ?");
    assert!(
        !journaux
            .lines()
            .filter(|l| !l.contains("TRACE") && !l.contains("DEBUG"))
            .any(|l| l.contains(secret))
    );
}

#[tokio::test]
async fn l_ecran_s_ouvre_de_partout_et_propose_ecole() {
    let app = TestApp::new().await;
    app.logged_in(BOB).await;
    let mut alice = app.logged_in(ALICE).await;
    for chemin in ["/", "/calendar", "/settings/agenda"] {
        assert!(
            alice.get(chemin).await.body.contains(PAGE),
            "pas de lien sur {chemin}"
        );
    }
    let page = alice.get(PAGE).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("dans l'espace École"));
    for outil in [
        "Hyperplanning",
        "Pronote",
        "Google Agenda",
        "Outlook",
        "Apple",
    ] {
        assert!(page.body.contains(outil), "{outil}");
    }

    // Dans un espace à soi, l'agenda y va ; Perso, qui montre tout, propose École.
    let a_entreprise = format!("/e/entreprise{PAGE}");
    let ici = alice.get(&a_entreprise).await;
    assert!(ici.body.contains("dans l'espace Entreprise"));
    let perso = alice.get(&format!("/e/perso{PAGE}")).await;
    assert!(perso.body.contains("dans l'espace École"));
    // Vu par quelqu'un d'autre, il ne reçoit pas un agenda à soi sans le dire.
    sqlx::query(
        "INSERT INTO space_members (space_id, user_id, slug, position, joined_at)
         VALUES (?, ?, 'entreprise-2', 9, 0)",
    )
    .bind(app.space_id(ALICE, "entreprise").await)
    .bind(app.user_id(BOB).await)
    .execute(&app.state.db)
    .await
    .unwrap();
    let groupe = alice.get(&a_entreprise).await;
    assert!(groupe.body.contains("dans l'espace École"));

    // Agenda coupé : la page n'existe pas.
    alice.get("/e/perso/").await;
    alice.post("/settings/modules/calendar", &[]).await;
    assert_eq!(alice.get(PAGE).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn un_compte_d_ecole_ajoute_aussi_son_emploi_du_temps() {
    let app = TestApp::with_emails(&["admin@ecole.test", "eleve@ecole.test"]).await;
    let refusees = dashu::organisations::Refusees::default();
    let org = dashu::organisations::creer(
        &app.state.db,
        "École",
        "ecole.test",
        "admin@ecole.test",
        &refusees,
    )
    .await
    .unwrap();
    let eleve = "eleve@ecole.test";
    app.add_user(eleve).await;
    sqlx::query("UPDATE users SET organisation_id = ? WHERE email = ?")
        .bind(org)
        .bind(eleve)
        .execute(&app.state.db)
        .await
        .unwrap();
    let mut client = app.client();
    client.login(eleve, PASSWORD).await;
    assert_eq!(client.get(PAGE).await.status, StatusCode::OK);
    refuse(&mut client, "https://127.0.0.1/a.ics").await;

    let url = format!("{}/pronote/edt.ics", ecole_en_ligne().await);
    let (id, espace) = (app.user_id(eleve).await, app.space_id(eleve, "ecole").await);
    let source = ajout::ajouter(&app.state, id, espace, &url)
        .await
        .unwrap()
        .expect("le lien marche");
    let page = client.get(&format!("/calendar/sources/{source}")).await;
    assert!(page.body.contains("3 dates trouvées"));

    // Un second envoi du même lien est reconnu.
    let encore = ajout::ajouter(&app.state, id, espace, &url).await.unwrap();
    assert!(matches!(encore, Err(Refus::Deja(deja)) if deja == source));
}
