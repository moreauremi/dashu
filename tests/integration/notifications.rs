//! Rappels sur l'iPhone (SPEC, « Réglages en menus », lot 7) : abonnement
//! limité aux services connus, envoi chiffré et signé, rappels partis une
//! seule fois. Un faux service de notification, local, reçoit les envois ;
//! son origine n'est acceptée que parce que le test la donne.

use crate::common::{
    ALICE, BOB, Client, Device, Got, PASSWORD, TestApp, decrypt, device, fake_service, subscription,
};
use axum::http::StatusCode;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use dashu::time;
use ring::signature;
use serde_json::json;

async fn count(app: &TestApp, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn subscribe(client: &mut Client, endpoint: &str, device: &Device) -> StatusCode {
    client
        .post_json(
            "/settings/notifications/abonnement",
            &subscription(endpoint, device),
        )
        .await
        .status
}

#[tokio::test]
async fn seuls_les_services_connus_sont_acceptes() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let phone = device();

    // Un faux service dont l'origine n'est pas donnée : refusé, sans envoi.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let local = format!("http://{}/push", listener.local_addr().unwrap());
    for endpoint in [
        local.as_str(),
        "http://web.push.apple.com/x",
        "https://127.0.0.1/x",
        "https://192.168.1.20/push",
        "https://web.push.apple.com.evil.example/x",
        "https://user:secret@web.push.apple.com/x",
    ] {
        assert_eq!(
            subscribe(&mut alice, endpoint, &phone).await,
            StatusCode::BAD_REQUEST,
            "{endpoint}"
        );
    }
    assert_eq!(
        count(&app, "SELECT count(*) FROM push_subscriptions").await,
        0
    );

    // Des clés qui ne sont pas des clés : refusées.
    let response = alice
        .post_json(
            "/settings/notifications/abonnement",
            &json!({ "endpoint": "https://web.push.apple.com/abc", "keys": { "p256dh": "AAAA", "auth": "AAAA" } }),
        )
        .await;
    assert_eq!(response.status, StatusCode::BAD_REQUEST);

    // Le service d'Apple : accepté.
    assert_eq!(
        subscribe(&mut alice, "https://web.push.apple.com/abc", &phone).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        count(&app, "SELECT count(*) FROM push_subscriptions").await,
        1
    );
    let page = alice.get("/settings/notifications").await;
    assert!(page.body.contains("id=\"abonnements\""));
    assert!(
        !page.body.contains("web.push.apple.com/abc"),
        "l'adresse n'est pas montrée"
    );
}

#[tokio::test]
async fn essai_chiffre_pour_l_appareil_et_signe_par_le_serveur() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (origin, got) = fake_service(&app).await;
    let mut phone = device();
    assert_eq!(
        subscribe(&mut alice, &format!("{origin}/push/1"), &phone).await,
        StatusCode::NO_CONTENT
    );

    let response = alice.post("/settings/notifications/essai", &[]).await;
    assert_eq!(response.location(), "/settings/notifications");
    assert!(
        alice
            .get("/settings/notifications")
            .await
            .body
            .contains("Notification envoyée à 1 appareil")
    );

    let got = got.lock().unwrap().clone();
    assert_eq!(got.len(), 1);
    let (path, headers, body) = &got[0];
    assert_eq!(path, "/push/1");
    assert_eq!(headers["content-encoding"], "aes128gcm");
    assert_eq!(headers["urgency"], "high");
    assert!(headers.contains_key("ttl"));
    // Le contenu ne se lit qu'avec la clé de l'appareil.
    assert!(!String::from_utf8_lossy(body).contains("essai"));
    let message = decrypt(&mut phone, body);
    assert_eq!(message["title"], "Notification d'essai");
    assert_eq!(message["url"], "/settings/notifications");

    // La signature VAPID : pour ce service, avec la clé publique du serveur.
    let authorization = headers["authorization"].to_str().unwrap();
    let (token, key) = authorization
        .strip_prefix("vapid t=")
        .unwrap()
        .split_once(", k=")
        .unwrap();
    let stored: String =
        sqlx::query_scalar("SELECT value FROM instance_settings WHERE key = 'vapid_public'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(key, stored);
    let parts: Vec<&str> = token.split('.').collect();
    let claims: serde_json::Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
    assert_eq!(claims["aud"], origin);
    signature::UnparsedPublicKey::new(
        &signature::ECDSA_P256_SHA256_FIXED,
        URL_SAFE_NO_PAD.decode(key).unwrap(),
    )
    .verify(
        format!("{}.{}", parts[0], parts[1]).as_bytes(),
        &URL_SAFE_NO_PAD.decode(parts[2]).unwrap(),
    )
    .expect("signature ES256");
    // La page donne la même clé au navigateur.
    let page = alice.get("/settings/notifications").await;
    assert!(page.body.contains(&format!("data-key=\"{stored}\"")));
    assert!(
        page.body
            .contains("1 appareil enregistré pour les notifications")
    );
    assert!(
        page.body.contains("dernier envoi à l&#39;instant")
            || page.body.contains("dernier envoi à l'instant")
    );
}

