//! Agenda et tâches (SPEC, « Réglages en menus », lot 3) : tâches cochées,
//! heures de la grille, semaine de 5 ou 7 jours.

use crate::common::{ALICE, API_TOKEN, Client, TestApp};
use axum::http::{Method, StatusCode};
use chrono::{Duration, NaiveDate};
use dashu::time;
use serde_json::json;

async fn save(
    alice: &mut Client,
    done: &str,
    week: &str,
    start: &str,
    end: &str,
) -> crate::common::TestResponse {
    alice
        .post(
            "/settings/agenda/affichage",
            &[
                ("done_tasks", done),
                ("week", week),
                ("start_hour", start),
                ("end_hour", end),
            ],
        )
        .await
}

async fn row(app: &TestApp) -> (String, String, Option<i64>, Option<i64>) {
    sqlx::query_as(
        "SELECT done_tasks, cal_week, cal_start_hour, cal_end_hour FROM users WHERE email = ?",
    )
    .bind(ALICE)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

/// Un événement de dashu dans Perso, de `from` à `to` heures (heure de Paris).
async fn event(app: &TestApp, title: &str, day: NaiveDate, from: i64, to: i64) {
    let user = app.user_id(ALICE).await;
    let space = app.space_id(ALICE, "perso").await;
    let start = time::day_start(day);
    sqlx::query(
        "INSERT INTO events (user_id, space_id, title, starts_at, ends_at, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(user)
    .bind(space)
    .bind(title)
    .bind(start + from * 3600)
    .bind(start + to * 3600)
    .bind(start)
    .bind(start)
    .execute(&app.state.db)
    .await
    .unwrap();
}

#[tokio::test]
async fn les_taches_cochees_suivent_le_reglage() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    for title in ["Cochée aujourd'hui", "Cochée hier", "À faire"] {
        alice.post("/tasks", &[("title", title)]).await;
    }
    let now = time::now();
    let midnight = time::day_start(time::paris_date(now));
    for (title, done_at) in [
        ("Cochée aujourd'hui", now),
        ("Cochée hier", midnight - 3600),
    ] {
        sqlx::query("UPDATE tasks SET done = 1, done_at = ? WHERE title = ?")
            .bind(done_at)
            .bind(title)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    let shown = |body: &str| {
        ["Cochée aujourd&#39;hui", "Cochée hier", "À faire"]
            .map(|t| body.contains(t) || body.contains(&t.replace("&#39;", "'")))
    };

    // Par défaut : jusqu'à minuit, comme avant.
    assert_eq!(row(&app).await.0, "midnight");
    let widget = alice.get_fragment("/widgets/tasks").await;
    assert_eq!(shown(&widget.body), [true, false, true]);

    // Tout de suite : plus aucune tâche cochée.
    assert_eq!(
        save(&mut alice, "now", "auto", "", "").await.status,
        StatusCode::SEE_OTHER
    );
    let widget = alice.get_fragment("/widgets/tasks").await;
    assert_eq!(shown(&widget.body), [false, false, true]);

    // Jamais : même celle d'hier reste, barrée, en bas.
    save(&mut alice, "never", "auto", "", "").await;
    let widget = alice.get_fragment("/widgets/tasks").await;
    assert_eq!(shown(&widget.body), [true, true, true]);
    assert!(widget.body.find("À faire") < widget.body.find("Cochée hier"));
}

#[tokio::test]
async fn semaine_de_cinq_ou_sept_jours() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let monday = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
    let page = "/calendar?view=week&date=2026-12-07";

    // Rien le week-end : 5 jours en automatique, 7 si on le demande.
    event(&app, "Cours", monday + Duration::days(1), 9, 10).await;
    assert!(alice.get(page).await.body.contains("class=\"cal cal-d5\""));
    save(&mut alice, "midnight", "7", "", "").await;
    assert!(alice.get(page).await.body.contains("class=\"cal cal-d7\""));

    // Un événement le samedi : 7 jours en automatique ; en 5 jours, il
    // n'est pas perdu, la grille le signale et mène au samedi.
    event(&app, "Match", monday + Duration::days(5), 10, 12).await;
    save(&mut alice, "midnight", "auto", "", "").await;
    assert!(alice.get(page).await.body.contains("class=\"cal cal-d7\""));
    save(&mut alice, "midnight", "5", "", "").await;
    let body = alice.get(page).await.body;
    assert!(body.contains("class=\"cal cal-d5\""));
    assert!(!body.contains(">Match<"));
    let note =
        crate::common::between(&body, "<p class=\"cal-weekend muted\">", "</p>").expect("mention");
    assert!(note.contains("date=2026-12-12"), "{note}");
    assert!(note.contains(">+ 1 ce week-end</a>"), "{note}");
    // La page du samedi le montre.
    assert!(
        alice
            .get("/calendar?view=day&date=2026-12-12")
            .await
            .body
            .contains("Match")
    );
}

#[tokio::test]
async fn le_widget_calendrier_suit_la_semaine() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let monday = time::monday_of(time::paris_date(time::now()));
    event(&app, "Match", monday + Duration::days(5), 10, 12).await;
    let widget = alice.get_fragment("/widgets/calendar?w=4&h=3").await;
    assert!(widget.body.contains("class=\"cal cal-d7\""));
    save(&mut alice, "midnight", "5", "", "").await;
    let widget = alice.get_fragment("/widgets/calendar?w=4&h=3").await;
    assert!(widget.body.contains("class=\"cal cal-d5\""));
    assert!(widget.body.contains("+ 1 ce week-end"));
}

