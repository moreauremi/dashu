//! Page Tâches (SPEC, « Tâches avancées et rappels », lot 2) : le Kanban à
//! trois colonnes, les filtres, le détail d'une tâche et ses sous-tâches,
//! l'isolation entre comptes, l'API et le connecteur.

use crate::common::{ALICE, BOB, Client, TestApp, between};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

const T: Option<&str> = Some(crate::common::API_TOKEN);

async fn add_task(app: &TestApp, space: i64, title: &str, due: Option<&str>) -> i64 {
    let user = app.user_id(ALICE).await;
    sqlx::query_scalar(
        "INSERT INTO tasks (user_id, space_id, title, due_date, created_at)
         VALUES (?, ?, ?, ?, 0) RETURNING id",
    )
    .bind(user)
    .bind(space)
    .bind(title)
    .bind(due)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

/// (fait, en cours, priorité, heure, note) d'une tâche.
async fn task_row(app: &TestApp, id: i64) -> (bool, bool, String, Option<String>, String) {
    sqlx::query_as("SELECT done, doing, priority, due_time, note FROM tasks WHERE id = ?")
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Le contenu d'une colonne du Kanban.
fn column<'a>(page: &'a str, status: &str) -> &'a str {
    between(page, &format!("id=\"col-{status}\""), "</section>").expect("colonne")
}

fn today() -> chrono::NaiveDate {
    dashu::time::paris_date(dashu::time::now())
}

fn day(offset: i64) -> String {
    (today() + chrono::Duration::days(offset))
        .format("%Y-%m-%d")
        .to_string()
}

async fn set_status(client: &mut Client, id: i64, status: &str) -> crate::common::TestResponse {
    client
        .post(
            &format!("/tasks/{id}/status"),
            &[("status", status), ("next", "/tasks")],
        )
        .await
}

#[tokio::test]
async fn trois_colonnes_et_le_glisser() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let a = add_task(&app, ecole, "Lire le chapitre 3", None).await;
    let b = add_task(&app, ecole, "Exposé d'histoire", None).await;
    let c = add_task(&app, ecole, "Rendre le DM", None).await;

    // Le glisser et le menu « Déplacer vers… » envoient le même formulaire ;
    // le retour garde l'espace de l'onglet.
    alice.with_header("x-espace", "ecole");
    let moved = set_status(&mut alice, b, "doing").await;
    assert_eq!(moved.status, StatusCode::SEE_OTHER);
    assert_eq!(moved.location(), "/e/ecole/tasks");
    set_status(&mut alice, c, "done").await;

    let page = alice.get("/e/ecole/tasks").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(column(&page.body, "todo").contains("Lire le chapitre 3"));
    assert!(column(&page.body, "doing").contains("Exposé d&#39;histoire"));
    assert!(column(&page.body, "done").contains("Rendre le DM"));
    assert!(!column(&page.body, "todo").contains("Rendre le DM"));
    // Chaque carte a son menu, sans sa propre colonne.
    let menu = between(&page.body, &format!("id=\"pm-card-{a}\""), "</div>").unwrap();
    assert!(menu.contains(">En cours</button>") && menu.contains(">Fait</button>"));
    assert!(!menu.contains(">À faire</button>"));
    // Les onglets du téléphone donnent les nombres.
    let tabs = between(&page.body, "board-tabs", "</nav>").unwrap();
    assert!(tabs.contains("À faire<span class=\"chip-count\">1</span>"));
    assert!(tabs.contains("En cours<span class=\"chip-count\">1</span>"));

    // Cochée, une tâche quitte « En cours » ; décochée, elle revient à faire.
    set_status(&mut alice, b, "done").await;
    let (done, doing, ..) = task_row(&app, b).await;
    assert!(done && !doing);
    set_status(&mut alice, b, "todo").await;
    let (done, doing, ..) = task_row(&app, b).await;
    assert!(!done && !doing);

    // Le widget du dashboard coche aussi : la tâche en cours en sort.
    set_status(&mut alice, a, "doing").await;
    alice.post(&format!("/tasks/{a}/toggle"), &[]).await;
    let (done, doing, ..) = task_row(&app, a).await;
    assert!(done && !doing);

    // Un statut inconnu est refusé, une adresse de retour étrangère ignorée.
    assert_eq!(
        set_status(&mut alice, a, "bloquee").await.status,
        StatusCode::BAD_REQUEST
    );
    let away = alice
        .post(
            &format!("/tasks/{a}/status"),
            &[("status", "todo"), ("next", "https://exemple.test/")],
        )
        .await;
    assert_eq!(away.location(), "/");
}

#[tokio::test]
async fn perso_reunit_les_espaces_avec_leur_pastille() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let entreprise = app.space_id(ALICE, "entreprise").await;
    add_task(&app, ecole, "Réviser les maths", None).await;
    add_task(&app, entreprise, "Préparer la réunion", None).await;

    let perso = alice.get("/e/perso/tasks").await;
    let todo = column(&perso.body, "todo");
    assert!(todo.contains("Réviser les maths") && todo.contains("Préparer la réunion"));
    assert!(todo.contains("<span class=\"dot\" aria-hidden=\"true\"></span>École</span>"));
    // Perso : on choisit l'espace de la nouvelle tâche.
    assert!(perso.body.contains("popovertarget=\"pm-board-space\""));

    let school = alice.get("/e/ecole/tasks").await;
    assert!(column(&school.body, "todo").contains("Réviser les maths"));
    assert!(!school.body.contains("Préparer la réunion"));
    assert!(!school.body.contains("pm-board-space"));
}