#[tokio::test]
async fn un_rappel_part_une_seule_fois() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let (origin, got) = fake_service(&app).await;
    subscribe(&mut alice, &format!("{origin}/alice"), &device()).await;
    subscribe(&mut bob, &format!("{origin}/bob"), &device()).await;

    // Midi aujourd'hui, heure de Paris.
    let today = time::paris_date(time::now());
    let now = time::local_to_ts(today.and_hms_opt(12, 0, 0).unwrap(), time::PARIS);
    let alice_id = app.user_id(ALICE).await;
    let perso = app.space_id(ALICE, "perso").await;
    sqlx::query(
        "INSERT INTO tasks (user_id, space_id, title, due_date, created_at) VALUES (?, ?, 'Rendre le TP', ?, 0)",
    )
    .bind(alice_id)
    .bind(perso)
    .bind(today.format("%Y-%m-%d").to_string())
    .execute(&app.state.db)
    .await
    .unwrap();
    for (title, minutes) in [("Anglais", 10), ("Plus tard", 30)] {
        sqlx::query(
            "INSERT INTO events (user_id, space_id, title, starts_at, ends_at, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, 0, 0)",
        )
        .bind(alice_id)
        .bind(perso)
        .bind(title)
        .bind(now + minutes * 60)
        .bind(now + minutes * 60 + 3600)
        .execute(&app.state.db)
        .await
        .unwrap();
    }

    dashu::push::remind(&app.state, now).await.unwrap();
    let paths = || {
        got.lock()
            .unwrap()
            .iter()
            .map(|(path, headers, _)| {
                (
                    path.clone(),
                    headers["urgency"].to_str().unwrap().to_string(),
                )
            })
            .collect::<Vec<_>>()
    };
    // Les tâches du jour (8 h par défaut, il est midi) et « Anglais » dans
    // 10 min (15 min par défaut) ; pas « Plus tard » ; rien chez Bob.
    let mut sent = paths();
    sent.sort();
    assert_eq!(
        sent,
        vec![
            ("/alice".to_string(), "high".to_string()),
            ("/alice".to_string(), "normal".to_string()),
        ]
    );
    // Une seconde passe : rien de plus.
    dashu::push::remind(&app.state, now + 60).await.unwrap();
    assert_eq!(paths().len(), 2);

    // Les cours des agendas iCal : coupés par défaut, puis 15 min avant.
    let source: i64 = sqlx::query_scalar(
        "INSERT INTO calendar_sources (user_id, space_id, name, ical_url, created_at) VALUES (?, ?, 'Pronote', 'https://exemple.test/a.ics', 0) RETURNING id",
    )
    .bind(alice_id)
    .bind(perso)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO calendar_events (source_id, uid, title, starts_at, ends_at) VALUES (?, 'cours-1', 'Maths', ?, ?)",
    )
    .bind(source)
    .bind(now + 600)
    .bind(now + 4200)
    .execute(&app.state.db)
    .await
    .unwrap();
    dashu::push::remind(&app.state, now + 120).await.unwrap();
    assert_eq!(paths().len(), 2, "cours coupés par défaut");
    alice
        .post(
            "/settings/notifications/rappels",
            &[("tasks_hour", "8"), ("events", "15"), ("courses", "15")],
        )
        .await;
    dashu::push::remind(&app.state, now + 180).await.unwrap();
    assert_eq!(paths().len(), 3);
    dashu::push::remind(&app.state, now + 240).await.unwrap();
    assert_eq!(paths().len(), 3);
}

