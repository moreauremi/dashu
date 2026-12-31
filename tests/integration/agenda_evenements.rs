//! Événements créés dans dashu et leur copie dans Google Agenda (SPEC,
//! « Événements et Google Agenda »). Google est remplacé par un faux serveur
//! local qui imite l'échange du code, l'adresse du compte et l'API Agenda, et
//! note chaque appel.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::common::{ALICE, API_TOKEN, BOB, Client, PASSWORD, TestApp, TestResponse, between};
use axum::extract::{Form, Path, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde_json::{Value, json};

/// Le jeton de rafraîchissement que donne le faux Google.
const REFRESH: &str = "1//jeton-de-rafraichissement-secret";
const CALENDAR: &str = "https://www.googleapis.com/auth/calendar.events";

#[derive(Default)]
struct Fake {
    /// (méthode, chemin, corps) de chaque appel reçu.
    calls: Vec<(String, String, Value)>,
    events: HashMap<String, Value>,
    next: u32,
    /// Google indisponible pour les créations.
    fail_inserts: bool,
}

type Shared = Arc<Mutex<Fake>>;

fn bearer(headers: &HeaderMap) -> String {
    headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string()
}

async fn token(State(fake): State<Shared>, Form(form): Form<HashMap<String, String>>) -> Response {
    fake.lock()
        .unwrap()
        .calls
        .push(("POST".into(), "/token".into(), json!(form)));
    let refused = || {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "invalid_grant" })),
        )
            .into_response()
    };
    match form.get("grant_type").map(String::as_str) {
        Some("authorization_code") => {
            // PKCE : le secret doit accompagner le code.
            if form.get("code_verifier").is_none_or(|v| v.len() < 43) {
                return refused();
            }
            let scope = match form.get("code").map(String::as_str) {
                Some("bon-code") => format!("openid email {CALENDAR}"),
                Some("sans-permission") => "openid email".into(),
                _ => return refused(),
            };
            Json(json!({
                "access_token": "acces-1", "refresh_token": REFRESH, "expires_in": 3599,
                "scope": scope, "token_type": "Bearer",
            }))
            .into_response()
        }
        Some("refresh_token") if form.get("refresh_token").map(String::as_str) == Some(REFRESH) => {
            Json(json!({ "access_token": "acces-2", "expires_in": 3599, "scope": CALENDAR, "token_type": "Bearer" }))
                .into_response()
        }
        _ => refused(),
    }
}

