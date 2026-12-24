//! Minuteur de travail (SPEC, « Minuteur de travail ») : un module que chaque
//! compte allume lui-même, personnel, une séance à la fois, dont le temps est
//! gardé par le serveur. L'horloge est simulée en reculant les instants
//! enregistrés (`reculer`) : le serveur ne lit jamais l'heure du navigateur.
//!
//! Dépôt public : titres de tâches fictifs.

use crate::common::{ALICE, API_TOKEN, BOB, Client, TestApp, between};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

const T: Option<&str> = Some(API_TOKEN);

async fn allumer(client: &mut Client) {
    let r = client
        .post("/settings/modules/minuteur", &[("actif", "1")])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
}

async fn eteindre(client: &mut Client) {
    let r = client.post("/settings/modules/minuteur", &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
}

/// Une tâche à faire dans l'espace `slug` du compte.
async fn tache(app: &TestApp, email: &str, slug: &str, titre: &str) -> i64 {
    let user = app.user_id(email).await;
    let space = app.space_id(email, slug).await;
    sqlx::query_scalar(
        "INSERT INTO tasks (user_id, space_id, title, created_at) VALUES (?, ?, ?, 0) RETURNING id",
    )
    .bind(user)
    .bind(space)
    .bind(titre)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

async fn demarrer(client: &mut Client, tache: Option<i64>) -> StatusCode {
    let tache = tache.map(|t| t.to_string()).unwrap_or_default();
    client
        .post(
            "/minuteur/demarrer",
            &[("tache", &tache), ("minutes", "25")],
        )
        .await
        .status
}

async fn etat(client: &mut Client) -> Value {
    let r = client.get("/minuteur/etat").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    serde_json::from_str(&r.body).unwrap()
}

/// Les séances de la base : (phase, travail_s), de la plus ancienne à la plus récente.
async fn lignes(app: &TestApp, email: &str) -> Vec<(String, i64)> {
    let user = app.user_id(email).await;
    sqlx::query_as("SELECT phase, travail_s FROM minuteur_seances WHERE user_id = ? ORDER BY id")
        .bind(user)
        .fetch_all(&app.state.db)
        .await
        .unwrap()
}

/// Fait « passer » `secondes` aux séances qui courent : leur début recule.
async fn reculer(app: &TestApp, secondes: i64) {
    sqlx::query("UPDATE minuteur_seances SET debut = debut - ? WHERE debut IS NOT NULL")
        .bind(secondes)
        .execute(&app.state.db)
        .await
        .unwrap();
}

fn reste(json: &Value) -> i64 {
    json["session"]["remaining_s"].as_i64().expect("reste")
}

fn phase(json: &Value) -> &str {
    json["session"]["phase"].as_str().unwrap_or("aucune")
}

async fn api(app: &TestApp, m: Method, chemin: &str, corps: Option<Value>) -> (StatusCode, Value) {
    app.api(m, chemin, corps, T).await
}

#[tokio::test]
async fn un_compte_qui_n_a_pas_allume_le_module_recoit_404_partout() {
    let app = TestApp::new().await;
    let mut bob = app.logged_in(BOB).await;
    let inexistante = bob.get("/nulle-part").await;
    for adresse in ["/minuteur", "/minuteur/etat", "/minuteur/semaine"] {
        let r = bob.get(adresse).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{adresse}");
        assert_eq!(r.body, inexistante.body, "{adresse}");
    }
    for adresse in ["/minuteur/demarrer", "/minuteur/pause", "/minuteur/fait"] {
        let r = bob.post(adresse, &[("minutes", "25")]).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{adresse}");
    }
    assert!(lignes(&app, BOB).await.is_empty());
    // L'API (au nom d'Alice, qui n'a rien allumé) suit la même règle.
    let (status, _) = api(&app, Method::GET, "/api/v1/minuteur", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // L'interrupteur est décoché et dit que rien n'est lu par une IA.
    let page = bob.get("/settings/modules").await;
    let form = between(
        &page.body,
        r#"action="/settings/modules/minuteur""#,
        "</form>",
    )
    .unwrap();
    assert!(
        !form.contains("checked") && form.contains("aucune IA"),
        "{form}"
    );
}

#[tokio::test]
async fn une_seance_de_bout_en_bout_pause_prolongation_fait() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let id = tache(&app, ALICE, "ecole", "Réviser le chapitre 3").await;

    // Sans séance : le formulaire propose la tâche ; le lien du détail la préchoisit.
    let page = alice.get(&format!("/minuteur?tache={id}")).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("Nouvelle séance"));
    assert!(
        page.body.contains(&format!(r#"value="{id}" selected"#)),
        "{}",
        page.body
    );
    assert_eq!(etat(&mut alice).await["session"], Value::Null);

    // 25 minutes, la tâche, un décompte donné par le serveur.
    assert_eq!(demarrer(&mut alice, Some(id)).await, StatusCode::SEE_OTHER);
    let page = alice.get("/minuteur").await;
    assert!(page.body.contains("Travail · Réviser le chapitre 3"));
    let attendu: i64 = between(&page.body, r#"data-reste=""#, "\"")
        .unwrap()
        .parse()
        .unwrap();
    assert!((1495..=1500).contains(&attendu), "{attendu}");
    assert!(page.body.contains(r#"role="timer""#));

    // Pause : le reste ne bouge plus, même quand l'heure passe.
    alice.post("/minuteur/pause", &[]).await;
    let figee = etat(&mut alice).await;
    assert_eq!(phase(&figee), "paused");
    reculer(&app, 3600).await;
    assert_eq!(reste(&etat(&mut alice).await), reste(&figee));
    alice.post("/minuteur/reprendre", &[]).await;
    assert_eq!(phase(&etat(&mut alice).await), "work");

    // Le temps passe : il reste ~500 s, puis le travail a fini à 25 min (pause en cours).
    reculer(&app, 1000).await;
    assert!((495..=500).contains(&reste(&etat(&mut alice).await)));
    reculer(&app, 520).await;
    let apres = etat(&mut alice).await;
    assert_eq!(phase(&apres), "break");
    assert!((1..=300).contains(&reste(&apres)));
    assert_eq!(lignes(&app, ALICE).await, [("pause".to_string(), 1500)]);
    let page = alice.get("/minuteur").await;
    assert!(page.body.contains("Séance terminée") && page.body.contains("Fait\u{a0}?"));

    // « Fait ? » coche la tâche ; la prolongation reprend le travail.
    let r = alice.post("/minuteur/fait", &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let fait: bool = sqlx::query_scalar("SELECT done FROM tasks WHERE id = ?")
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert!(fait);
    alice.post("/minuteur/prolonger", &[("minutes", "5")]).await;
    let prolongee = etat(&mut alice).await;
    assert_eq!(phase(&prolongee), "work");
    assert!((295..=300).contains(&reste(&prolongee)), "{prolongee}");
    assert_eq!(prolongee["session"]["duration_s"], 1800);

    // Arrêt : le travail fait est gardé, et le bilan le compte.
    alice.post("/minuteur/arreter", &[]).await;
    assert_eq!(etat(&mut alice).await["session"], Value::Null);
    let rows = lignes(&app, ALICE).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "fini");
    assert!((1500..=1502).contains(&rows[0].1), "{rows:?}");
    let semaine = alice.get("/minuteur/semaine").await;
    assert_eq!(semaine.status, StatusCode::OK);
    assert!(semaine.body.contains("Réviser le chapitre 3") && semaine.body.contains("25 min"));
    assert!(!semaine.body.contains("série") && !semaine.body.contains("classement"));

    // Éteint : 404 de nouveau, les lignes restent.
    eteindre(&mut alice).await;
    assert_eq!(alice.get("/minuteur").await.status, StatusCode::NOT_FOUND);
    assert_eq!(lignes(&app, ALICE).await.len(), 1);
}

#[tokio::test]
async fn un_arret_sous_une_minute_n_est_pas_compte() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    assert_eq!(demarrer(&mut alice, None).await, StatusCode::SEE_OTHER);
    alice.post("/minuteur/arreter", &[]).await;
    assert!(lignes(&app, ALICE).await.is_empty());
    // Une action sans séance revient à la page, sans bruit ni erreur.
    let r = alice.post("/minuteur/arreter", &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn deux_onglets_une_seule_seance() {
    let app = TestApp::new().await;
    let mut a = app.logged_in(ALICE).await;
    let mut b = app.logged_in(ALICE).await;
    allumer(&mut a).await;

    // Deux démarrages à la fois : un seul passe, l'autre revient à la page.
    let (ra, rb) = tokio::join!(demarrer(&mut a, None), demarrer(&mut b, None));
    assert_eq!((ra, rb), (StatusCode::SEE_OTHER, StatusCode::SEE_OTHER));
    assert_eq!(lignes(&app, ALICE).await.len(), 1);
    assert!(b.get("/minuteur").await.body.contains(r#"role="timer""#));

    // Un démarrage de plus : refusé avec un message, sans nouvelle ligne.
    let r = b
        .post("/minuteur/demarrer", &[("tache", ""), ("minutes", "25")])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let page = b.follow(r).await;
    assert!(
        page.body.contains("Une séance est déjà en cours"),
        "{}",
        page.body
    );
    assert_eq!(lignes(&app, ALICE).await.len(), 1);

    // Deux « Pause » : la même pause. Une reprise dans un onglet se voit dans l'autre.
    a.post("/minuteur/pause", &[]).await;
    b.post("/minuteur/pause", &[]).await;
    assert_eq!(phase(&etat(&mut a).await), "paused");
    assert_eq!(reste(&etat(&mut a).await), reste(&etat(&mut b).await));
    b.post("/minuteur/reprendre", &[]).await;
    assert_eq!(phase(&etat(&mut a).await), "work");
}

#[tokio::test]
async fn l_horloge_qui_saute_ne_donne_jamais_plus_que_la_duree_prevue() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    demarrer(&mut alice, None).await;

    // Horloge du serveur qui recule (début « dans le futur ») : rien ne finit, rien de négatif.
    reculer(&app, -5000).await;
    let e = etat(&mut alice).await;
    assert_eq!((phase(&e), reste(&e)), ("work", 1500));

    // Saut de trois jours en avant : une séance de 25 minutes, pas de 72 heures.
    reculer(&app, 5000 + 3 * 86_400).await;
    assert_eq!(etat(&mut alice).await["session"], Value::Null);
    assert_eq!(lignes(&app, ALICE).await, [("fini".to_string(), 1500)]);
    let (_, bilan) = api(&app, Method::GET, "/api/v1/minuteur/week", None).await;
    assert_eq!(bilan["total_s"], 1500);
}

#[tokio::test]
async fn le_bilan_suit_la_semaine_de_paris_au_changement_d_heure() {
    use chrono::NaiveDate;
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let user = app.user_id(ALICE).await;
    let space = app.space_id(ALICE, "perso").await;
    let jour = |j: u32| NaiveDate::from_ymd_opt(2027, 3, j).unwrap();
    // 28 mars 2027 : passage à l'heure d'été, la semaine du 22 dure 167 heures.
    let lundi = dashu::time::day_start(jour(22));
    let suivant = dashu::time::day_start(jour(29));
    assert_eq!(suivant - lundi, 7 * 86_400 - 3600);
    for (debut, secondes) in [
        (lundi + 600, 1500),    // lundi 00 h 10 : dedans
        (suivant - 1800, 900),  // dimanche 23 h 30, après le changement : dedans
        (suivant + 1800, 3000), // lundi suivant 00 h 30 : la semaine d'après
        (lundi - 1800, 1200),   // dimanche d'avant, 23 h 30 : la semaine d'avant
    ] {
        sqlx::query(
            "INSERT INTO minuteur_seances
               (user_id, space_id, phase, duree_s, pause_s, travail_s, created_at, fin)
             VALUES (?, ?, 'fini', 1500, 300, ?, ?, ?)",
        )
        .bind(user)
        .bind(space)
        .bind(secondes)
        .bind(debut)
        .bind(debut + secondes)
        .execute(&app.state.db)
        .await
        .unwrap();
    }
    for date in ["2027-03-22", "2027-03-24", "2027-03-28"] {
        let (status, b) = api(
            &app,
            Method::GET,
            &format!("/api/v1/minuteur/week?date={date}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{date}");
        assert_eq!(b["total_s"], 2400, "{date}");
        assert_eq!(b["sessions"], 2, "{date}");
        assert_eq!(b["week_start"], "2027-03-22");
    }
    let (_, suivante) = api(
        &app,
        Method::GET,
        "/api/v1/minuteur/week?date=2027-03-29",
        None,
    )
    .await;
    assert_eq!(suivante["total_s"], 3000);
    // Date mal écrite : refus clair.
    let (status, _) = api(
        &app,
        Method::GET,
        "/api/v1/minuteur/week?date=2027-3-29",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn une_tache_supprimee_pendant_la_seance_ne_l_arrete_pas() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let id = tache(&app, ALICE, "ecole", "Rédiger le compte rendu").await;
    demarrer(&mut alice, Some(id)).await;

    let r = alice.post(&format!("/tasks/{id}/delete"), &[]).await;
    assert!(r.status.is_redirection(), "{}", r.body);
    // La séance court toujours, sans tâche mais avec son titre.
    let e = etat(&mut alice).await;
    assert_eq!(phase(&e), "work");
    assert_eq!(e["session"]["task_id"], Value::Null);
    assert_eq!(e["session"]["title"], "Rédiger le compte rendu");
    let page = alice.get("/minuteur").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("Rédiger le compte rendu"));

    // Elle finit : plus de « Fait ? » (la tâche n'existe plus) ; si on insiste, un message.
    reculer(&app, 1600).await;
    assert!(!alice.get("/minuteur").await.body.contains("Fait\u{a0}?"));
    let r = alice.post("/minuteur/fait", &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let page = alice.follow(r).await;
    assert!(page.body.contains("a été supprimée"), "{}", page.body);

    // Le bilan garde le titre.
    let semaine = alice.get("/minuteur/semaine").await;
    assert!(semaine.body.contains("Rédiger le compte rendu") && semaine.body.contains("25 min"));
}

#[tokio::test]
async fn acces_croise_entre_comptes() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    allumer(&mut bob).await;
    let secrete = tache(&app, BOB, "perso", "TACHE-DE-BOB").await;

    // Alice ne démarre pas de séance sur la tâche de Bob (page ni API) : 404, rien en base.
    assert_eq!(
        demarrer(&mut alice, Some(secrete)).await,
        StatusCode::NOT_FOUND
    );
    let (status, _) = api(
        &app,
        Method::POST,
        "/api/v1/minuteur/start",
        Some(json!({ "task_id": secrete })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(lignes(&app, ALICE).await.is_empty());

    // Bob travaille ; Alice ne voit ni sa séance, ni son titre, ni son bilan.
    assert_eq!(
        demarrer(&mut bob, Some(secrete)).await,
        StatusCode::SEE_OTHER
    );
    assert_eq!(etat(&mut alice).await["session"], Value::Null);
    let page = alice.get("/minuteur").await;
    assert!(!page.body.contains("TACHE-DE-BOB"));
    let semaine = alice.get("/minuteur/semaine").await;
    assert!(!semaine.body.contains("TACHE-DE-BOB") && semaine.body.contains("Aucune séance"));
    let (_, courant) = api(&app, Method::GET, "/api/v1/minuteur", None).await;
    assert_eq!(courant["session"], Value::Null);
    // Les actions d'Alice, sans séance à elle, ne touchent pas celle de Bob.
    alice.post("/minuteur/arreter", &[]).await;
    assert_eq!(phase(&etat(&mut bob).await), "work");
    assert_eq!(
        alice.post("/minuteur/fait", &[]).await.status,
        StatusCode::SEE_OTHER
    );
    let fait: bool = sqlx::query_scalar("SELECT done FROM tasks WHERE id = ?")
        .bind(secrete)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert!(!fait);

    // Espace partagé : Alice peut travailler sur une tâche qu'on lui a ouverte,
    // et la séance reste à Alice.
    app.share_space(BOB, "entreprise", ALICE).await;
    let partagee = tache(&app, BOB, "entreprise", "TACHE-PARTAGEE").await;
    bob.post("/minuteur/arreter", &[]).await;
    assert_eq!(
        demarrer(&mut alice, Some(partagee)).await,
        StatusCode::SEE_OTHER
    );
    assert_eq!(phase(&etat(&mut alice).await), "work");
    assert_eq!(etat(&mut bob).await["session"], Value::Null);
}

#[tokio::test]
async fn l_api_demarre_suspend_prolonge_et_arrete() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;

    let (s, e) = api(&app, Method::GET, "/api/v1/minuteur", None).await;
    assert_eq!((s, &e["session"]), (StatusCode::OK, &Value::Null));
    for corps in [
        json!({ "minutes": 0 }),
        json!({ "minutes": 181 }),
        json!({ "break_minutes": 31 }),
        json!({ "space": "lune" }),
    ] {
        let (s, _) = api(&app, Method::POST, "/api/v1/minuteur/start", Some(corps)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    }
    let (s, e) = api(
        &app,
        Method::POST,
        "/api/v1/minuteur/start",
        Some(json!({ "minutes": 30, "break_minutes": 10, "space": "ecole" })),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{e}");
    assert_eq!(phase(&e), "work");
    assert_eq!(e["session"]["duration_s"], 1800);
    assert_eq!(e["session"]["break_s"], 600);
    assert!(e["session"]["ends_at"].is_string() && e["now"].is_string());
    let (s, _) = api(
        &app,
        Method::POST,
        "/api/v1/minuteur/start",
        Some(json!({})),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);

    let (_, e) = api(&app, Method::POST, "/api/v1/minuteur/pause", None).await;
    assert_eq!(phase(&e), "paused");
    assert_eq!(e["session"]["ends_at"], Value::Null);
    let (_, e) = api(&app, Method::POST, "/api/v1/minuteur/resume", None).await;
    assert_eq!(phase(&e), "work");
    let (_, e) = api(
        &app,
        Method::POST,
        "/api/v1/minuteur/extend?minutes=5",
        None,
    )
    .await;
    assert_eq!(e["session"]["duration_s"], 2100);
    let (s, _) = api(
        &app,
        Method::POST,
        "/api/v1/minuteur/extend?minutes=0",
        None,
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // Pas de tâche : « fait » n'a pas de sens.
    let (s, _) = api(&app, Method::POST, "/api/v1/minuteur/done", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, e) = api(&app, Method::POST, "/api/v1/minuteur/stop", None).await;
    assert_eq!(e["session"], Value::Null);
    // Rien à arrêter.
    let (s, _) = api(&app, Method::POST, "/api/v1/minuteur/stop", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn la_fin_est_rangee_et_notifiee_une_fois_sans_que_personne_ouvre_la_page() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    allumer(&mut bob).await;
    demarrer(&mut alice, None).await;
    demarrer(&mut bob, None).await;
    // Alice : travail fini il y a 200 s (pause en cours). Bob : fini il y a 20 min (serveur arrêté entre-temps).
    for (email, secondes) in [(ALICE, 1700), (BOB, 2700)] {
        let user = app.user_id(email).await;
        sqlx::query("UPDATE minuteur_seances SET debut = debut - ? WHERE user_id = ?")
            .bind(secondes)
            .bind(user)
            .execute(&app.state.db)
            .await
            .unwrap();
    }

    let now = dashu::time::now();
    dashu::minuteur::remind(&app.state, now).await.unwrap();
    dashu::minuteur::remind(&app.state, now + 60).await.unwrap();
    // Rangées sans ouvrir la page : Alice en pause, Bob (pause aussi finie) en `fini`.
    assert_eq!(lignes(&app, ALICE).await, [("pause".to_string(), 1500)]);
    assert_eq!(lignes(&app, BOB).await, [("fini".to_string(), 1500)]);
    // Une notification pour Alice, une seule malgré deux passes ; aucune pour Bob (trop vieux).
    let cles: Vec<(i64, String)> =
        sqlx::query_as("SELECT user_id, key FROM push_sent WHERE key LIKE 'minuteur:%'")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(cles.len(), 1, "{cles:?}");
    assert_eq!(cles[0].0, app.user_id(ALICE).await);
    assert!(cles[0].1.ends_with(":1500"));
}

#[tokio::test]
async fn l_export_du_compte_et_sa_suppression_couvrent_le_minuteur() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    allumer(&mut bob).await;
    let id = tache(&app, ALICE, "perso", "=SOMME(A1)").await;
    demarrer(&mut alice, Some(id)).await;
    reculer(&app, 700).await;
    alice.post("/minuteur/arreter", &[]).await;
    demarrer(&mut bob, None).await;
    reculer(&app, 100).await;
    bob.post("/minuteur/arreter", &[]).await;
    eteindre(&mut alice).await;

    let zip = alice.get("/settings/donnees/export.zip").await;
    assert_eq!(zip.status, StatusCode::OK);
    if let Some(entries) = crate::export::read_zip(&zip.bytes) {
        let csv = String::from_utf8(entries["minuteur.csv"].clone()).unwrap();
        assert!(
            csv.starts_with("\u{feff}debut;tache;phase;travail_secondes;duree_prevue_secondes\r\n"),
            "{csv}"
        );
        // Une formule de tableur est neutralisée ; une seule séance (celle d'Alice).
        assert!(csv.contains(";'=SOMME(A1);fini;"), "{csv}");
        assert_eq!(csv.lines().count(), 2, "{csv}");
        let lisez_moi = String::from_utf8(entries["LISEZMOI.txt"].clone()).unwrap();
        assert!(lisez_moi.contains("minuteur.csv"));
    } else {
        eprintln!("python3 absent : archive non vérifiée");
    }

    // Alice est l'administratrice : c'est Bob qui part, et ses séances avec lui.
    assert_eq!(lignes(&app, BOB).await.len(), 1);
    let done = bob
        .post(
            "/settings/donnees/supprimer",
            &[("password", crate::common::PASSWORD)],
        )
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    let restant: i64 = sqlx::query_scalar("SELECT count(*) FROM minuteur_seances")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(restant, 1, "seule la ligne d'Alice reste");
}

#[tokio::test]
async fn le_bilan_ne_nomme_plus_un_espace_que_le_compte_a_quitte() {
    use chrono::NaiveDate;
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let user = app.user_id(ALICE).await;
    let propre = app.space_id(ALICE, "perso").await;
    // Un espace de Bob, partagé avec Alice, au nom reconnaissable.
    app.logged_in(BOB).await;
    app.share_space(BOB, "entreprise", ALICE).await;
    let partage = app.space_id(BOB, "entreprise").await;
    sqlx::query("UPDATE spaces SET name = 'ESPACE-SECRET-DE-BOB' WHERE id = ?")
        .bind(partage)
        .execute(&app.state.db)
        .await
        .unwrap();
    let lundi = dashu::time::day_start(NaiveDate::from_ymd_opt(2027, 3, 22).unwrap());
    for (espace, debut, secondes) in [(propre, lundi + 600, 900), (partage, lundi + 7200, 1500)] {
        sqlx::query(
            "INSERT INTO minuteur_seances
               (user_id, space_id, phase, duree_s, pause_s, travail_s, created_at, fin)
             VALUES (?, ?, 'fini', 1500, 300, ?, ?, ?)",
        )
        .bind(user)
        .bind(espace)
        .bind(secondes)
        .bind(debut)
        .bind(debut + secondes)
        .execute(&app.state.db)
        .await
        .unwrap();
    }

    // Tant qu'Alice lit l'espace, son nom est dans le bilan.
    let page = alice.get("/minuteur/semaine?date=2027-03-24").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("ESPACE-SECRET-DE-BOB"));

    // Elle le quitte : le temps compte toujours, mais sous un nom neutre, sur
    // la page comme dans l'API.
    sqlx::query("DELETE FROM space_members WHERE user_id = ? AND space_id = ?")
        .bind(user)
        .bind(partage)
        .execute(&app.state.db)
        .await
        .unwrap();
    let page = alice.get("/minuteur/semaine?date=2027-03-24").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.body.contains("ESPACE-SECRET-DE-BOB"));
    assert!(page.body.contains("Un autre espace"));
    let (status, b) = api(
        &app,
        Method::GET,
        "/api/v1/minuteur/week?date=2027-03-24",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!b.to_string().contains("ESPACE-SECRET-DE-BOB"), "{b}");
    assert_eq!(b["total_s"], 2400);
}