/// Dans un espace partagé, le rappel d'un événement ne part qu'à son auteur,
/// membre ou propriétaire.
#[tokio::test]
async fn un_evenement_n_est_rappele_qu_a_son_auteur() {
    let app = TestApp::new().await;
    // Les espaces d'un compte naissent à sa première connexion.
    app.logged_in(ALICE).await;
    app.logged_in(BOB).await;
    app.share_space(ALICE, "ecole", BOB).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let (origin, got) = fake_service(&app).await;
    let now = time::now();
    let (mut chez_alice, mut chez_bob) = (device(), device());
    for (qui, chemin, appareil, titre) in [
        (ALICE, "alice", &chez_alice, "Dentiste"),
        (BOB, "bob", &chez_bob, "Entretien"),
    ] {
        let mut client = app.logged_in(qui).await;
        subscribe(&mut client, &format!("{origin}/{chemin}"), appareil).await;
        sqlx::query(
            "INSERT INTO events (user_id, space_id, title, starts_at, ends_at, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, 0, 0)",
        )
        .bind(app.user_id(qui).await)
        .bind(ecole)
        .bind(titre)
        .bind(now + 600)
        .bind(now + 4200)
        .execute(&app.state.db)
        .await
        .unwrap();
    }

    dashu::push::remind(&app.state, now).await.unwrap();
    let recus = got.lock().unwrap().clone();
    let de = |chemin: &str| -> Vec<Vec<u8>> {
        let siens = recus.iter().filter(|(p, _, _)| p == chemin);
        siens.map(|(_, _, corps)| corps.clone()).collect()
    };
    let (alice, bob) = (de("/alice"), de("/bob"));
    assert_eq!((alice.len(), bob.len()), (1, 1), "un rappel chacun");
    assert_eq!(decrypt(&mut chez_alice, &alice[0])["title"], "Dentiste");
    assert_eq!(decrypt(&mut chez_bob, &bob[0])["title"], "Entretien");
}

#[tokio::test]
async fn le_recapitulatif_du_matin_compte_les_retards() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (origin, got) = fake_service(&app).await;
    // Un appareil ne déchiffre qu'une fois (sa clé est consommée) : un par message lu.
    let (mut day_one, mut day_two) = (device(), device());
    subscribe(&mut alice, &format!("{origin}/un"), &day_one).await;
    subscribe(&mut alice, &format!("{origin}/deux"), &day_two).await;

    let today = time::paris_date(time::now());
    let now = time::local_to_ts(today.and_hms_opt(12, 0, 0).unwrap(), time::PARIS);
    let iso = |date: chrono::NaiveDate| date.format("%Y-%m-%d").to_string();
    let alice_id = app.user_id(ALICE).await;
    let perso = app.space_id(ALICE, "perso").await;
    // Une tâche aujourd'hui, deux en retard, une en retard déjà faite (non comptée).
    for (title, due, done) in [
        ("Rendre le TP", iso(today), 0),
        ("Réviser le DS", iso(today - chrono::Days::new(1)), 0),
        ("Appeler le stage", iso(today - chrono::Days::new(3)), 0),
        ("Déjà fait", iso(today - chrono::Days::new(2)), 1),
    ] {
        sqlx::query(
            "INSERT INTO tasks (user_id, space_id, title, due_date, done, created_at) VALUES (?, ?, ?, ?, ?, 0)",
        )
        .bind(alice_id)
        .bind(perso)
        .bind(title)
        .bind(due)
        .bind(done)
        .execute(&app.state.db)
        .await
        .unwrap();
    }
    // Les envois reçus à cette adresse (chaque rappel part vers les deux appareils).
    let sent = |path: &str| -> Vec<Vec<u8>> {
        let all = got.lock().unwrap();
        all.iter()
            .filter(|(p, _, _)| p == path)
            .map(|(_, _, body)| body.clone())
            .collect()
    };

    // Avant l'heure choisie (8 h) : rien.
    dashu::push::remind(
        &app.state,
        time::local_to_ts(today.and_hms_opt(7, 0, 0).unwrap(), time::PARIS),
    )
    .await
    .unwrap();
    assert!(got.lock().unwrap().is_empty());
    dashu::push::remind(&app.state, now).await.unwrap();
    assert_eq!(sent("/un").len(), 1);
    assert_eq!(
        decrypt(&mut day_one, &sent("/un")[0])["title"],
        "1 tâche aujourd'hui, 2 en retard"
    );
    // Une fois par jour.
    dashu::push::remind(&app.state, now + 60).await.unwrap();
    assert_eq!(sent("/un").len(), 1);
    // Le lendemain, plus rien du jour mais trois tâches en retard.
    dashu::push::remind(&app.state, now + 24 * 3600)
        .await
        .unwrap();
    assert_eq!(sent("/un").len(), 2);
    assert_eq!(
        decrypt(&mut day_two, &sent("/deux")[1])["title"],
        "3 tâches en retard"
    );

    // Interrupteur des tâches coupé : rien le surlendemain, même en retard.
    alice
        .post(
            "/settings/notifications/rappels",
            &[("tasks_hour", ""), ("events", "15"), ("courses", "0")],
        )
        .await;
    dashu::push::remind(&app.state, now + 48 * 3600)
        .await
        .unwrap();
    assert_eq!(sent("/un").len(), 2);
}