async fn userinfo(headers: HeaderMap) -> Response {
    if bearer(&headers) != "Bearer acces-1" {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(json!({ "email": "alice.perso@gmail.test", "email_verified": true })).into_response()
}

async fn revoke(State(fake): State<Shared>, Form(form): Form<HashMap<String, String>>) {
    fake.lock()
        .unwrap()
        .calls
        .push(("POST".into(), "/revoke".into(), json!(form)));
}

async fn insert(
    State(fake): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let mut fake = fake.lock().unwrap();
    fake.calls
        .push(("POST".into(), "/events".into(), body.clone()));
    if bearer(&headers) != "Bearer acces-2" {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if fake.fail_inserts {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    fake.next += 1;
    let id = format!("g{}", fake.next);
    fake.events.insert(id.clone(), body);
    Json(json!({ "id": id })).into_response()
}

async fn update(
    State(fake): State<Shared>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> StatusCode {
    let mut fake = fake.lock().unwrap();
    fake.calls
        .push(("PUT".into(), format!("/events/{id}"), body.clone()));
    match fake.events.get_mut(&id) {
        Some(event) => {
            *event = body;
            StatusCode::OK
        }
        None => StatusCode::NOT_FOUND,
    }
}

async fn remove(State(fake): State<Shared>, Path(id): Path<String>) -> StatusCode {
    let mut fake = fake.lock().unwrap();
    fake.calls
        .push(("DELETE".into(), format!("/events/{id}"), Value::Null));
    fake.events.remove(&id);
    StatusCode::NO_CONTENT
}

/// Lance le faux Google ; rend sa racine et son état.
async fn fake_google() -> (String, Shared) {
    let fake: Shared = Arc::default();
    let app = Router::new()
        .route("/token", post(token))
        .route("/userinfo", get(userinfo))
        .route("/revoke", post(revoke))
        .route(
            "/calendar/v3/calendars/primary/events",
            post(insert).get(liste),
        )
        .route(
            "/calendar/v3/calendars/primary/events/{id}",
            put(update).delete(remove),
        )
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), fake)
}

/// Appels reçus par le faux Google pour un chemin donné.
fn calls(fake: &Shared, method: &str, path: &str) -> Vec<Value> {
    fake.lock()
        .unwrap()
        .calls
        .iter()
        .filter(|(m, p, _)| m == method && p == path)
        .map(|(_, _, body)| body.clone())
        .collect()
}

/// Relie Google Agenda au compte de `client`, comme le ferait le navigateur.
async fn connect(client: &mut Client, base: &str, code: &str) -> TestResponse {
    connect_vers(client, base, code, "").await
}

async fn connect_vers(client: &mut Client, base: &str, code: &str, vers: &str) -> TestResponse {
    let start = client
        .get(&format!("/settings/google-calendar/connect{vers}"))
        .await;
    assert_eq!(start.status, StatusCode::SEE_OTHER);
    let location = start.location().to_string();
    assert!(location.starts_with(&format!("{base}/auth?")), "{location}");
    let url = url::Url::parse(&location).unwrap();
    let param = |name: &str| {
        url.query_pairs()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
            .unwrap_or_default()
    };
    assert!(param("scope").contains(CALENDAR));
    assert_eq!(param("access_type"), "offline");
    assert_eq!(param("code_challenge_method"), "S256");
    assert_eq!(
        param("redirect_uri"),
        "http://localhost:3000/auth/google/callback"
    );
    client
        .get(&format!(
            "/auth/google/callback?state={}&code={code}",
            param("state")
        ))
        .await
}

/// Un événement du mercredi 18 novembre 2026, 14:00 – 15:30.
async fn add_event(client: &mut Client, space: i64, title: &str, google: bool) -> TestResponse {
    let space = space.to_string();
    let mut form = vec![
        ("title", title),
        ("date", "2026-11-18"),
        ("start", "14:00"),
        ("end", "15:30"),
        ("location", "B204"),
        ("space_id", space.as_str()),
    ];
    if google {
        form.push(("google", "on"));
    }
    client.post("/calendar/events", &form).await
}

async fn event_id(app: &TestApp, title: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM events WHERE title = ?")
        .bind(title)
        .fetch_one(&app.state.db)
        .await
        .unwrap_or_else(|_| panic!("événement « {title} » absent"))
}

#[tokio::test]
async fn creer_modifier_supprimer_un_evenement() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;

    // Depuis Perso, qui réunit tous les agendas : on y reste.
    let created = add_event(&mut alice, ecole, "Réunion projet", false).await;
    assert_eq!(created.status, StatusCode::SEE_OTHER, "{}", created.body);
    assert_eq!(created.location(), "/calendar?view=week&date=2026-11-18");
    let id = event_id(&app, "Réunion projet").await;

    // Dans l'agenda de la semaine, cliquable, avec son heure et son lieu.
    let week = alice
        .get("/e/ecole/calendar?view=week&date=2026-11-18")
        .await;
    assert!(week.body.contains("<strong>Réunion projet</strong>"));
    assert!(week.body.contains("href=\"/moment?espace="));
    assert!(week.body.contains("14:00 – 15:30 · B204"));
    assert!(week.body.contains("Nouvel événement"));

    // Le formulaire s'ouvre avec ses valeurs ; on le modifie.
    let form = alice.get(&format!("/calendar/events/{id}")).await;
    assert_eq!(form.status, StatusCode::OK);
    assert!(form.body.contains(">Réunion projet</textarea>"));
    assert!(form.body.contains("value=\"14:00\""));
    let space = ecole.to_string();
    let saved = alice
        .post(
            &format!("/calendar/events/{id}"),
            &[
                ("title", "Réunion de projet"),
                ("date", "2026-11-19"),
                ("all_day", "on"),
                ("location", ""),
                ("space_id", &space),
            ],
        )
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
    // Journée entière : dans le bandeau du jeudi, comme lien.
    let week = alice
        .get("/e/ecole/calendar?view=week&date=2026-11-19")
        .await;
    assert!(week.body.contains("cal-allday is-own"));
    assert!(week.body.contains(">Réunion de projet</a>"));

    let deleted = alice
        .post(&format!("/calendar/events/{id}/delete"), &[])
        .await;
    assert_eq!(deleted.status, StatusCode::SEE_OTHER);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM events")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn un_formulaire_invalide_est_refuse() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await.to_string();
    let base = |title: &'static str, date: &'static str, start: &'static str, end: &'static str| {
        vec![
            ("title", title),
            ("date", date),
            ("start", start),
            ("end", end),
            ("space_id", ecole.as_str()),
        ]
    };
    for (form, message, champ) in [
        (
            base("  ", "2026-11-18", "14:00", "15:00"),
            "Donne un titre",
            "title",
        ),
        (
            base("Cours", "18/11/2026", "14:00", "15:00"),
            "pas une date valide",
            "date",
        ),
        (
            base("Cours", "2026-11-18", "15:00", "14:00"),
            "La fin doit venir après le début",
            "end",
        ),
        (
            base("Cours", "2026-11-18", "", "15:00"),
            "heure de début",
            "start",
        ),
    ] {
        let response = alice.post("/calendar/events", &form).await;
        assert_eq!(
            response.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{message}"
        );
        assert!(response.body.contains(message), "{message}");
        // Le message est aussi sous le champ en cause, et lui seul.
        assert_eq!(response.body.matches("aria-invalid").count(), 1);
        let faute = between(&response.body, &format!(" name=\"{champ}\""), "</label>").unwrap();
        assert!(faute.contains("aria-invalid=\"true\"") && faute.contains(message));
        // Ce qui a été tapé reste dans le formulaire.
        assert!(response.body.contains(&format!("value=\"{}\"", form[1].1)));
    }
    // Un espace d'un autre compte est refusé.
    app.logged_in(BOB).await;
    let bob_space = app.space_id(BOB, "perso").await.to_string();
    let response = alice
        .post(
            "/calendar/events",
            &[
                ("title", "Cours"),
                ("date", "2026-11-18"),
                ("start", "14:00"),
                ("end", "15:00"),
                ("space_id", &bob_space),
            ],
        )
        .await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM events")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn un_evenement_reste_a_son_auteur() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let slug = app.share_space(ALICE, "ecole", BOB).await;
    add_event(&mut alice, ecole, "Rendez-vous perso", false).await;
    let id = event_id(&app, "Rendez-vous perso").await;

    // Même membre de l'espace, Bob ne le voit pas et ne l'ouvre pas.
    let week = bob
        .get(&format!("/e/{slug}/calendar?view=week&date=2026-11-18"))
        .await;
    assert!(!week.body.contains("Rendez-vous perso"));
    assert_eq!(
        bob.get(&format!("/calendar/events/{id}")).await.status,
        StatusCode::NOT_FOUND
    );
    let response = bob
        .post(&format!("/calendar/events/{id}/delete"), &[])
        .await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);

    // Le Perso d'Alice le réunit, avec le nom de son espace.
    let perso = alice
        .get("/e/perso/calendar?view=week&date=2026-11-18")
        .await;
    assert!(perso.body.contains("Rendez-vous perso"));
    assert!(perso.body.contains(">École</b>"));

    // L'API (au nom d'Alice) le voit aussi.
    let (status, body) = app
        .api(
            Method::GET,
            "/api/v1/calendar?from=2026-11-16&to=2026-11-20",
            None,
            Some(API_TOKEN),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.to_string().contains("Rendez-vous perso"));

    // Un événement de Bob dans l'espace partagé revient dans son Perso
    // quand il le quitte.
    add_event(&mut bob, ecole, "Révision de Bob", false).await;
    let left = bob
        .post(&format!("/settings/spaces/{ecole}/leave"), &[])
        .await;
    assert_eq!(left.status, StatusCode::SEE_OTHER);
    let space: i64 =
        sqlx::query_scalar("SELECT space_id FROM events WHERE title = 'Révision de Bob'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(space, app.space_id(BOB, "perso").await);
}

#[tokio::test]
async fn sans_google_pas_de_google_agenda() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let settings = alice.get("/settings/agenda").await;
    assert!(!settings.body.contains("id=\"google-agenda\""));
    assert_eq!(
        alice.get("/settings/google-calendar/connect").await.status,
        StatusCode::NOT_FOUND
    );
    let form = alice.get("/calendar/events/new?date=2026-11-18").await;
    assert!(!form.body.contains("Google Agenda"));
}

