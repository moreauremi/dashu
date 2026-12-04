//! Rappels sur l'iPhone (SPEC, « Réglages en menus », lot 7) : abonnement
//! limité aux services connus, envoi chiffré et signé, rappels partis une
//! seule fois. Un faux service de notification, local, reçoit les envois ;
//! son origine n'est acceptée que parce que le test la donne.

mod common;

use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::http::{HeaderMap, StatusCode, Uri};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::{ALICE, BOB, Client, TestApp};
use dashu::time;
use ring::rand::{SecureRandom, SystemRandom};
use ring::{aead, agreement, hkdf, signature};
use serde_json::json;

/// Ce que le faux service a reçu : chemin, en-têtes, corps.
type Got = Arc<Mutex<Vec<(String, HeaderMap, Vec<u8>)>>>;

/// Démarre le faux service : 201 pour tout, 410 sous `/gone`.
async fn fake_service(app: &TestApp) -> (String, Got) {
    let got: Got = Arc::default();
    let seen = got.clone();
    let router = axum::Router::new().route(
        "/{*rest}",
        axum::routing::post(move |uri: Uri, headers: HeaderMap, body: Bytes| {
            let seen = seen.clone();
            async move {
                seen.lock()
                    .unwrap()
                    .push((uri.path().to_string(), headers, body.to_vec()));
                if uri.path().starts_with("/gone") {
                    StatusCode::GONE
                } else {
                    StatusCode::CREATED
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    app.state
        .push
        .test_origins
        .write()
        .unwrap()
        .push(origin.clone());
    (origin, got)
}

/// Un appareil : sa clé de chiffrement (utilisable une fois) et son secret.
struct Device {
    private: Option<agreement::EphemeralPrivateKey>,
    public: Vec<u8>,
    auth: [u8; 16],
}

fn device() -> Device {
    let rng = SystemRandom::new();
    let private = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).unwrap();
    let public = private.compute_public_key().unwrap().as_ref().to_vec();
    let mut auth = [0u8; 16];
    rng.fill(&mut auth).unwrap();
    Device {
        private: Some(private),
        public,
        auth,
    }
}

fn subscription(endpoint: &str, device: &Device) -> serde_json::Value {
    json!({
        "endpoint": endpoint,
        "keys": {
            "p256dh": URL_SAFE_NO_PAD.encode(&device.public),
            "auth": URL_SAFE_NO_PAD.encode(device.auth),
        }
    })
}

struct Len(usize);
impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}
fn derive(salt: &[u8], ikm: &[u8], info: &[&[u8]], len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    hkdf::Salt::new(hkdf::HKDF_SHA256, salt)
        .extract(ikm)
        .expand(info, Len(len))
        .unwrap()
        .fill(&mut out)
        .unwrap();
    out
}

/// Déchiffre comme l'appareil (RFC 8291), indépendamment du serveur.
fn decrypt(device: &mut Device, message: &[u8]) -> serde_json::Value {
    let salt = &message[..16];
    let id_len = message[20] as usize;
    let as_public = &message[21..21 + id_len];
    let mut record = message[21 + id_len..].to_vec();
    let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, as_public);
    let ikm = agreement::agree_ephemeral(device.private.take().unwrap(), &peer, |secret| {
        derive(
            &device.auth,
            secret,
            &[b"WebPush: info\0", &device.public, as_public],
            32,
        )
    })
    .unwrap();
    let cek = derive(salt, &ikm, &[b"Content-Encoding: aes128gcm\0"], 16);
    let nonce = derive(salt, &ikm, &[b"Content-Encoding: nonce\0"], 12);
    let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek).unwrap());
    let plain = key
        .open_in_place(
            aead::Nonce::try_assume_unique_for_key(&nonce).unwrap(),
            aead::Aad::empty(),
            &mut record,
        )
        .unwrap();
    serde_json::from_slice(&plain[..plain.len() - 1]).unwrap()
}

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
            .contains("Notification envoyée à 1 appareil(s)")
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
    let now = time::day_start(today) + 12 * 3600;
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
            .contains("disparu")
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