#[tokio::test]
async fn un_appareil_disparu_est_efface() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (origin, got) = fake_service(&app).await;
    subscribe(&mut alice, &format!("{origin}/gone/1"), &device()).await;
    alice.post("/settings/notifications/essai", &[]).await;
    assert_eq!(got.lock().unwrap().len(), 1);
    assert_eq!(
        count(&app, "SELECT count(*) FROM push_subscriptions").await,
        0
    );
    assert!(
        alice
            .get("/settings/notifications")
            .await
            .body
            .contains("retirés de la liste : 1")
    );
}

#[tokio::test]
async fn retirer_et_desabonner_seulement_les_siens() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let endpoint = "https://web.push.apple.com/alice";
    subscribe(&mut alice, endpoint, &device()).await;
    let id: i64 = sqlx::query_scalar("SELECT id FROM push_subscriptions")
        .fetch_one(&app.state.db)
        .await
        .unwrap();

    // Bob : ni retirer, ni désabonner l'appareil d'Alice.
    let response = bob
        .post(&format!("/settings/notifications/{id}/delete"), &[])
        .await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
    bob.post_json(
        "/settings/notifications/desabonnement",
        &json!({ "endpoint": endpoint }),
    )
    .await;
    assert_eq!(
        count(&app, "SELECT count(*) FROM push_subscriptions").await,
        1
    );

    // Alice : désabonner cet appareil, puis retirer un appareil de la liste.
    let response = alice
        .post_json(
            "/settings/notifications/desabonnement",
            &json!({ "endpoint": endpoint }),
        )
        .await;
    assert_eq!(response.status, StatusCode::NO_CONTENT);
    assert_eq!(
        count(&app, "SELECT count(*) FROM push_subscriptions").await,
        0
    );
    subscribe(&mut alice, endpoint, &device()).await;
    let id: i64 = sqlx::query_scalar("SELECT id FROM push_subscriptions")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let response = alice
        .post(&format!("/settings/notifications/{id}/delete"), &[])
        .await;
    assert_eq!(response.location(), "/settings/notifications");
    assert_eq!(
        count(&app, "SELECT count(*) FROM push_subscriptions").await,
        0
    );
}

