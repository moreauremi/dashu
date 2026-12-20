//! Abonnement Stripe (src/abonnement.rs), contre un faux Stripe local : aucun
//! appel ne part vers api.stripe.com.

use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode, Uri};
use serde_json::json;

use crate::common::{ALICE, BOB, STRIPE_WEBHOOK_SECRET, TestApp};

/// Ce que le faux Stripe a reçu : méthode, chemin (avec la requête), corps.
type Recu = Arc<Mutex<Vec<(Method, String, String)>>>;

const GO: i64 = 1024 * 1024 * 1024;
const JOUR: i64 = 24 * 3600;

async fn faux_stripe() -> (String, Recu) {
    let recu: Recu = Arc::default();
    let vu = recu.clone();
    let router = axum::Router::new().fallback(move |method: Method, uri: Uri, corps: String| {
        let vu = vu.clone();
        async move {
            let chemin = uri
                .path_and_query()
                .map(ToString::to_string)
                .unwrap_or_default();
            vu.lock().unwrap().push((method, chemin.clone(), corps));
            let reponse = match uri.path() {
                "/v1/checkout/sessions" => {
                    json!({"url": "https://checkout.stripe.com/c/pay/cs_test_1"})
                }
                "/v1/billing_portal/sessions" => {
                    json!({"url": "https://billing.stripe.com/p/session/bps_1"})
                }
                "/v1/invoices" => json!({"data": [{"id": "in_1", "amount_paid": 400,
                    "payments": {"data": [{"payment": {"payment_intent": "pi_1"}}]}}]}),
                "/v1/refunds" => json!({"id": "re_1"}),
                _ => json!({"id": "sub_1", "status": "canceled"}),
            };
            axum::Json(reponse)
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, recu)
}

async fn banc() -> (TestApp, Recu) {
    let (base, recu) = faux_stripe().await;
    (TestApp::with_stripe(&base).await, recu)
}

/// Envoie un événement signé au webhook, signé à `t`.
async fn evenement_a(
    app: &TestApp,
    id: &str,
    genre: &str,
    objet: serde_json::Value,
    t: i64,
) -> StatusCode {
    let corps =
        json!({"id": id, "type": genre, "created": t, "data": {"object": objet}}).to_string();
    let signature = dashu::abonnement::signer(STRIPE_WEBHOOK_SECRET, t, corps.as_bytes());
    app.raw_request(
        Method::POST,
        "/stripe/webhook",
        &[
            ("stripe-signature", &signature),
            ("content-type", "application/json"),
        ],
        corps.into_bytes(),
    )
    .await
    .status
}

async fn evenement(app: &TestApp, id: &str, genre: &str, objet: serde_json::Value) -> StatusCode {
    evenement_a(app, id, genre, objet, dashu::time::now()).await
}

/// Un abonnement Stripe tel que l'envoie `customer.subscription.*`.
fn abonnement(compte: i64, statut: &str, prix: &str, debut: i64) -> serde_json::Value {
    json!({
        "id": "sub_1", "object": "subscription", "customer": "cus_1", "status": statut,
        "metadata": {"compte": compte.to_string()}, "start_date": debut,
        "cancel_at_period_end": false,
        "items": {"data": [{"price": {"id": prix}, "current_period_end": debut + 30 * JOUR}]}
    })
}

async fn quota(app: &TestApp, id: i64) -> Option<i64> {
    sqlx::query_scalar("SELECT quota_bytes FROM users WHERE id = ?")
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Un essai fini hier : le compte est en lecture seule.
async fn essai_fini(app: &TestApp, id: i64) {
    sqlx::query("UPDATE users SET essai_jusqu_au = ? WHERE id = ?")
        .bind(dashu::time::now() - JOUR)
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
}

async fn lecture_seule(app: &TestApp, id: i64) -> bool {
    let fin = dashu::essai::fin(&app.state.db, id).await.unwrap();
    dashu::essai::termine(fin, dashu::time::now())
}

/// Le compte rejoint une école, options Premium ouvertes ou non.
async fn ecole(app: &TestApp, id: i64, premium: bool) {
    sqlx::query(
        "INSERT OR IGNORE INTO organisations (id, nom, created_at) VALUES (9, 'Lycée test', 0)",
    )
    .execute(&app.state.db)
    .await
    .unwrap();
    sqlx::query("UPDATE organisations SET options_premium = ? WHERE id = 9")
        .bind(premium)
        .execute(&app.state.db)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET organisation_id = 9 WHERE id = ?")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
}

#[tokio::test]
async fn checkout_appele_avec_les_bons_parametres() {
    let (app, recu) = banc().await;
    let id = app.user_id(ALICE).await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/settings/abonnement").await;
    assert!(
        page.body.contains("S&#39;abonner") || page.body.contains("S'abonner"),
        "{}",
        page.body
    );
    assert!(page.body.contains("10 Go, à l"), "{}", page.body);

    // Sans la case de début immédiat : rien ne part chez Stripe.
    let refus = alice
        .post("/settings/abonnement/payer", &[("palier", "5go-an")])
        .await;
    assert_eq!(refus.status, StatusCode::SEE_OTHER);
    assert_eq!(refus.location(), "/settings/abonnement");
    assert!(recu.lock().unwrap().is_empty());

    let r = alice
        .post(
            "/settings/abonnement/payer",
            &[("palier", "5go-an"), ("demande", "1")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(r.location(), "https://checkout.stripe.com/c/pay/cs_test_1");
    let (methode, chemin, corps) = recu.lock().unwrap()[0].clone();
    assert_eq!(
        (methode, chemin.as_str()),
        (Method::POST, "/v1/checkout/sessions")
    );
    let champs: Vec<(String, String)> = form_urlencoded::parse(corps.as_bytes())
        .into_owned()
        .collect();
    let champ = |k: &str| champs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    assert_eq!(champ("mode"), Some("subscription"));
    assert_eq!(champ("line_items[0][price]"), Some("price_5a"));
    assert_eq!(champ("line_items[0][quantity]"), Some("1"));
    assert_eq!(champ("client_reference_id"), Some(id.to_string().as_str()));
    assert_eq!(
        champ("subscription_data[metadata][compte]"),
        Some(id.to_string().as_str())
    );
    assert_eq!(champ("customer_email"), Some(ALICE));
    assert_eq!(champ("customer"), None);
    assert_eq!(
        champ("success_url"),
        Some("http://localhost:3000/settings/abonnement?paiement=ok")
    );
    // La demande expresse est gardée, avec sa date.
    let demandes: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM abonnement_demandes WHERE compte_id = ?")
            .bind(id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(demandes, 1);
    // Un palier inconnu : 400, rien ne part.
    let r = alice
        .post(
            "/settings/abonnement/payer",
            &[("palier", "100go"), ("demande", "1")],
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(recu.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn signature_valide_invalide_et_trop_vieille() {
    let (app, _) = banc().await;
    let id = app.user_id(ALICE).await;
    let objet = abonnement(id, "active", "price_2m", dashu::time::now());
    assert_eq!(
        evenement(
            &app,
            "evt_ok",
            "customer.subscription.created",
            objet.clone()
        )
        .await,
        StatusCode::OK
    );
    let trop_vieux = dashu::time::now() - 301;
    assert_eq!(
        evenement_a(
            &app,
            "evt_vieux",
            "customer.subscription.updated",
            objet.clone(),
            trop_vieux
        )
        .await,
        StatusCode::BAD_REQUEST
    );
    let corps = br#"{"id":"evt_faux","type":"customer.subscription.updated","created":1,"data":{"object":{}}}"#;
    let signature = dashu::abonnement::signer("whsec_autre", dashu::time::now(), corps);
    for entete in [signature.as_str(), ""] {
        let r = app
            .raw_request(
                Method::POST,
                "/stripe/webhook",
                &[("stripe-signature", entete)],
                corps.to_vec(),
            )
            .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{entete}");
    }
    let traites: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stripe_evenements")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(traites, 1);
}

#[tokio::test]
async fn activation_leve_la_lecture_seule_et_pose_le_quota_puis_resiliation() {
    let (app, _) = banc().await;
    let id = app.user_id(ALICE).await;
    essai_fini(&app, id).await;
    assert!(lecture_seule(&app, id).await);
    let mut alice = app.logged_in(ALICE).await;
    let ecrire = [("days", "7")];
    assert_eq!(
        alice
            .post("/settings/donnees/corbeille", &ecrire)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    // S'abonner reste permis en lecture seule.
    let r = alice
        .post(
            "/settings/abonnement/payer",
            &[("palier", "5go-mois"), ("demande", "1")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);

    let now = dashu::time::now();
    let session = json!({"id": "cs_1", "client_reference_id": id.to_string(), "customer": "cus_1", "subscription": "sub_1"});
    assert_eq!(
        evenement(&app, "evt_1", "checkout.session.completed", session).await,
        StatusCode::OK
    );
    assert!(
        lecture_seule(&app, id).await,
        "pas d'abonnement actif encore"
    );
    assert_eq!(
        evenement(
            &app,
            "evt_2",
            "customer.subscription.created",
            abonnement(id, "active", "price_5m", now)
        )
        .await,
        StatusCode::OK
    );
    assert!(!lecture_seule(&app, id).await);
    assert_eq!(quota(&app, id).await, Some(5 * GO));
    assert_eq!(
        alice
            .post("/settings/donnees/corbeille", &ecrire)
            .await
            .status,
        StatusCode::SEE_OTHER
    );
    let page = alice.get("/settings/abonnement").await;
    assert!(page.body.contains("5 Go, au mois"), "{}", page.body);
    assert!(page.body.contains("Gérer mon abonnement"), "{}", page.body);

    // Changement de palier par le portail : le quota suit.
    let mut dix = abonnement(id, "active", "price_10m", now);
    assert_eq!(
        evenement(&app, "evt_3", "customer.subscription.updated", dix.clone()).await,
        StatusCode::OK
    );
    assert_eq!(quota(&app, id).await, Some(10 * GO));

    // Impayé noté, l'accès reste pendant les relances (past_due).
    let facture = json!({"id": "in_2", "customer": "cus_1"});
    assert_eq!(
        evenement(&app, "evt_4", "invoice.payment_failed", facture).await,
        StatusCode::OK
    );
    dix["status"] = json!("past_due");
    assert_eq!(
        evenement(&app, "evt_5", "customer.subscription.updated", dix.clone()).await,
        StatusCode::OK
    );
    assert!(!lecture_seule(&app, id).await);
    assert!(
        alice
            .get("/settings/abonnement")
            .await
            .body
            .contains("paiement a été refusé")
    );

    // Fin (impayé persistant ou résiliation) : lecture seule, rien de supprimé.
    dix["status"] = json!("canceled");
    assert_eq!(
        evenement(&app, "evt_6", "customer.subscription.deleted", dix).await,
        StatusCode::OK
    );
    assert!(lecture_seule(&app, id).await);
    assert_eq!(quota(&app, id).await, Some(10 * GO));
    assert_eq!(
        alice
            .post("/settings/donnees/corbeille", &ecrire)
            .await
            .status,
        StatusCode::FORBIDDEN
    );

    // Console du support.
    let texte = dashu::abonnement::etat(&app.state.db, ALICE).await.unwrap();
    assert!(texte.contains("Client Stripe : cus_1"), "{texte}");
    assert!(texte.contains("État : canceled"), "{texte}");
    assert!(texte.contains("Lecture seule : oui"), "{texte}");
}

#[tokio::test]
async fn evenement_rejoue_ou_plus_ancien_sans_effet() {
    let (app, _) = banc().await;
    let id = app.user_id(ALICE).await;
    let now = dashu::time::now();
    let actif = abonnement(id, "active", "price_2m", now);
    assert_eq!(
        evenement(
            &app,
            "evt_1",
            "customer.subscription.created",
            actif.clone()
        )
        .await,
        StatusCode::OK
    );
    sqlx::query("UPDATE users SET quota_bytes = 7 WHERE id = ?")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    // Le même événement, renvoyé par Stripe : 200, rien ne change.
    assert_eq!(
        evenement(&app, "evt_1", "customer.subscription.created", actif).await,
        StatusCode::OK
    );
    assert_eq!(quota(&app, id).await, Some(7));
    // Un événement plus ancien que l'état connu : ignoré.
    let corps = abonnement(id, "canceled", "price_2m", now);
    assert_eq!(
        evenement_a(
            &app,
            "evt_0",
            "customer.subscription.deleted",
            corps,
            now - 60
        )
        .await,
        StatusCode::OK
    );
    assert!(!lecture_seule(&app, id).await);
}

#[tokio::test]
async fn compte_d_ecole_ignore_sans_options_premium() {
    let (app, recu) = banc().await;
    let id = app.user_id(BOB).await;
    ecole(&app, id, false).await;
    let mut bob = app.logged_in(BOB).await;
    assert_eq!(
        bob.get("/settings/abonnement").await.status,
        StatusCode::NOT_FOUND
    );
    assert!(
        !bob.get("/settings")
            .await
            .body
            .contains("/settings/abonnement")
    );
    let r = bob
        .post(
            "/settings/abonnement/payer",
            &[("palier", "2go-mois"), ("demande", "1")],
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert!(recu.lock().unwrap().is_empty());
    // Un événement pour ce compte : enregistré, sans effet.
    let avant = quota(&app, id).await;
    let objet = abonnement(id, "active", "price_10m", dashu::time::now());
    assert_eq!(
        evenement(&app, "evt_e", "customer.subscription.created", objet).await,
        StatusCode::OK
    );
    assert_eq!(quota(&app, id).await, avant);
    let lignes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM abonnements")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(lignes, 0);
    // Modules : rien de grisé, et jamais 1Life.
    let modules = bob.get("/settings/modules").await.body;
    assert!(!modules.contains("Passer à Premium"), "{modules}");
    assert!(!modules.contains("1Life"), "{modules}");
}

#[tokio::test]
async fn compte_d_ecole_premium_grise_au_mois_sans_lecture_seule() {
    let (app, recu) = banc().await;
    let id = app.user_id(BOB).await;
    ecole(&app, id, true).await;
    let mut bob = app.logged_in(BOB).await;
    let modules = bob.get("/settings/modules").await.body;
    assert!(modules.contains("Passer à Premium"), "{modules}");
    assert!(modules.contains("Connecteur Claude et API"), "{modules}");
    assert!(modules.contains("is-premium"), "{modules}");
    assert!(!modules.contains("1Life"), "{modules}");
    // Au mois seulement.
    let page = bob.get("/settings/abonnement").await.body;
    assert!(page.contains("5 Go, au mois"), "{page}");
    assert!(
        !page.contains("à l&#39;année") && !page.contains("à l'année"),
        "{page}"
    );
    let r = bob
        .post(
            "/settings/abonnement/payer",
            &[("palier", "5go-an"), ("demande", "1")],
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(recu.lock().unwrap().is_empty());
    // Abonné : le quota d'école monte au palier ; la connexion reste fermée.
    let now = dashu::time::now();
    let actif = abonnement(id, "active", "price_5m", now);
    assert_eq!(
        evenement(
            &app,
            "evt_1",
            "customer.subscription.created",
            actif.clone()
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(quota(&app, id).await, Some(5 * GO));
    assert_eq!(
        bob.get("/settings/connexions").await.status,
        StatusCode::NOT_FOUND
    );
    assert!(
        bob.get("/settings/modules")
            .await
            .body
            .contains("ouverture prochaine")
    );
    // Fin : jamais de lecture seule pour un compte d'école.
    let mut fini = actif;
    fini["status"] = json!("canceled");
    assert_eq!(
        evenement(&app, "evt_2", "customer.subscription.deleted", fini).await,
        StatusCode::OK
    );
    assert!(!lecture_seule(&app, id).await);
}

#[tokio::test]
async fn retractation_au_prorata_puis_bouton_absent_apres_14_jours() {
    let (app, recu) = banc().await;
    let id = app.user_id(ALICE).await;
    let now = dashu::time::now();
    let debut = now - 3 * JOUR;
    let objet = abonnement(id, "active", "price_2m", debut);
    assert_eq!(
        evenement(&app, "evt_1", "customer.subscription.created", objet).await,
        StatusCode::OK
    );
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/settings/abonnement").await.body;
    assert!(page.contains("Me rétracter"), "{page}");

    let r = alice.post("/settings/abonnement/retracter", &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let appels = recu.lock().unwrap().clone();
    assert_eq!(appels.len(), 3, "{appels:?}");
    assert_eq!(appels[0].0, Method::GET);
    assert!(
        appels[0].1.starts_with("/v1/invoices?subscription=sub_1"),
        "{}",
        appels[0].1
    );
    // 3 jours (et quelques secondes) utilisés sur 30 : 4 jours comptés.
    assert_eq!(
        (appels[1].0.clone(), appels[1].1.as_str()),
        (Method::POST, "/v1/refunds")
    );
    let attendu = dashu::abonnement::prorata(400, debut, debut + 30 * JOUR, dashu::time::now());
    assert!(attendu > 0 && attendu < 400);
    assert!(
        appels[1].2.contains(&format!("amount={attendu}")),
        "{}",
        appels[1].2
    );
    assert!(
        appels[1].2.contains("payment_intent=pi_1"),
        "{}",
        appels[1].2
    );
    assert_eq!(
        (appels[2].0.clone(), appels[2].1.as_str()),
        (Method::DELETE, "/v1/subscriptions/sub_1")
    );
    assert!(lecture_seule(&app, id).await);
    assert!(
        !alice
            .get("/settings/abonnement")
            .await
            .body
            .contains("Me rétracter")
    );
}

#[tokio::test]
async fn pas_de_retractation_apres_14_jours() {
    let (app, recu) = banc().await;
    let id = app.user_id(ALICE).await;
    let debut = dashu::time::now() - 15 * JOUR;
    let objet = abonnement(id, "active", "price_2m", debut);
    assert_eq!(
        evenement(&app, "evt_1", "customer.subscription.created", objet).await,
        StatusCode::OK
    );
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/settings/abonnement").await.body;
    assert!(page.contains("Gérer mon abonnement"), "{page}");
    assert!(!page.contains("Me rétracter"), "{page}");
    let r = alice.post("/settings/abonnement/retracter", &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert!(recu.lock().unwrap().is_empty());
    assert!(!lecture_seule(&app, id).await);
}

#[tokio::test]
async fn portail_client() {
    let (app, recu) = banc().await;
    let id = app.user_id(ALICE).await;
    let objet = abonnement(id, "active", "price_2m", dashu::time::now() - 20 * JOUR);
    assert_eq!(
        evenement(&app, "evt_1", "customer.subscription.created", objet).await,
        StatusCode::OK
    );
    let mut alice = app.logged_in(ALICE).await;
    let r = alice.post("/settings/abonnement/gerer", &[]).await;
    assert_eq!(r.location(), "https://billing.stripe.com/p/session/bps_1");
    let (_, chemin, corps) = recu.lock().unwrap()[0].clone();
    assert_eq!(chemin, "/v1/billing_portal/sessions");
    assert!(corps.contains("customer=cus_1"), "{corps}");
}

#[tokio::test]
async fn fonction_eteinte_sans_cle_ni_interrupteur() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/settings/abonnement").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("pas encore ouvert"), "{}", page.body);
    assert!(
        !page.body.contains("/settings/abonnement/payer"),
        "{}",
        page.body
    );
    let r = alice
        .post(
            "/settings/abonnement/payer",
            &[("palier", "2go-mois"), ("demande", "1")],
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let corps = br#"{"id":"evt_1","type":"customer.subscription.created","created":1,"data":{"object":{}}}"#;
    let signature = dashu::abonnement::signer(STRIPE_WEBHOOK_SECRET, dashu::time::now(), corps);
    let r = app
        .raw_request(
            Method::POST,
            "/stripe/webhook",
            &[("stripe-signature", &signature)],
            corps.to_vec(),
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[test]
fn config_eteinte_sans_cle_ou_sans_interrupteur() {
    use dashu::config::Env;
    let prix = [
        ("STRIPE_PRIX_2GO_MOIS", "p1"),
        ("STRIPE_PRIX_2GO_AN", "p2"),
        ("STRIPE_PRIX_5GO_MOIS", "p3"),
        ("STRIPE_PRIX_5GO_AN", "p4"),
        ("STRIPE_PRIX_10GO_MOIS", "p5"),
        ("STRIPE_PRIX_10GO_AN", "p6"),
        ("STRIPE_WEBHOOK_SECRET", "whsec_x"),
    ];
    let lire = |extra: &[(&str, &str)]| {
        let mut paires: Vec<(&str, &str)> = prix.to_vec();
        paires.extend_from_slice(extra);
        dashu::config::StripeConfig::from_env(&Env::from_pairs(paires.iter().copied()))
    };
    assert!(
        lire(&[("STRIPE_SECRET_KEY", "sk_test_x")])
            .unwrap()
            .is_none()
    );
    assert!(lire(&[("PAIEMENT_ACTIF", "1")]).unwrap().is_none());
    assert!(
        lire(&[("PAIEMENT_ACTIF", "0"), ("STRIPE_SECRET_KEY", "sk_test_x")])
            .unwrap()
            .is_none()
    );
    let on = lire(&[("PAIEMENT_ACTIF", "1"), ("STRIPE_SECRET_KEY", "sk_test_x")])
        .unwrap()
        .unwrap();
    assert_eq!(on.prix[5], "p6");
    assert!(!format!("{on:?}").contains("sk_test_x"));
    assert!(!format!("{on:?}").contains("whsec_x"));
    // Allumé sans un prix : le serveur refuse de démarrer.
    let sans = dashu::config::StripeConfig::from_env(&Env::from_pairs([
        ("PAIEMENT_ACTIF", "1"),
        ("STRIPE_SECRET_KEY", "sk_test_x"),
    ]));
    assert!(sans.is_err());
}