#[tokio::test]
async fn ajout_rapide() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let id = ecole.to_string();

    let added = alice
        .post(
            "/tasks/quick",
            &[
                ("title", "  Acheter un classeur "),
                ("space_id", &id),
                ("next", "/tasks"),
            ],
        )
        .await;
    assert_eq!(added.status, StatusCode::SEE_OTHER);
    let (space, due): (i64, Option<String>) =
        sqlx::query_as("SELECT space_id, due_date FROM tasks WHERE title = 'Acheter un classeur'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!((space, due), (ecole, None));

    // Datée dès l'ajout : la feuille du téléphone et le champ de l'ordinateur ont le champ.
    let page = alice.get("/e/ecole/tasks").await.body;
    for (de, a) in [("board-add", "</form>"), ("sheet-tache-t", "</form>")] {
        let ajout = between(&page, de, a).unwrap();
        assert!(ajout.contains(r#"type="date" name="due_date""#), "{ajout}");
        assert!(ajout.contains("Aujourd'hui") && ajout.contains("Demain"));
    }
    let demain = day(1);
    alice
        .post(
            "/tasks/quick",
            &[
                ("title", "Rendre le plan"),
                ("space_id", &id),
                ("due_date", &demain),
            ],
        )
        .await;
    let due: Option<String> =
        sqlx::query_scalar("DELETE FROM tasks WHERE title = 'Rendre le plan' RETURNING due_date")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(due, Some(demain));

    // Titre vide : rien. Espace d'un autre compte : 404.
    alice
        .post("/tasks/quick", &[("title", "  "), ("space_id", &id)])
        .await;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM tasks")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(count, 1);
    app.logged_in(BOB).await;
    let theirs = app.space_id(BOB, "ecole").await.to_string();
    let refused = alice
        .post(
            "/tasks/quick",
            &[("title", "Intrus"), ("space_id", &theirs)],
        )
        .await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn filtres_tri_et_fait_sur_sept_jours() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    add_task(&app, ecole, "Tâche du jour", Some(&day(0))).await;
    add_task(&app, ecole, "Tâche d'hier", Some(&day(-1))).await;
    add_task(&app, ecole, "Tâche de demain", Some(&day(1))).await;
    add_task(&app, ecole, "Tâche sans date", None).await;
    let urgent = add_task(&app, ecole, "Urgente plus tard", Some(&day(5))).await;
    sqlx::query("UPDATE tasks SET priority = 'high' WHERE id = ?")
        .bind(urgent)
        .execute(&app.state.db)
        .await
        .unwrap();

    let all = alice.get("/e/ecole/tasks").await;
    let todo = column(&all.body, "todo");
    // Priorité haute d'abord, puis l'échéance : hier, aujourd'hui, demain, sans date.
    let order: Vec<usize> = [
        "Urgente plus tard",
        "Tâche d&#39;hier",
        "Tâche du jour",
        "Tâche de demain",
        "Tâche sans date",
    ]
    .iter()
    .map(|t| todo.find(t).unwrap_or_else(|| panic!("{t}")))
    .collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
    assert!(todo.contains("Priorité haute"));
    assert!(todo.contains("board-due is-late"));
    // Une seule en retard : le mot, pas la couleur seule.
    assert_eq!(todo.matches("en retard · </span>hier").count(), 1);
    assert!(todo.contains("aujourd&#39;hui"));

    let cases = [
        ("aujourdhui", "Tâche du jour"),
        ("retard", "Tâche d&#39;hier"),
        ("sansdate", "Tâche sans date"),
    ];
    for (filter, only) in cases {
        let page = alice.get(&format!("/e/ecole/tasks?filtre={filter}")).await;
        let todo = column(&page.body, "todo");
        assert!(todo.contains(only), "{filter}");
        assert_eq!(
            todo.matches("<li class=\"board-card").count(),
            1,
            "{filter}"
        );
    }
    let later = alice.get("/e/ecole/tasks?filtre=avenir").await;
    let todo = column(&later.body, "todo");
    assert!(todo.contains("Tâche de demain") && todo.contains("Urgente plus tard"));
    assert!(!todo.contains("Tâche du jour"));

    // Fait : les sept derniers jours, puis « Voir les plus anciennes ».
    let old = add_task(&app, ecole, "Faite il y a longtemps", None).await;
    let recent = add_task(&app, ecole, "Faite hier", None).await;
    let now = dashu::time::now();
    for (id, at) in [(old, now - 10 * 86_400), (recent, now - 86_400)] {
        sqlx::query("UPDATE tasks SET done = 1, done_at = ? WHERE id = ?")
            .bind(at)
            .bind(id)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    let page = alice.get("/e/ecole/tasks").await;
    let done = column(&page.body, "done");
    assert!(done.contains("Faite hier") && !done.contains("Faite il y a longtemps"));
    assert!(done.contains("Voir les plus anciennes"));
    let page = alice
        .get("/e/ecole/tasks?filtre=toutes&colonne=done&fait=tout")
        .await;
    let done = column(&page.body, "done");
    assert!(done.contains("Faite il y a longtemps"));
    assert!(!done.contains("Voir les plus anciennes"));
    // Sur téléphone, c'est la colonne montrée.
    assert!(page.body.contains("class=\"board\" data-column=\"done\""));
}

#[tokio::test]
async fn le_detail_enregistre_tout() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let entreprise = app.space_id(ALICE, "entreprise").await;
    let id = add_task(&app, ecole, "Dossier d'inscription", None).await;
    let url = format!("/tasks/{id}");

    let page = alice.get(&url).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains(">Dossier d&#39;inscription</textarea>"));
    assert!(page.body.contains("<option value=\"normal\" selected>"));

    let entreprise_id = entreprise.to_string();
    let date = day(3);
    let saved = alice
        .post(
            &url,
            &[
                ("title", "Dossier d'inscription\r\ncomplet"),
                ("space_id", &entreprise_id),
                ("due_date", &date),
                ("due_time", "9:30"),
                ("priority", "high"),
                ("note", "  Photocopie de la carte d'identité  "),
                ("status", "doing"),
            ],
        )
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER);
    let page = alice.follow(saved).await;
    assert!(page.body.contains("Tâche enregistrée"));
    // Collé sur deux lignes, le titre n'en a qu'une.
    assert!(
        page.body
            .contains(">Dossier d&#39;inscription complet</textarea>")
    );
    let (done, doing, priority, at, note) = task_row(&app, id).await;
    assert!(!done && doing);
    assert_eq!(priority, "high");
    assert_eq!(at.as_deref(), Some("09:30"));
    assert_eq!(note, "Photocopie de la carte d'identité");
    let (space, due): (i64, Option<String>) =
        sqlx::query_as("SELECT space_id, due_date FROM tasks WHERE id = ?")
            .bind(id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!((space, due.as_deref()), (entreprise, Some(date.as_str())));
    assert!(page.body.contains("value=\"09:30\""));
    assert!(page.body.contains("<option value=\"high\" selected>"));
    assert!(page.body.contains("<option value=\"doing\" selected>"));

    // Une heure sans jour : la page revient avec le message et la saisie.
    let refused = alice
        .post(
            &url,
            &[
                ("title", "Nouveau titre"),
                ("space_id", &entreprise_id),
                ("due_date", ""),
                ("due_time", "10:00"),
                ("priority", "low"),
                ("note", "Ma note tapée"),
                ("status", "todo"),
            ],
        )
        .await;
    assert_eq!(refused.status, StatusCode::OK);
    let jour = between(&refused.body, " name=\"due_date\"", "</label>").unwrap();
    assert!(jour.contains("aria-invalid=\"true\"") && jour.contains("Une heure demande un jour"));
    assert!(refused.body.contains("Ma note tapée"));
    assert!(refused.body.contains(">Nouveau titre</textarea>"));
    assert_eq!(task_row(&app, id).await.2, "high", "rien n'a changé");

    // Une valeur inconnue (formulaire trafiqué) : 400.
    let forged = alice
        .post(
            &url,
            &[
                ("title", "x"),
                ("space_id", &entreprise_id),
                ("priority", "urgente"),
                ("status", "todo"),
            ],
        )
        .await;
    assert_eq!(forged.status, StatusCode::BAD_REQUEST);

    // Retirer le jour et l'heure.
    alice
        .post(
            &url,
            &[
                ("title", "Dossier"),
                ("space_id", &entreprise_id),
                ("due_date", ""),
                ("due_time", ""),
                ("priority", "normal"),
                ("status", "done"),
            ],
        )
        .await;
    let (done, doing, _, at, note) = task_row(&app, id).await;
    assert!(done && !doing);
    assert_eq!((at, note.as_str()), (None, ""));

    // Supprimer : retour au Kanban de l'onglet.
    let gone = alice
        .with_header("x-espace", "ecole")
        .post(&format!("/tasks/{id}/delete"), &[])
        .await;
    assert_eq!(gone.location(), "/e/ecole/tasks");
    assert_eq!(alice.get(&url).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn sous_taches() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let id = add_task(&app, ecole, "Préparer l'exposé", None).await;

    for title in ["Plan", "Diapos", "   "] {
        let added = alice
            .post(&format!("/tasks/{id}/items"), &[("title", title)])
            .await;
        assert_eq!(added.status, StatusCode::SEE_OTHER);
    }
    let items: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, title FROM task_items WHERE task_id = ? ORDER BY position")
            .bind(id)
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(
        items.iter().map(|i| i.1.as_str()).collect::<Vec<_>>(),
        ["Plan", "Diapos"]
    );
    let plan = items[0].0;
    alice
        .post(&format!("/tasks/{id}/items/{plan}/toggle"), &[])
        .await;

    let page = alice.get(&format!("/tasks/{id}")).await;
    assert!(page.body.contains("<span class=\"chip-count\">1/2</span>"));
    let board = alice.get("/e/ecole/tasks").await;
    assert!(column(&board.body, "todo").contains("1/2"));

    let removed = alice
        .post(&format!("/tasks/{id}/items/{plan}/delete"), &[])
        .await;
    assert_eq!(removed.status, StatusCode::SEE_OTHER);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM task_items")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(left, 1);

    // 50 au plus.
    for n in 0..60 {
        alice
            .post(
                &format!("/tasks/{id}/items"),
                &[("title", &format!("Étape {n}"))],
            )
            .await;
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM task_items WHERE task_id = ?")
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(count, 50);
    let page = alice.get(&format!("/tasks/{id}")).await;
    assert!(page.body.contains("50 sous-tâches au plus."));

    // Supprimer la tâche emporte ses sous-tâches.
    alice.post(&format!("/tasks/{id}/delete"), &[]).await;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM task_items")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn un_autre_compte_ne_voit_ni_ne_change() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let id = add_task(&app, ecole, "Secret d'Alice", None).await;
    alice
        .post(&format!("/tasks/{id}/items"), &[("title", "Étape secrète")])
        .await;
    let item: i64 = sqlx::query_scalar("SELECT id FROM task_items")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let bob_space = app.space_id(BOB, "ecole").await;
    let bob_task: i64 = {
        let user = app.user_id(BOB).await;
        sqlx::query_scalar(
            "INSERT INTO tasks (user_id, space_id, title, created_at) VALUES (?, ?, 'À Bob', 0) RETURNING id",
        )
        .bind(user)
        .bind(bob_space)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
    };
    let bob_space = bob_space.to_string();

    assert_eq!(
        bob.get(&format!("/tasks/{id}")).await.status,
        StatusCode::NOT_FOUND
    );
    for path in [
        format!("/tasks/{id}/items"),
        format!("/tasks/{id}/items/{item}/toggle"),
        format!("/tasks/{id}/items/{item}/delete"),
        format!("/tasks/{id}/delete"),
        // Sa propre tâche ne lui ouvre pas la sous-tâche d'Alice.
        format!("/tasks/{bob_task}/items/{item}/toggle"),
        format!("/tasks/{bob_task}/items/{item}/delete"),
    ] {
        let response = bob.post(&path, &[("title", "Intrus")]).await;
        assert_eq!(response.status, StatusCode::NOT_FOUND, "{path}");
    }
    assert_eq!(
        set_status(&mut bob, id, "done").await.status,
        StatusCode::NOT_FOUND
    );
    let saved = bob
        .post(
            &format!("/tasks/{id}"),
            &[
                ("title", "Volé"),
                ("space_id", &bob_space),
                ("priority", "high"),
                ("status", "done"),
            ],
        )
        .await;
    assert_eq!(saved.status, StatusCode::NOT_FOUND);
    let board = bob.get("/e/perso/tasks").await;
    assert!(!board.body.contains("Secret d"));

    let (done, doing, priority, ..) = task_row(&app, id).await;
    assert!(!done && !doing);
    assert_eq!(priority, "normal");
    let item_done: bool = sqlx::query_scalar("SELECT done FROM task_items WHERE id = ?")
        .bind(item)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert!(!item_done);
}

#[tokio::test]
async fn un_outil_masque_ramene_a_l_accueil() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let page = alice.get("/e/ecole/").await;
    assert!(page.body.contains("data-key=\"g t\""));
    alice
        .post(&format!("/settings/spaces/{ecole}/tools/tasks"), &[])
        .await;
    let back = alice.get("/e/ecole/tasks").await;
    assert_eq!(back.status, StatusCode::SEE_OTHER);
    assert_eq!(back.location(), "/e/ecole/");
    // Masquer n'est pas une permission : le Kanban de Perso reste là.
    assert_eq!(alice.get("/e/perso/tasks").await.status, StatusCode::OK);
}

#[tokio::test]
async fn l_api_lit_et_change_les_nouveaux_champs() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;

    let (status, task) = app
        .api(
            Method::POST,
            "/api/v1/tasks",
            Some(json!({
                "title": "Appeler le garage",
                "space": "entreprise",
                "due_date": "2026-12-10",
                "due_time": "8:15",
                "priority": "high",
                "note": "Demander le devis",
            })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{task}");
    assert_eq!(task["status"], "todo");
    assert_eq!(task["due_time"], "08:15");
    assert_eq!(task["priority"], "high");
    assert_eq!(task["note"], "Demander le devis");
    assert_eq!(task["items"], json!([]));
    let id = task["id"].as_i64().unwrap();
    let path = format!("/api/v1/tasks/{id}");

    let (_, task) = app
        .api(Method::PATCH, &path, Some(json!({ "status": "doing" })), T)
        .await;
    assert_eq!(
        (task["status"].as_str(), task["done"].as_bool()),
        (Some("doing"), Some(false))
    );
    let (_, list) = app
        .api(Method::GET, "/api/v1/tasks?status=doing", None, T)
        .await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    let (_, list) = app
        .api(Method::GET, "/api/v1/tasks?status=todo", None, T)
        .await;
    assert_eq!(list.as_array().unwrap().len(), 0);

    // done coche, et la tâche quitte « en cours ».
    let (_, task) = app
        .api(Method::PATCH, &path, Some(json!({ "done": true })), T)
        .await;
    assert_eq!(task["status"], "done");
    let (status, body) = app
        .api(
            Method::PATCH,
            &path,
            Some(json!({ "done": false, "status": "doing" })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    // Retirer l'heure ; une heure sur une tâche sans jour est refusée.
    let (_, task) = app
        .api(Method::PATCH, &path, Some(json!({ "due_time": "" })), T)
        .await;
    assert_eq!(task["due_time"], Value::Null);
    sqlx::query("UPDATE tasks SET due_date = NULL WHERE id = ?")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let (status, body) = app
        .api(
            Method::PATCH,
            &path,
            Some(json!({ "due_time": "14:00" })),
            T,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    for bad in [
        json!({ "priority": "urgente" }),
        json!({ "status": "bloquee" }),
        json!({ "due_time": "25:00" }),
        json!({ "note": "x".repeat(4001) }),
    ] {
        let (status, _) = app.api(Method::PATCH, &path, Some(bad.clone()), T).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }

    // Les sous-tâches se lisent.
    sqlx::query(
        "INSERT INTO task_items (task_id, title, done, position) VALUES (?, 'Devis', 1, 0)",
    )
    .bind(id)
    .execute(&app.state.db)
    .await
    .unwrap();
    let (_, task) = app.api(Method::GET, &path, None, T).await;
    assert_eq!(task["items"][0]["title"], "Devis");
    assert_eq!(task["items"][0]["done"], true);
    let (_, list) = app
        .api(Method::GET, "/api/v1/tasks?status=all", None, T)
        .await;
    assert_eq!(list[0]["items"][0]["title"], "Devis");
}

#[tokio::test]
async fn le_connecteur_change_la_colonne() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    // Le connecteur n'accepte que les jetons personnels (Réglages › Connexions).
    let created = alice
        .post("/settings/tokens", &[("name", "Claude"), ("duree", "90")])
        .await;
    let token = between(
        &created.body,
        "id=\"new-token\" type=\"text\" value=\"",
        "\"",
    )
    .expect("jeton affiché")
    .to_string();
    let token = token.as_str();
    let ecole = app.space_id(ALICE, "ecole").await;
    let id = add_task(&app, ecole, "Ranger le casier", None).await;

    let rpc = |name: &'static str, arguments: Value| {
        let app = &app;
        async move {
            let t = Some(token);
            let (status, body) = app
                .api(
                    Method::POST,
                    "/mcp",
                    Some(json!({
                        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                        "params": { "name": name, "arguments": arguments },
                    })),
                    t,
                )
                .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["result"]["isError"], false, "{body}");
            serde_json::from_str::<Value>(body["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap()
        }
    };

    let task = rpc(
        "modifier_tache",
        json!({ "id": id, "status": "doing", "priority": "low", "due_date": "2026-12-12", "due_time": "18:00" }),
    )
    .await;
    assert_eq!(task["status"], "doing");
    assert_eq!(task["priority"], "low");
    assert_eq!(task["due_time"], "18:00");
    let list = rpc("lister_taches", json!({ "status": "doing" })).await;
    assert_eq!(list[0]["title"], "Ranger le casier");
    let made = rpc(
        "creer_tache",
        json!({ "title": "Nouvelle", "space": "ecole", "priority": "high", "note": "Vite" }),
    )
    .await;
    assert_eq!(
        (made["priority"].as_str(), made["note"].as_str()),
        (Some("high"), Some("Vite"))
    );
}

// ---------------------------------------------------------------------
// Lot 3 : tâches récurrentes
// ---------------------------------------------------------------------

/// (id, échéance, faite) des tâches de ce titre, dans l'ordre de création.
async fn copies(app: &TestApp, title: &str) -> Vec<(i64, Option<String>, bool)> {
    sqlx::query_as("SELECT id, due_date, done FROM tasks WHERE title = ? ORDER BY id")
        .bind(title)
        .fetch_all(&app.state.db)
        .await
        .unwrap()
}

/// Enregistre le détail d'une tâche avec une règle de répétition.
async fn save_repeat(
    client: &mut Client,
    id: i64,
    space: i64,
    due: &str,
    repeat: &str,
    extra: &[(&str, &str)],
) -> crate::common::TestResponse {
    let space = space.to_string();
    let mut form: Vec<(&str, &str)> = vec![
        ("title", "Arroser les plantes"),
        ("space_id", &space),
        ("due_date", due),
        ("due_time", "08:00"),
        ("priority", "high"),
        ("note", "Le ficus aussi"),
        ("status", "todo"),
        ("repeat", repeat),
    ];
    form.extend_from_slice(extra);
    client.post(&format!("/tasks/{id}"), &form).await
}

#[tokio::test]
async fn cocher_une_tache_recurrente_cree_la_suivante_une_fois() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let perso = app.space_id(ALICE, "perso").await;
    let id = add_task(&app, perso, "Arroser les plantes", None).await;
    let today = day(0);
    save_repeat(&mut alice, id, perso, &today, "daily", &[]).await;
    alice
        .post(&format!("/tasks/{id}/items"), &[("title", "Salon")])
        .await;
    let item: i64 = sqlx::query_scalar("SELECT id FROM task_items WHERE task_id = ?")
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    alice
        .post(&format!("/tasks/{id}/items/{item}/toggle"), &[])
        .await;

    // Cochée (glisser vers Fait) : elle reste cochée, la suivante est demain,
    // avec la même note, priorité, heure, règle, et ses sous-tâches décochées.
    set_status(&mut alice, id, "done").await;
    let list = copies(&app, "Arroser les plantes").await;
    assert_eq!(list.len(), 2, "{list:?}");
    assert_eq!(list[0], (id, Some(today.clone()), true));
    let next = list[1].0;
    assert_eq!(list[1], (next, Some(day(1)), false));
    let (done, doing, priority, at, note) = task_row(&app, next).await;
    assert!(!done && !doing);
    assert_eq!(
        (priority.as_str(), at.as_deref(), note.as_str()),
        ("high", Some("08:00"), "Le ficus aussi")
    );
    let (repeat, items): (Option<String>, String) = sqlx::query_as(
        "SELECT repeat, (SELECT group_concat(title || ':' || done) FROM task_items WHERE task_id = tasks.id) FROM tasks WHERE id = ?",
    )
    .bind(next)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        (repeat.as_deref(), items.as_str()),
        (Some("daily"), "Salon:0")
    );
    let board = alice.get("/e/perso/tasks").await;
    assert!(column(&board.body, "todo").contains("chaque jour"));

    // Cochée deux fois : pas de doublon.
    set_status(&mut alice, id, "done").await;
    alice
        .post(&format!("/tasks/{id}/status"), &[("status", "done")])
        .await;
    assert_eq!(copies(&app, "Arroser les plantes").await.len(), 2);

    // Décochée : la suivante, intacte, disparaît ; recochée, elle revient.
    set_status(&mut alice, id, "todo").await;
    assert_eq!(copies(&app, "Arroser les plantes").await.len(), 1);
    alice.post(&format!("/tasks/{id}/toggle"), &[]).await;
    let list = copies(&app, "Arroser les plantes").await;
    assert_eq!(list.len(), 2, "le widget coche aussi");
    let next = list[1].0;

    // Une suivante qu'on a touchée reste quand on décoche, et recocher ne
    // la double pas.
    sqlx::query("UPDATE tasks SET note = 'Et le cactus' WHERE id = ?")
        .bind(next)
        .execute(&app.state.db)
        .await
        .unwrap();
    alice.post(&format!("/tasks/{id}/toggle"), &[]).await;
    assert_eq!(copies(&app, "Arroser les plantes").await.len(), 2);
    alice.post(&format!("/tasks/{id}/toggle"), &[]).await;
    assert_eq!(copies(&app, "Arroser les plantes").await.len(), 2);

    // Une sous-tâche cochée compte aussi comme touchée.
    let other = add_task(&app, perso, "Sortir les poubelles", Some(&today)).await;
    sqlx::query("UPDATE tasks SET repeat = 'weekly:1,4' WHERE id = ?")
        .bind(other)
        .execute(&app.state.db)
        .await
        .unwrap();
    alice
        .post(&format!("/tasks/{other}/items"), &[("title", "Verre")])
        .await;
    set_status(&mut alice, other, "done").await;
    let follow: i64 = copies(&app, "Sortir les poubelles").await[1].0;
    sqlx::query("UPDATE task_items SET done = 1 WHERE task_id = ?")
        .bind(follow)
        .execute(&app.state.db)
        .await
        .unwrap();
    set_status(&mut alice, other, "todo").await;
    assert_eq!(copies(&app, "Sortir les poubelles").await.len(), 2);
}

#[tokio::test]
async fn chaque_regle_au_bon_jour() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    // 4 décembre 2026 : un vendredi.
    let cases = [
        ("daily", "2026-12-04", "2026-12-05"),
        ("weekdays", "2026-12-04", "2026-12-07"),
        ("weekly:1,3", "2026-12-04", "2026-12-07"),
        ("weekly:1,3", "2026-12-07", "2026-12-09"),
        ("weekly", "2026-12-04", "2026-12-11"),
        ("monthly", "2027-01-31", "2027-02-28"),
        ("monthly:31", "2027-02-28", "2027-03-31"),
        ("monthly", "2026-12-15", "2027-01-15"),
    ];
    for (n, (rule, due, expected)) in cases.iter().enumerate() {
        let title = format!("Règle {n}");
        let (status, task) = app
            .api(
                Method::POST,
                "/api/v1/tasks",
                Some(json!({ "title": title, "space": "perso", "due_date": due, "repeat": rule })),
                T,
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{task}");
        let id = task["id"].as_i64().unwrap();
        let (_, done) = app
            .api(
                Method::PATCH,
                &format!("/api/v1/tasks/{id}"),
                Some(json!({ "done": true })),
                T,
            )
            .await;
        assert_eq!(done["status"], "done");
        let list = copies(&app, &title).await;
        assert_eq!(list.len(), 2, "{rule}");
        assert_eq!(list[1].1.as_deref(), Some(*expected), "{rule} après {due}");
    }

    // Sans échéance : après aujourd'hui.
    let perso = app.space_id(ALICE, "perso").await;
    let id = add_task(&app, perso, "Sans date", None).await;
    sqlx::query("UPDATE tasks SET repeat = 'daily' WHERE id = ?")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    app.api(
        Method::PATCH,
        &format!("/api/v1/tasks/{id}"),
        Some(json!({ "status": "done" })),
        T,
    )
    .await;
    assert_eq!(copies(&app, "Sans date").await[1].1, Some(day(1)));
    // Et la décocher par l'API retire la suivante.
    app.api(
        Method::PATCH,
        &format!("/api/v1/tasks/{id}"),
        Some(json!({ "done": false })),
        T,
    )
    .await;
    assert_eq!(copies(&app, "Sans date").await.len(), 1);

    // Ce que l'API lit et refuse.
    let (_, task) = app
        .api(Method::GET, &format!("/api/v1/tasks/{id}"), None, T)
        .await;
    assert_eq!(task["repeat"], "daily");
    for bad in ["yearly", "weekly:8", "monthly:32"] {
        let (status, body) = app
            .api(
                Method::PATCH,
                &format!("/api/v1/tasks/{id}"),
                Some(json!({ "repeat": bad })),
                T,
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad} {body}");
    }
    let (_, task) = app
        .api(
            Method::PATCH,
            &format!("/api/v1/tasks/{id}"),
            Some(json!({ "repeat": "" })),
            T,
        )
        .await;
    assert_eq!(task["repeat"], Value::Null);
}

#[tokio::test]
async fn le_detail_regle_la_repetition() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let perso = app.space_id(ALICE, "perso").await;
    let id = add_task(&app, perso, "Arroser les plantes", None).await;
    let stored = |app: &TestApp| {
        let db = app.state.db.clone();
        async move {
            sqlx::query_scalar::<_, Option<String>>("SELECT repeat FROM tasks WHERE id = ?")
                .bind(id)
                .fetch_one(&db)
                .await
                .unwrap()
        }
    };

    // Chaque semaine, lundi et jeudi.
    save_repeat(
        &mut alice,
        id,
        perso,
        "2026-12-04",
        "weekly",
        &[("d1", "on"), ("d4", "on")],
    )
    .await;
    assert_eq!(stored(&app).await.as_deref(), Some("weekly:1,4"));
    let page = alice.get(&format!("/tasks/{id}")).await;
    assert!(page.body.contains("<option value=\"weekly\" selected>"));
    assert!(page.body.contains("name=\"d1\" checked"));
    assert!(page.body.contains("name=\"d4\" checked"));
    assert!(!page.body.contains("name=\"d2\" checked"));
    // Sans case : le jour de l'échéance (un vendredi).
    save_repeat(&mut alice, id, perso, "2026-12-04", "weekly", &[]).await;
    assert_eq!(stored(&app).await.as_deref(), Some("weekly:5"));
    // Chaque mois : le jour de l'échéance, affiché dans le choix.
    save_repeat(&mut alice, id, perso, "2027-01-31", "monthly", &[]).await;
    assert_eq!(stored(&app).await.as_deref(), Some("monthly:31"));
    let page = alice.get(&format!("/tasks/{id}")).await;
    assert!(page.body.contains("Chaque mois (le 31)"));
    // Un choix inconnu (formulaire trafiqué) : 400.
    let forged = save_repeat(&mut alice, id, perso, "2027-01-31", "yearly", &[]).await;
    assert_eq!(forged.status, StatusCode::BAD_REQUEST);

    // Ne plus répéter ne supprime rien : ni la tâche cochée, ni la suivante.
    set_status(&mut alice, id, "done").await;
    assert_eq!(copies(&app, "Arroser les plantes").await.len(), 2);
    let space = perso.to_string();
    alice
        .post(
            &format!("/tasks/{id}"),
            &[
                ("title", "Arroser les plantes"),
                ("space_id", &space),
                ("due_date", "2027-01-31"),
                ("priority", "high"),
                ("status", "done"),
                ("repeat", ""),
            ],
        )
        .await;
    assert_eq!(stored(&app).await, None);
    assert_eq!(copies(&app, "Arroser les plantes").await.len(), 2);
}

#[tokio::test]
async fn bob_ne_deplace_pas_la_tache_d_alice_et_alice_ne_vise_pas_l_espace_de_bob() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let id = add_task(&app, ecole, "Secret d'Alice", None).await;
    let bob_space = app.space_id(BOB, "perso").await.to_string();
    let space_of = |id: i64| {
        let db = app.state.db.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT space_id FROM tasks WHERE id = ?")
                .bind(id)
                .fetch_one(&db)
                .await
                .unwrap()
        }
    };

    let response = bob
        .post(&format!("/tasks/{id}/move"), &[("space_id", &bob_space)])
        .await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
    assert_eq!(space_of(id).await, ecole, "la tâche n'a pas bougé");

    // Un espace qui n'est pas le sien n'est pas une destination.
    let response = alice
        .post(&format!("/tasks/{id}/move"), &[("space_id", &bob_space)])
        .await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
    assert_eq!(space_of(id).await, ecole);
}