/// Les adresses abonnées (le nom après la dernière barre), et si chacune est liée
/// à une session.
async fn abonnes(app: &TestApp) -> Vec<(String, bool)> {
    sqlx::query_as(
        "SELECT replace(endpoint, 'https://web.push.apple.com/', ''), session_id IS NOT NULL
         FROM push_subscriptions ORDER BY endpoint",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn l_abonnement_part_avec_la_session_qui_l_a_cree() {
    let app = TestApp::new().await;
    let adresse = |nom: &str| format!("https://web.push.apple.com/{nom}");
    let lie = |nom: &str| (nom.to_string(), true);
    let libre = |nom: &str| (nom.to_string(), false);

    let mut mac = app.logged_in(ALICE).await;
    let mut phone = app.logged_in(ALICE).await;
    for nom in ["ancien", "mac"] {
        subscribe(&mut mac, &adresse(nom), &device()).await;
    }
    subscribe(&mut phone, &adresse("phone"), &device()).await;
    // Un abonnement d'avant la migration 0080.
    sqlx::query("UPDATE push_subscriptions SET session_id = NULL WHERE endpoint LIKE '%/ancien'")
        .execute(&app.state.db)
        .await
        .unwrap();

    // Naviguer ne perd rien ; se déconnecter retire ce navigateur, et lui seul.
    mac.get("/").await;
    phone.get("/settings/notifications").await;
    assert_eq!(
        abonnes(&app).await,
        [libre("ancien"), lie("mac"), lie("phone")]
    );
    phone.post("/logout", &[]).await;
    assert_eq!(abonnes(&app).await, [libre("ancien"), lie("mac")]);

    // Le même compte se reconnecte par-dessus sa session : l'abonnement reste,
    // et se relie quand le navigateur le renvoie.
    let form = [("email", ALICE), ("password", PASSWORD)];
    let response = mac.post("/login", &form).await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    mac.csrf = None;
    mac.get("/styleguide").await;
    assert_eq!(abonnes(&app).await, [libre("ancien"), libre("mac")]);
    subscribe(&mut mac, &adresse("mac"), &device()).await;
    assert_eq!(abonnes(&app).await, [libre("ancien"), lie("mac")]);

    // « Déconnecter tous les autres » : ce navigateur garde le sien.
    let mut phone = app.logged_in(ALICE).await;
    subscribe(&mut phone, &adresse("phone"), &device()).await;
    mac.post("/settings/sessions/revoke-others", &[]).await;
    assert_eq!(abonnes(&app).await, [libre("ancien"), lie("mac")]);

    // Mot de passe remplacé sur le serveur : toutes les sessions sont coupées,
    // plus rien ne reçoit les rappels, sauf chez Bob.
    let mut bob = app.logged_in(BOB).await;
    subscribe(&mut bob, &adresse("bob"), &device()).await;
    dashu::auth::set_password(&app.state.db, ALICE, PASSWORD.into())
        .await
        .unwrap();
    assert_eq!(abonnes(&app).await, [lie("bob")]);

    // Session expirée, effacée par le ménage.
    sqlx::query("DELETE FROM sessions")
        .execute(&app.state.db)
        .await
        .unwrap();
    assert!(abonnes(&app).await.is_empty());
}

#[tokio::test]
async fn reglages_des_rappels() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let row = |app: &TestApp| {
        let db = app.state.db.clone();
        async move {
            sqlx::query_as::<_, (Option<i64>, i64, i64)>(
                "SELECT remind_tasks_hour, remind_events, remind_courses FROM users WHERE email = ?",
            )
            .bind(ALICE)
            .fetch_one(&db)
            .await
            .unwrap()
        }
    };
    assert_eq!(row(&app).await, (Some(8), 15, 0), "par défaut");
    let response = alice
        .post(
            "/settings/notifications/rappels",
            &[("tasks_hour", "7"), ("events", "30"), ("courses", "10")],
        )
        .await;
    assert_eq!(response.location(), "/settings/notifications");
    assert_eq!(row(&app).await, (Some(7), 30, 10));
    for (hour, events, courses) in [
        ("3", "5", "5"),
        ("8", "7", "5"),
        ("8", "5", "120"),
        ("huit", "5", "5"),
    ] {
        let response = alice
            .post(
                "/settings/notifications/rappels",
                &[
                    ("tasks_hour", hour),
                    ("events", events),
                    ("courses", courses),
                ],
            )
            .await;
        assert_eq!(
            response.status,
            StatusCode::BAD_REQUEST,
            "{hour} {events} {courses}"
        );
    }
    assert_eq!(row(&app).await, (Some(7), 30, 10));
    alice
        .post(
            "/settings/notifications/rappels",
            &[("tasks_hour", ""), ("events", "0"), ("courses", "0")],
        )
        .await;
    assert_eq!(row(&app).await, (None, 0, 0), "tout coupé");
    let page = alice.get("/settings/notifications").await;
    assert!(
        page.body
            .contains("<option value=\"\" selected>Coupé</option>")
    );
}