#[tokio::test]
async fn relier_google_agenda() {
    let (base, fake) = fake_google().await;
    let app = TestApp::with_google(&base).await;
    let mut alice = app.logged_in(ALICE).await;

    // Pas encore relié : la carte propose de le faire.
    let settings = alice.get("/settings/agenda").await;
    assert!(settings.body.contains("Connecter Google Agenda"));

    // Un retour de Google qui n'est pas le nôtre ne relie rien.
    let stray = alice
        .get("/auth/google/callback?state=autre&code=bon-code")
        .await;
    assert_eq!(stray.location(), "/login?e=google");

    // Permission « agenda » décochée chez Google : refusé.
    let back = connect(&mut alice, &base, "sans-permission").await;
    assert_eq!(back.location(), "/settings/agenda");
    let page = alice.follow(back).await;
    assert!(page.body.contains("pas été accordée"));

    let back = connect(&mut alice, &base, "bon-code").await;
    assert_eq!(back.location(), "/settings/agenda");
    let page = alice.follow(back).await;
    assert!(page.body.contains("alice.perso@gmail.test"));
    assert!(page.body.contains("Déconnecter Google Agenda"));

    // L'échange du code a envoyé le secret PKCE.
    let exchange = calls(&fake, "POST", "/token")
        .into_iter()
        .find(|f| f["code"] == "bon-code")
        .unwrap();
    assert_eq!(exchange["grant_type"], "authorization_code");
    assert!(exchange["code_verifier"].as_str().unwrap().len() >= 43);

    // Le jeton est chiffré en base.
    let sealed: Vec<u8> = sqlx::query_scalar("SELECT refresh_token FROM google_accounts")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert!(
        !sealed
            .windows(REFRESH.len())
            .any(|w| w == REFRESH.as_bytes())
    );
    assert_eq!(
        dashu::calendar::google::open(&app.state, &sealed).as_deref(),
        Some(REFRESH)
    );

    // Déconnecter retire la permission chez Google et oublie le jeton.
    let out = alice
        .post("/settings/google-calendar/disconnect", &[])
        .await;
    assert_eq!(out.location(), "/settings/agenda");
    assert_eq!(calls(&fake, "POST", "/revoke")[0]["token"], REFRESH);
    let accounts: i64 = sqlx::query_scalar("SELECT count(*) FROM google_accounts")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(accounts, 0);
}