/// Le statut que montre la fiche de la tâche à ce compte.
async fn statut(client: &mut Client, id: i64) -> &'static str {
    let page = client.get(&format!("/tasks/{id}")).await.body;
    ["todo", "doing", "done"]
        .into_iter()
        .find(|s| page.contains(&format!("<option value=\"{s}\" selected>")))
        .expect("un statut")
}

/// Dans le groupe de la classe, chacun a sa coche ; dans un autre groupe, et
/// pour une tâche qui se répète, elle est commune.
#[tokio::test]
async fn a_chacun_sa_coche_dans_le_groupe_de_la_classe() {
    let app = TestApp::new().await;
    let (mut alice, mut bob) = (app.logged_in(ALICE).await, app.logged_in(BOB).await);
    let db = &app.state.db;
    let classe = app.space_id(ALICE, "ecole").await;
    let slug = app.share_space(ALICE, "ecole", BOB).await;
    let id = add_task(&app, classe, "Rendre le TP", Some(&day(0))).await;
    let etape: i64 = sqlx::query_scalar(
        "INSERT INTO task_items (task_id, title, position) VALUES (?, 'Schéma', 0) RETURNING id",
    )
    .bind(id)
    .fetch_one(db)
    .await
    .unwrap();

    // Un groupe ordinaire : une coche pour tous, et Survol le dit.
    let r = alice.post(&format!("/tasks/{id}/toggle"), &[]).await;
    let dit = r.headers["x-coche"].to_str().unwrap().to_string();
    assert!(dit.starts_with("Fait+pour+tout+le+groupe"), "{dit}");
    assert_eq!(statut(&mut bob, id).await, "done");
    let r = alice.post(&format!("/tasks/{id}/toggle"), &[]).await;
    assert!(!r.headers.contains_key("x-coche"));
    set_status(&mut alice, id, "done").await;
    let page = alice.get("/e/ecole/tasks").await.body;
    assert!(page.contains("Fait pour tout le groupe") && page.contains("status?vers=todo"));
    alice
        .post(
            &format!("/tasks/{id}/status?vers=todo"),
            &[("next", "/tasks")],
        )
        .await;
    assert_eq!(statut(&mut bob, id).await, "todo");

    // Il devient celui de la classe.
    sqlx::query("INSERT INTO organisations (nom, created_at, groupe_id) VALUES ('École', 0, ?)")
        .bind(classe)
        .execute(db)
        .await
        .unwrap();
    let r = alice.post(&format!("/tasks/{id}/toggle"), &[]).await;
    assert_eq!(r.headers["x-coche"], "C%27est+fait.");
    alice
        .post(&format!("/tasks/{id}/items/{etape}/toggle"), &[])
        .await;
    assert_eq!(statut(&mut alice, id).await, "done");
    assert_eq!(statut(&mut bob, id).await, "todo");
    let fiche = |page: String| (page.contains("1/1"), page.contains("chacun a la sienne"));
    assert_eq!(
        fiche(alice.get(&format!("/tasks/{id}")).await.body),
        (true, true)
    );
    assert_eq!(
        fiche(bob.get(&format!("/tasks/{id}")).await.body),
        (false, true)
    );
    let tableau = bob.get(&format!("/e/{slug}/tasks")).await.body;
    assert!(column(&tableau, "todo").contains("Rendre le TP"));
    assert!(
        bob.get("/widgets/tasks")
            .await
            .body
            .contains("aria-checked=\"false\"")
    );
    set_status(&mut bob, id, "doing").await;
    assert_eq!(statut(&mut bob, id).await, "doing");
    assert_eq!(statut(&mut alice, id).await, "done");
    // Décochée puis recochée : la sienne seule change.
    set_status(&mut alice, id, "todo").await;
    assert_eq!(statut(&mut alice, id).await, "todo");
    assert_eq!(statut(&mut bob, id).await, "doing");
    set_status(&mut alice, id, "done").await;

    // Une tâche qui se répète reste commune : la cocher crée la suivante.
    let cours = add_task(&app, classe, "Relire le cours", Some(&day(0))).await;
    sqlx::query("UPDATE tasks SET repeat = 'daily' WHERE id = ?")
        .bind(cours)
        .execute(db)
        .await
        .unwrap();
    set_status(&mut bob, cours, "done").await;
    assert_eq!(statut(&mut alice, cours).await, "done");
    let suivantes: i64 =
        sqlx::query_scalar("SELECT count(*) FROM tasks WHERE title = 'Relire le cours'")
            .fetch_one(db)
            .await
            .unwrap();
    assert_eq!(suivantes, 2);

    // Sortie du groupe, elle garde l'état de qui la déplace ; revenue, il est à lui seul.
    let entreprise = app.space_id(ALICE, "entreprise").await;
    let vers = |espace: i64| [("space_id", espace.to_string())];
    let [(champ, valeur)] = vers(entreprise);
    alice
        .post(&format!("/tasks/{id}/move"), &[(champ, &valeur)])
        .await;
    assert!(task_row(&app, id).await.0);
    let restes: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM coches) + (SELECT count(*) FROM coches_etapes)",
    )
    .fetch_one(db)
    .await
    .unwrap();
    assert_eq!(restes, 0);
    let [(champ, valeur)] = vers(classe);
    alice
        .post(&format!("/tasks/{id}/move"), &[(champ, &valeur)])
        .await;
    assert!(!task_row(&app, id).await.0);
    assert_eq!(statut(&mut alice, id).await, "done");
    assert_eq!(statut(&mut bob, id).await, "todo");

    // Le compte supprimé emporte ses coches.
    sqlx::query("DELETE FROM users WHERE email = ?")
        .bind(BOB)
        .execute(db)
        .await
        .unwrap();
    let de_bob: i64 = sqlx::query_scalar("SELECT count(*) FROM coches WHERE etat = 'doing'")
        .fetch_one(db)
        .await
        .unwrap();
    assert_eq!(de_bob, 0);
}

/// « Rendre le TP vendredi » sans date choisie : celle du titre.
#[tokio::test]
async fn l_ajout_rapide_lit_le_jour_du_titre() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await.to_string();
    for (titre, choisie, attendue) in [
        ("Rendre le TP demain", String::new(), Some(day(1))),
        ("Rendre le TP demain", day(4), Some(day(4))),
        ("Demain, on verra", String::new(), None),
    ] {
        alice
            .post(
                "/tasks/quick",
                &[
                    ("title", titre),
                    ("space_id", &ecole),
                    ("due_date", &choisie),
                ],
            )
            .await;
        let (dite,): (Option<String>,) =
            sqlx::query_as("SELECT due_date FROM tasks ORDER BY id DESC LIMIT 1")
                .fetch_one(&app.state.db)
                .await
                .unwrap();
        assert_eq!(dite, attendue, "{titre}");
    }
}