/// « N dates trouvées » : l'interrupteur arrive éteint et caché, et n'écrit que
/// le rappel des cours de son compte.
#[tokio::test]
async fn l_interrupteur_du_rappel_de_cours() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    app.logged_in(BOB).await;
    let source: i64 = sqlx::query_scalar(
        "INSERT INTO calendar_sources (user_id, space_id, name, ical_url, created_at)
         VALUES (?, ?, 'Cours', 'https://exemple.test/a.ics', 0) RETURNING id",
    )
    .bind(app.user_id(ALICE).await)
    .bind(app.space_id(ALICE, "ecole").await)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let adresse = format!("/calendar/sources/{source}");
    const MOT: &str = "Me prévenir 10 min avant chaque cours";
    // Aucune date : rien à rappeler.
    assert!(!alice.get(&adresse).await.body.contains(MOT));
    sqlx::query("INSERT INTO calendar_events (source_id, uid, title, location, starts_at, ends_at) VALUES (?, 'u', 'Droit', '', 5000000000, 5000003600)")
        .bind(source)
        .execute(&app.state.db)
        .await
        .unwrap();
    let page = alice.get(&adresse).await.body;
    assert!(page.contains("1 date trouvée") && page.contains(MOT));
    assert!(page.contains(r#"data-actif="false" hidden>"#));
    assert!(page.contains("data-rappel-iphone hidden>"));

    let reglages = async |email: &'static str| -> (Option<i64>, i64, i64, bool) {
        sqlx::query_as(
            "SELECT remind_tasks_hour, remind_events, remind_courses, notify_invitations FROM users WHERE email = ?",
        )
        .bind(email)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
    };
    let cours = "/settings/notifications/cours";
    let sans_jeton = alice.post_without_csrf(cours, &[("actif", "true")]).await;
    assert_eq!(sans_jeton.status, StatusCode::FORBIDDEN);
    assert_eq!(reglages(ALICE).await, (Some(8), 15, 0, true));

    let oui = alice
        .post_json(cours, &serde_json::json!({ "actif": true }))
        .await;
    assert_eq!(oui.status, StatusCode::NO_CONTENT);
    assert_eq!(reglages(ALICE).await, (Some(8), 15, 10, true));
    assert_eq!(reglages(BOB).await, (Some(8), 15, 0, true));
    assert!(
        alice
            .get(&adresse)
            .await
            .body
            .contains(r#"data-actif="true""#)
    );
    alice
        .post_json(cours, &serde_json::json!({ "actif": false }))
        .await;
    assert_eq!(reglages(ALICE).await, (Some(8), 15, 0, true));

    // Un autre délai choisi dans les Réglages : l'interrupteur ne le remplace pas.
    sqlx::query("UPDATE users SET remind_courses = 30 WHERE email = ?")
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert!(!alice.get(&adresse).await.body.contains(MOT));
}

#[tokio::test]
async fn le_service_worker_est_servi_a_la_racine() {
    let app = TestApp::new().await;
    let mut visitor = app.client();
    let response = visitor.get("/sw.js").await;
    assert_eq!(response.status, StatusCode::OK);
    assert!(
        response
            .header("content-type")
            .starts_with("text/javascript")
    );
    assert!(response.body.contains("showNotification"));
    assert!(response.body.contains("notificationclick"));
    assert!(
        response
            .body
            .contains("target.origin !== self.location.origin")
    );
}

/// Attend que le faux service ait reçu `count` envois (les invitations
/// partent en tâche de fond), deux secondes au plus.
async fn wait_for(got: &Got, count: usize) {
    for _ in 0..40 {
        if got.lock().unwrap().len() >= count {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

fn body_of(got: &Got, path: &str) -> Vec<u8> {
    got.lock()
        .unwrap()
        .iter()
        .find(|(p, _, _)| p == path)
        .map(|(_, _, body)| body.clone())
        .expect("envoi reçu")
}

#[tokio::test]
async fn une_invitation_previent_l_invite_puis_le_proprietaire() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let (origin, got) = fake_service(&app).await;
    let mut alice_phone = device();
    let mut bob_phone = device();
    subscribe(&mut alice, &format!("{origin}/alice"), &alice_phone).await;
    subscribe(&mut bob, &format!("{origin}/bob"), &bob_phone).await;

    // Sans prénom ni nom : les autres voient le nom d'utilisateur de qui
    // invite, jamais son adresse.
    for (email, nom) in [(ALICE, "alice.m"), (BOB, "bobby")] {
        sqlx::query("UPDATE users SET username = ? WHERE email = ?")
            .bind(nom)
            .bind(email)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    let ecole = app.space_id(ALICE, "ecole").await;
    alice
        .post(
            &format!("/settings/spaces/{ecole}/invitations"),
            &[("email", BOB), ("nom", "BTS SIO 2")],
        )
        .await;
    wait_for(&got, 1).await;
    let message = decrypt(&mut bob_phone, &body_of(&got, "/bob"));
    assert_eq!(message["title"], "Invitation dans « BTS SIO 2 »");
    assert_eq!(message["body"], "@alice.m t'invite à rejoindre ce groupe.");
    assert!(!message.to_string().contains(ALICE), "{message}");
    assert_eq!(message["url"], "/settings/espaces#invitations");
    assert_eq!(got.lock().unwrap().len(), 1, "rien pour Alice");

    let invitation: i64 = sqlx::query_scalar("SELECT id FROM space_invitations")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    bob.post(&format!("/settings/invitations/{invitation}/accept"), &[])
        .await;
    wait_for(&got, 2).await;
    let message = decrypt(&mut alice_phone, &body_of(&got, "/alice"));
    assert_eq!(message["title"], "@bobby a rejoint « BTS SIO 2 »");
    assert!(!message.to_string().contains(BOB), "{message}");
    assert_eq!(message["url"], format!("/settings/spaces/{ecole}/members"));
}

#[tokio::test]
async fn l_interrupteur_des_invitations_les_coupe() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let (origin, got) = fake_service(&app).await;
    subscribe(&mut bob, &format!("{origin}/bob"), &device()).await;
    // Bob coupe les invitations, garde les outils.
    bob.post(
        "/settings/notifications/rappels",
        &[
            ("tasks_hour", "8"),
            ("events", "15"),
            ("courses", "0"),
            ("jobs", "on"),
        ],
    )
    .await;
    let ecole = app.space_id(ALICE, "ecole").await;
    alice
        .post(
            &format!("/settings/spaces/{ecole}/invitations"),
            &[("email", BOB), ("nom", "BTS SIO 2")],
        )
        .await;
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    assert!(got.lock().unwrap().is_empty());
    let page = bob.get("/settings/notifications").await;
    assert!(page.body.contains("name=\"jobs\" checked"));
    assert!(!page.body.contains("name=\"invitations\" checked"));
}

#[tokio::test]
async fn un_outil_long_est_notifie_pas_un_court() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (origin, got) = fake_service(&app).await;
    let mut phone = device();
    let endpoint = format!("{origin}/alice");
    subscribe(&mut alice, &endpoint, &phone).await;
    let alice_id = app.user_id(ALICE).await;
    let perso = app.space_id(ALICE, "perso").await;
    let now = time::now();
    let job = |kind: &'static str, status: &'static str, age: i64, error: Option<&'static str>| {
        let db = app.state.db.clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "INSERT INTO jobs (user_id, space_id, kind, source_name, source_size, status, error, created_at, updated_at)
                 VALUES (?, ?, ?, 'Cours.mov', 1000, ?, ?, ?, ?) RETURNING id",
            )
            .bind(alice_id)
            .bind(perso)
            .bind(kind)
            .bind(status)
            .bind(error)
            .bind(now - age)
            .bind(now)
            .fetch_one(&db)
            .await
            .unwrap()
        }
    };

    // Une compression de 60 s : notifiée.
    let long = job("compress", "done", 60, None).await;
    dashu::push::job_finished(&app.state, long, now)
        .await
        .unwrap();
    assert_eq!(got.lock().unwrap().len(), 1);
    let message = decrypt(&mut phone, &body_of(&got, "/alice"));
    assert_eq!(message["title"], "Compression terminée");
    assert_eq!(message["body"], "Cours.mov");

    // Courte, vignette, encore en cours : rien.
    for id in [
        job("convert", "done", 5, None).await,
        job("thumbnail", "done", 60, None).await,
        job("compress", "running", 60, None).await,
    ] {
        dashu::push::job_finished(&app.state, id, now)
            .await
            .unwrap();
    }
    assert_eq!(got.lock().unwrap().len(), 1);

    // Un échec long : notifié, avec l'erreur (nouvelles clés pour le lire).
    let mut phone = device();
    subscribe(&mut alice, &endpoint, &phone).await;
    let failed = job("convert", "failed", 90, Some("format illisible")).await;
    dashu::push::job_finished(&app.state, failed, now)
        .await
        .unwrap();
    let got_now = got.lock().unwrap().clone();
    assert_eq!(got_now.len(), 2);
    let message = decrypt(&mut phone, &got_now[1].2);
    assert_eq!(message["title"], "Conversion en échec");
    assert_eq!(message["body"], "Cours.mov : format illisible");

    // L'interrupteur des outils coupé : plus rien.
    alice
        .post(
            "/settings/notifications/rappels",
            &[
                ("tasks_hour", "8"),
                ("events", "15"),
                ("courses", "0"),
                ("invitations", "on"),
            ],
        )
        .await;
    let again = job("compress", "done", 60, None).await;
    dashu::push::job_finished(&app.state, again, now)
        .await
        .unwrap();
    assert_eq!(got.lock().unwrap().len(), 2);
}
