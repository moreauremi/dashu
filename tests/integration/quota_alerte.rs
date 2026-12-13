//! L'alerte de bascule sur l'iPhone (SPEC, « Mémoire de Claude », gardien de
//! quota) : la passe des rappels lit le quota du service de la mémoire (un
//! faux service local) et notifie l'administrateur une seule fois par seuil,
//! compte et fenêtre. Un faux service de notification reçoit les envois.

use std::time::Duration;

use crate::common::*;
use axum::Json;
use dashu::memoire::quota::Verdict;
use dashu::time;
use serde_json::{Value, json};

const TOKEN: &str = "mem_0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const CINQ_HEURES: i64 = 5 * 3600;

/// Une fenêtre de quota : relevé il y a `age` secondes, remise à zéro dans
/// `resets_in` secondes.
fn fenetre(pourcentage: f64, resets_in: i64, age: i64) -> Value {
    let now = time::now();
    json!({ "pourcentage": pourcentage, "resets_at": now + resets_in, "releve_at": now - age })
}

/// `compte1` à `pourcentage` sur 5 h, `compte2` tranquille.
fn quota(pourcentage: f64, resets_in: i64, age: i64) -> Value {
    json!({
        "comptes": [
            { "compte": "compte1", "five_hour": fenetre(pourcentage, resets_in, age) },
            { "compte": "compte2", "five_hour": fenetre(20.0, 3600, 30) }
        ],
        "alerte": null
    })
}

fn verdict(quota: Value) -> Verdict {
    serde_json::from_value(quota).unwrap()
}

/// Un faux service de la mémoire qui répond `quota` à tout.
async fn service_memoire(quota: Value) -> String {
    let router = axum::Router::new().fallback(axum::routing::get(move || {
        let quota = quota.clone();
        async move { Json(quota) }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    base
}

/// L'application, reliée au faux service `base`, et Alice (administratrice)
/// abonnée au faux service de notification.
async fn app_abonnee(base: &str) -> (TestApp, Got, Device) {
    let app = TestApp::with_memoire(base, TOKEN, Duration::from_millis(1500)).await;
    let (got, phone) = abonner(&app, ALICE).await;
    (app, got, phone)
}

async fn abonner(app: &TestApp, email: &str) -> (Got, Device) {
    let mut client = app.logged_in(email).await;
    let (origin, got) = fake_service(app).await;
    let phone = device();
    let response = client
        .post_json(
            "/settings/notifications/abonnement",
            &subscription(&format!("{origin}/push"), &phone),
        )
        .await;
    assert!(response.status.is_success(), "{}", response.body);
    (got, phone)
}

fn nombre(got: &Got) -> usize {
    got.lock().unwrap().len()
}

#[tokio::test]
async fn sous_le_seuil_ou_releve_perime_rien() {
    for (pourcentage, age) in [(94.0, 30), (96.0, 16 * 60)] {
        let base = service_memoire(quota(pourcentage, 3600, age)).await;
        let (app, got, _) = app_abonnee(&base).await;
        dashu::push::remind(&app.state, time::now()).await.unwrap();
        assert_eq!(nombre(&got), 0, "{pourcentage} % relevé il y a {age} s");
    }
}

#[tokio::test]
async fn une_notification_par_seuil_et_par_fenetre() {
    let base = service_memoire(quota(96.0, 3600, 30)).await;
    let (app, got, mut phone) = app_abonnee(&base).await;

    // 96 % : une notification, qui ouvre la confirmation de la bascule vers
    // le compte conseillé ; deux passages, une seule.
    dashu::push::remind(&app.state, time::now()).await.unwrap();
    assert_eq!(nombre(&got), 1);
    let message = decrypt(&mut phone, &got.lock().unwrap()[0].2);
    assert_eq!(message["title"], "Quota : compte1 à 96 % (5 h)");
    assert_eq!(message["url"], "/memoire/bascule?vers=compte2");
    assert_eq!(got.lock().unwrap()[0].1["urgency"], "high");
    dashu::push::remind(&app.state, time::now() + 60)
        .await
        .unwrap();
    assert_eq!(nombre(&got), 1);

    // Le client garde le quota 60 secondes : la suite passe le verdict à la
    // main. 98 % : une seconde ; deux fois : toujours deux.
    let now = time::now();
    for _ in 0..2 {
        dashu::push::quota::passe(&app.state, now, &verdict(quota(98.0, 3600, 30)))
            .await
            .unwrap();
    }
    assert_eq!(nombre(&got), 2);

    // Remise à zéro suivante : une autre fenêtre, de nouveau 96 %, puis 98 %.
    for pourcentage in [96.0, 96.0, 98.0] {
        let v = verdict(quota(pourcentage, 3600 + CINQ_HEURES, 30));
        dashu::push::quota::passe(&app.state, now, &v)
            .await
            .unwrap();
    }
    assert_eq!(nombre(&got), 4);

    // Même fenêtre vue par `get_usage`, dix minutes plus tard : pas de doublon.
    let v = verdict(quota(98.0, 3600 + CINQ_HEURES + 600, 30));
    dashu::push::quota::passe(&app.state, now, &v)
        .await
        .unwrap();
    assert_eq!(nombre(&got), 4);

    // Arrivé d'un coup à 99 % dans une fenêtre neuve : une seule.
    let v = verdict(quota(99.0, 3600 + 2 * CINQ_HEURES, 30));
    dashu::push::quota::passe(&app.state, now, &v)
        .await
        .unwrap();
    assert_eq!(nombre(&got), 5);
}

#[tokio::test]
async fn sans_service_ou_service_arrete_ou_non_administrateur_rien() {
    // Pas de MEMOIRE_URL : aucune erreur, aucun envoi.
    let app = TestApp::new().await;
    let (got, _) = abonner(&app, ALICE).await;
    dashu::push::remind(&app.state, time::now()).await.unwrap();
    assert_eq!(nombre(&got), 0);

    // Service arrêté : rien non plus.
    let arrete = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", arrete.local_addr().unwrap());
    drop(arrete);
    let (app, got, _) = app_abonnee(&base).await;
    dashu::push::remind(&app.state, time::now()).await.unwrap();
    assert_eq!(nombre(&got), 0);

    // Bob n'est pas administrateur : il n'a rien, Alice (sans appareil) non plus.
    let base = service_memoire(quota(98.0, 3600, 30)).await;
    let app = TestApp::with_memoire(&base, TOKEN, Duration::from_millis(1500)).await;
    let (got, _) = abonner(&app, BOB).await;
    dashu::push::remind(&app.state, time::now()).await.unwrap();
    assert_eq!(nombre(&got), 0);
}