#[tokio::test]
async fn les_heures_de_la_grille_ne_cachent_rien() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = "/calendar?view=week&date=2026-12-07";
    let monday = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
    event(&app, "Cours", monday + Duration::days(1), 9, 10).await;
    // Automatique : 8 h à 18 h.
    assert!(
        alice
            .get(page)
            .await
            .body
            .contains("data-first-hour=\"8\" data-hours=\"10\"")
    );
    save(&mut alice, "midnight", "auto", "7", "20").await;
    assert_eq!(row(&app).await.2, Some(7));
    assert!(
        alice
            .get(page)
            .await
            .body
            .contains("data-first-hour=\"7\" data-hours=\"13\"")
    );
    // Un cours à 6 h, avant la grille réglée : elle s'élargit.
    event(&app, "Tôt", monday, 6, 7).await;
    assert!(
        alice
            .get(page)
            .await
            .body
            .contains("data-first-hour=\"6\" data-hours=\"14\"")
    );
    // La vue Jour suit aussi le réglage ; le cours est le 8 décembre.
    let day = "/calendar?view=day&date=2026-12-08";
    let body = alice.get(day).await.body;
    assert!(body.contains("data-first-hour=\"7\" data-hours=\"13\""));
    // Retour à automatique : le Jour se resserre, et une journée de 7 h ou
    // plus passe en haut avec ses heures. La Semaine ne change pas.
    save(&mut alice, "midnight", "auto", "", "").await;
    event(&app, "Formation", monday + Duration::days(1), 9, 17).await;
    let body = alice.get(day).await.body;
    assert!(body.contains("data-first-hour=\"7\" data-hours=\"6\""));
    assert!(body.contains("<span class=\"cal-allday-h\">09:00 – 17:00</span>"));
    assert!(!alice.get(page).await.body.contains("cal-allday-h"));
    assert_eq!(
        row(&app).await,
        ("midnight".into(), "auto".into(), None, None)
    );
}

#[tokio::test]
async fn les_saisies_refusees_ne_changent_rien() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let before = row(&app).await;
    // Début après la fin automatique (18 h) : le message, rien ne change.
    let response = save(&mut alice, "now", "5", "19", "").await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    assert_eq!(response.location(), "/settings/agenda");
    let page = alice.get("/settings/agenda").await;
    assert!(
        page.body
            .contains("La grille doit commencer avant de finir")
    );
    assert_eq!(row(&app).await, before);
    // Une valeur inconnue (formulaire trafiqué) : 400.
    for (done, week, start) in [
        ("demain", "auto", ""),
        ("now", "6", ""),
        ("now", "auto", "sept"),
    ] {
        let response = save(&mut alice, done, week, start, "").await;
        assert_eq!(
            response.status,
            StatusCode::BAD_REQUEST,
            "{done} {week} {start}"
        );
    }
    assert_eq!(row(&app).await, before);

    // La carte montre le réglage enregistré.
    save(&mut alice, "never", "7", "7", "").await;
    let page = alice.get("/settings/agenda").await;
    assert!(page.body.contains("value=\"never\" checked"));
    assert!(page.body.contains("value=\"7\" checked"));
    assert!(
        page.body
            .contains("<option value=\"7\" selected>7 h</option>")
    );
    assert!(
        page.body
            .contains("<option value=\"\" selected>Automatique (18 h)</option>")
    );
}

#[tokio::test]
async fn l_api_lit_et_change_l_agenda() {
    let app = TestApp::new().await;
    let t = Some(API_TOKEN);
    let (_, read) = app.api(Method::GET, "/api/v1/settings", None, t).await;
    assert_eq!(read["done_tasks"], "midnight");
    assert_eq!(read["calendar_week"], "auto");
    assert!(read["calendar_start_hour"].is_null());

    let (status, changed) = app
        .api(
            Method::PATCH,
            "/api/v1/settings",
            Some(
                json!({ "calendar_week": "5", "calendar_start_hour": 7, "calendar_end_hour": 20 }),
            ),
            t,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    assert_eq!(changed["calendar_week"], "5");
    assert_eq!(changed["calendar_start_hour"], 7);

    // La fin seule, avant le début qui reste : refusée.
    let (status, _) = app
        .api(
            Method::PATCH,
            "/api/v1/settings",
            Some(json!({ "calendar_end_hour": 6 })),
            t,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // null : automatique.
    let (_, changed) = app
        .api(
            Method::PATCH,
            "/api/v1/settings",
            Some(json!({ "calendar_start_hour": null, "done_tasks": "never" })),
            t,
        )
        .await;
    assert!(changed["calendar_start_hour"].is_null());
    assert_eq!(changed["calendar_end_hour"], 20);
    assert_eq!(changed["done_tasks"], "never");
}