/// Suppression de compte (avis RGPD du 16 décembre 2026) : la permission
/// Google Agenda est retirée chez Google avant l'effacement du compte.
#[tokio::test]
async fn supprimer_son_compte_retire_google_agenda_chez_google() {
    let (base, fake) = fake_google().await;
    let app = TestApp::with_google(&base).await;
    let mut bob = app.logged_in(BOB).await;
    let back = connect(&mut bob, &base, "bon-code").await;
    assert_eq!(back.location(), "/settings/agenda");
    assert!(calls(&fake, "POST", "/revoke").is_empty());

    let done = bob
        .post("/settings/donnees/supprimer", &[("password", PASSWORD)])
        .await;
    assert_eq!(done.location(), "/login?compte=supprime", "{}", done.body);
    assert_eq!(calls(&fake, "POST", "/revoke")[0]["token"], REFRESH);
    let accounts: i64 = sqlx::query_scalar("SELECT count(*) FROM google_accounts")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(accounts, 0);
}

#[tokio::test]
async fn un_evenement_suit_dans_google_agenda() {
    let (base, fake) = fake_google().await;
    let app = TestApp::with_google(&base).await;
    let mut alice = app.logged_in(ALICE).await;
    let user = app.user_id(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    connect(&mut alice, &base, "bon-code").await;

    // Le formulaire propose Google Agenda, coché.
    let form = alice.get("/calendar/events/new?date=2026-11-18").await;
    assert!(
        form.body
            .contains("Aussi dans Google Agenda (alice.perso@gmail.test)")
    );
    assert!(form.body.contains("name=\"google\" checked"));

    add_event(&mut alice, ecole, "Réunion projet", true).await;
    dashu::calendar::google::push_user(&app.state, user).await;
    let inserted = calls(&fake, "POST", "/events");
    assert_eq!(inserted.len(), 1, "une seule copie créée");
    assert_eq!(inserted[0]["summary"], "Réunion projet");
    assert_eq!(inserted[0]["location"], "B204");
    assert_eq!(
        inserted[0]["start"]["dateTime"],
        "2026-11-18T14:00:00+01:00"
    );
    assert_eq!(inserted[0]["end"]["timeZone"], "Europe/Paris");
    let id = event_id(&app, "Réunion projet").await;
    let google_id: Option<String> =
        sqlx::query_scalar("SELECT google_event_id FROM events WHERE id = ?")
            .bind(id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(google_id.as_deref(), Some("g1"));
    let edit = alice.get(&format!("/calendar/events/{id}")).await;
    assert!(edit.body.contains("Dans Google Agenda"));

    // Une modification suit.
    let space = ecole.to_string();
    alice
        .post(
            &format!("/calendar/events/{id}"),
            &[
                ("title", "Réunion projet BTS"),
                ("date", "2026-11-18"),
                ("start", "16:00"),
                ("end", "17:00"),
                ("location", "C02"),
                ("space_id", &space),
                ("google", "on"),
            ],
        )
        .await;
    dashu::calendar::google::push_user(&app.state, user).await;
    let updated = calls(&fake, "PUT", "/events/g1");
    assert_eq!(updated.last().unwrap()["summary"], "Réunion projet BTS");
    assert_eq!(
        updated.last().unwrap()["start"]["dateTime"],
        "2026-11-18T16:00:00+01:00"
    );

    // Le même événement, revenu par le flux iCal de l'agenda Google, ne
    // s'affiche qu'une fois.
    sqlx::query(
        "INSERT INTO calendar_sources (id, user_id, space_id, name, ical_url, created_at)
         VALUES (50, ?, ?, 'Google', 'https://exemple.test/agenda.ics', 0)",
    )
    .bind(user)
    .bind(ecole)
    .execute(&app.state.db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO calendar_events (source_id, uid, title, location, starts_at, ends_at)
         SELECT 50, 'g1@google.com', title, location, starts_at, ends_at FROM events WHERE id = ?",
    )
    .bind(id)
    .execute(&app.state.db)
    .await
    .unwrap();
    let week = alice
        .get("/e/ecole/calendar?view=week&date=2026-11-18")
        .await;
    assert_eq!(
        week.body
            .matches("<strong>Réunion projet BTS</strong>")
            .count(),
        1
    );

    // La suppression suit.
    alice
        .post(&format!("/calendar/events/{id}/delete"), &[])
        .await;
    dashu::calendar::google::push_user(&app.state, user).await;
    assert_eq!(calls(&fake, "DELETE", "/events/g1").len(), 1);
    let pending: i64 = sqlx::query_scalar("SELECT count(*) FROM google_deletions")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(pending, 0);
}

#[tokio::test]
async fn google_indisponible_puis_reprise() {
    let (base, fake) = fake_google().await;
    let app = TestApp::with_google(&base).await;
    let mut alice = app.logged_in(ALICE).await;
    let user = app.user_id(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    connect(&mut alice, &base, "bon-code").await;

    fake.lock().unwrap().fail_inserts = true;
    add_event(&mut alice, ecole, "Oral blanc", true).await;
    dashu::calendar::google::push_user(&app.state, user).await;
    let id = event_id(&app, "Oral blanc").await;
    let (dirty, error): (i64, Option<String>) =
        sqlx::query_as("SELECT google_dirty, google_error FROM events WHERE id = ?")
            .bind(id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert!(dirty > 0, "toujours à envoyer");
    assert_eq!(error.as_deref(), Some("Google répond 503"));
    let edit = alice.get(&format!("/calendar/events/{id}")).await;
    assert!(edit.body.contains("Pas encore dans Google Agenda"));
    let settings = alice.get("/settings/agenda").await;
    assert!(
        settings
            .body
            .contains("1 événement pas encore dans Google Agenda")
    );

    // Google revient : le passage suivant l'envoie.
    fake.lock().unwrap().fail_inserts = false;
    dashu::calendar::google::push_user(&app.state, user).await;
    let (dirty, google_id): (i64, Option<String>) =
        sqlx::query_as("SELECT google_dirty, google_event_id FROM events WHERE id = ?")
            .bind(id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(dirty, 0);
    assert!(google_id.is_some());
}

/// La vue `agenda_items` (migration 0043) rend les mêmes lignes que sa
/// définition d'avant (migration 0020) : cours iCal, cours revenu de Google
/// (caché), événement supprimé (le cours reparaît), UID voisin (non caché),
/// autre compte, espace supprimé.
#[tokio::test]
async fn la_vue_de_l_agenda_rend_les_memes_lignes_qu_avant() {
    let app = TestApp::new().await;
    let _ = app.logged_in(ALICE).await;
    let _ = app.logged_in(BOB).await;
    let (alice, bob) = (app.user_id(ALICE).await, app.user_id(BOB).await);
    let (ecole, perso, entreprise) = (
        app.space_id(ALICE, "ecole").await,
        app.space_id(ALICE, "perso").await,
        app.space_id(ALICE, "entreprise").await,
    );
    let db = &app.state.db;
    for (id, user, space) in [
        (1, alice, ecole),
        (2, bob, app.space_id(BOB, "ecole").await),
    ] {
        sqlx::query("INSERT INTO calendar_sources (id, user_id, space_id, name, ical_url, created_at) VALUES (?, ?, ?, 's', 'https://e.test/a.ics', 0)")
            .bind(id).bind(user).bind(space).execute(db).await.unwrap();
    }
    // Source d'Alice dans un espace supprimé : ses cours disparaissent.
    sqlx::query("INSERT INTO calendar_sources (id, user_id, space_id, name, ical_url, created_at) VALUES (3, ?, ?, 's', 'https://e.test/b.ics', 0)")
        .bind(alice).bind(entreprise).execute(db).await.unwrap();
    sqlx::query("UPDATE spaces SET deleted_at = 1 WHERE id = ?")
        .bind(entreprise)
        .execute(db)
        .await
        .unwrap();
    // (source, uid) des cours ; l'événement Google d'Alice a l'identifiant g1.
    let cours = [
        (1, "plain-1"),        // cours ordinaire
        (1, "g1@google.com"),  // revenu de Google : caché
        (1, "g2@google.com"),  // événement supprimé de dashu : visible
        (1, "g1@GOOGLE.com"),  // casse différente : visible, comme avant
        (1, "g1"),             // sans suffixe : visible
        (1, "xg1@google.com"), // identifiant voisin : visible
        (1, "@google.com"),    // identifiant vide : visible (aucun événement '')
        (2, "g1@google.com"),  // même UID chez Bob : visible (autre compte)
        (3, "x@google.com"),   // espace supprimé : absent
    ];
    for (n, (source, uid)) in cours.into_iter().enumerate() {
        sqlx::query("INSERT INTO calendar_events (source_id, uid, title, location, starts_at, ends_at) VALUES (?, ?, ?, '', ?, ?)")
            .bind(source).bind(uid).bind(format!("{source}:{uid}")).bind(100 + n as i64).bind(200 + n as i64)
            .execute(db).await.unwrap();
    }
    for (user, space, title, google_id, at) in [
        (alice, perso, "avec Google", Some("g1"), 10),
        (alice, perso, "sans Google", None, 11),
        (alice, entreprise, "dans l'espace supprimé", Some("g3"), 12),
    ] {
        sqlx::query("INSERT INTO events (user_id, space_id, title, starts_at, ends_at, google_event_id, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, 0, 0)")
            .bind(user).bind(space).bind(title).bind(at).bind(at + 1).bind(google_id)
            .execute(db).await.unwrap();
    }

    // La définition d'avant, recopiée de la migration 0020.
    let before =
        "SELECT s.user_id, s.space_id, e.title, e.location, e.starts_at, e.ends_at, e.all_day, NULL
        FROM calendar_events e JOIN calendar_sources s ON s.id = e.source_id
        WHERE NOT EXISTS (SELECT 1 FROM events ev WHERE ev.user_id = s.user_id
            AND ev.google_event_id IS NOT NULL AND ev.google_event_id || '@google.com' = e.uid)
          AND s.space_id NOT IN (SELECT id FROM spaces WHERE deleted_at IS NOT NULL)
        UNION ALL
        SELECT user_id, space_id, title, location, starts_at, ends_at, all_day, id
        FROM events WHERE space_id NOT IN (SELECT id FROM spaces WHERE deleted_at IS NOT NULL)";
    type Row = (i64, i64, String, String, i64, i64, i64, Option<i64>);
    let old: Vec<Row> = sqlx::query_as(&format!("SELECT * FROM ({before}) ORDER BY 1, 5, 3"))
        .fetch_all(db)
        .await
        .unwrap();
    let new: Vec<Row> = sqlx::query_as("SELECT * FROM agenda_items ORDER BY 1, 5, 3")
        .fetch_all(db)
        .await
        .unwrap();
    assert_eq!(new, old);
    let titles: Vec<&str> = new.iter().map(|r| r.2.as_str()).collect();
    assert!(
        !titles.contains(&"1:g1@google.com"),
        "le cours de Google est caché"
    );
    assert!(!titles.contains(&"3:x@google.com"), "espace supprimé");
    for visible in [
        "1:g2@google.com",
        "1:g1@GOOGLE.com",
        "1:g1",
        "1:xg1@google.com",
        "1:@google.com",
        "2:g1@google.com",
        "avec Google",
        "sans Google",
    ] {
        assert!(titles.contains(&visible), "{visible} doit rester visible");
    }
    assert_eq!(
        new.len(),
        8 + 1,
        "7 cours visibles (Alice et Bob) et 2 événements"
    );
}

/// La liste de l'agenda principal : un rendez-vous, une séance d'une répétition,
/// une journée entière, sur deux pages.
async fn liste(
    State(fake): State<Shared>,
    headers: HeaderMap,
    axum::extract::Query(query): axum::extract::Query<HashMap<String, String>>,
) -> Response {
    fake.lock()
        .unwrap()
        .calls
        .push(("GET".into(), "/events".into(), json!(query)));
    if bearer(&headers) != "Bearer acces-2" {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let jour = |j: i64| {
        (chrono::Utc::now() + chrono::Days::new(j as u64))
            .format("%Y-%m-%d")
            .to_string()
    };
    let a = |j: i64, h: &str| json!({ "dateTime": format!("{}T{h}:00+01:00", jour(j)) });
    if query.contains_key("pageToken") {
        return Json(json!({ "items": [
            { "iCalUID": "conge@google.com", "summary": "Congé", "start": { "date": jour(4) }, "end": { "date": jour(5) } },
        ] }))
        .into_response();
    }
    Json(json!({ "nextPageToken": "suite", "items": [
        { "iCalUID": "dentiste@google.com", "summary": "Dentiste", "location": "Centre", "start": a(2, "09:00"), "end": a(2, "09:30") },
        { "iCalUID": "sport@google.com", "summary": "Sport", "recurringEventId": "sport", "originalStartTime": a(3, "18:00"), "start": a(3, "18:30"), "end": a(3, "19:30") },
    ] }))
    .into_response()
}

#[tokio::test]
async fn son_agenda_google_s_ajoute_en_un_geste() {
    let (base, fake) = fake_google().await;
    let app = TestApp::with_google(&base).await;
    let mut alice = app.logged_in(ALICE).await;
    let nombre = async |sql: &str| -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&app.state.db)
            .await
            .unwrap()
    };
    assert!(
        alice
            .get("/calendar/ajouter")
            .await
            .body
            .contains("connect?importer=1")
    );

    // Annulé chez Google : retour à la page d'ajout, rien n'est gardé.
    let r = connect_vers(&mut alice, &base, "sans-permission", "?importer=1").await;
    assert_eq!(r.location(), "/calendar/ajouter");
    assert_eq!(nombre("SELECT count(*) FROM calendar_sources").await, 0);

    let r = connect_vers(&mut alice, &base, "bon-code", "?importer=1").await;
    let page = r.location().to_string();
    assert!(page.starts_with("/calendar/sources/"), "{page}");
    assert!(alice.get(&page).await.body.contains("3 dates trouvées"));
    let lues: Vec<(String, String, bool)> =
        sqlx::query_as("SELECT title, uid, all_day FROM calendar_events ORDER BY starts_at")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(
        lues[0],
        ("Dentiste".into(), "dentiste@google.com".into(), false)
    );
    assert!(lues[1].1.starts_with("sport@google.com#"), "{lues:?}");
    assert_eq!((lues[2].0.as_str(), lues[2].2), ("Congé", true));
    // Ni invités, ni descriptions.
    let champs = calls(&fake, "GET", "/events")[0]["fields"].to_string();
    assert!(!champs.contains("attendees") && !champs.contains("description"));

    // Une seconde fois : le même agenda, relu. « Dentiste » vient maintenant de
    // Survol : sa copie n'est plus gardée, et ne revient pas une fois supprimé.
    sqlx::query(
        "INSERT INTO events (user_id, space_id, title, starts_at, ends_at, google_event_id, created_at, updated_at)
         SELECT s.user_id, s.space_id, e.title, e.starts_at, e.ends_at, 'dentiste', 0, 0
           FROM calendar_events e JOIN calendar_sources s ON s.id = e.source_id
          WHERE e.uid = 'dentiste@google.com'",
    )
    .execute(&app.state.db)
    .await
    .unwrap();
    let dentiste = "SELECT count(*) FROM agenda_items WHERE title = 'Dentiste'";
    let r = connect_vers(&mut alice, &base, "bon-code", "?importer=1").await;
    assert_eq!(r.location(), page);
    assert_eq!(nombre(dentiste).await, 1);
    let id = nombre("SELECT id FROM events WHERE google_event_id = 'dentiste'").await;
    alice
        .post(&format!("/calendar/events/{id}/delete"), &[])
        .await;
    assert_eq!(nombre(dentiste).await, 0);
    assert_eq!(nombre("SELECT count(*) FROM calendar_sources").await, 1);

    // Il est personnel : il ne se partage pas, et chaque compte n'a que le sien.
    let ecole = app.space_id(ALICE, "ecole").await.to_string();
    let r = alice
        .post(&format!("{page}/partager"), &[("espace", &ecole)])
        .await;
    assert_ne!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(
        nombre("SELECT count(*) FROM calendar_sources WHERE partagee = 1").await,
        0
    );
    let mut bob = app.logged_in(BOB).await;
    let r = bob
        .post(
            "/calendar/ajouter",
            &[("lien", dashu::calendar::google::SOURCE)],
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Déconnecter l'enlève aussi de Survol.
    alice
        .post("/settings/google-calendar/disconnect", &[])
        .await;
    assert_eq!(nombre("SELECT count(*) FROM calendar_sources").await, 0);
    assert_eq!(nombre("SELECT count(*) FROM calendar_events").await, 0);
}
