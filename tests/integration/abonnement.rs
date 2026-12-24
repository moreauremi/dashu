//! Abonnement Stripe (src/abonnement.rs), contre un faux Stripe local : aucun
//! appel ne part vers api.stripe.com.

use std::sync::{Arc, Mutex};

use axum::http::{HeaderMap, Method, StatusCode, Uri};
use serde_json::json;

use crate::common::{ALICE, BOB, PASSWORD, STRIPE_WEBHOOK_SECRET, TestApp};

/// Ce que le faux Stripe a reçu : méthode, chemin (avec la requête), corps,
/// clé d'idempotence. Les relectures d'abonnement (GET) n'y sont pas.
type Recu = Arc<Mutex<Vec<(Method, String, String, Option<String>)>>>;

const GO: i64 = 1024 * 1024 * 1024;
const JOUR: i64 = 24 * 3600;

/// Le faux Stripe. `PUT /test/abonnement` pose l'état réel de l'abonnement,
/// que rend `GET /v1/subscriptions/{id}` ; `"refuser": true` fait échouer sa
/// résiliation.
async fn faux_stripe() -> (String, Recu) {
    let recu: Recu = Arc::default();
    let vu = recu.clone();
    let etat: Arc<Mutex<serde_json::Value>> = Arc::default();
    let router = axum::Router::new().fallback(
        move |method: Method, uri: Uri, entetes: HeaderMap, corps: String| {
            let (vu, etat) = (vu.clone(), etat.clone());
            async move {
                let chemin = uri
                    .path_and_query()
                    .map(ToString::to_string)
                    .unwrap_or_default();
                let abonnement = uri.path().starts_with("/v1/subscriptions/");
                if method == Method::PUT {
                    *etat.lock().unwrap() = serde_json::from_str(&corps).unwrap();
                    return (StatusCode::OK, axum::Json(json!({})));
                }
                if abonnement && method == Method::GET {
                    return (StatusCode::OK, axum::Json(etat.lock().unwrap().clone()));
                }
                let cle = entetes
                    .get("idempotency-key")
                    .map(|v| v.to_str().unwrap().to_string());
                vu.lock()
                    .unwrap()
                    .push((method.clone(), chemin.clone(), corps, cle));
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
                    _ if abonnement => {
                        let mut etat = etat.lock().unwrap();
                        if etat["refuser"] == json!(true) {
                            return (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(json!({})));
                        }
                        etat["status"] = json!("canceled");
                        etat.clone()
                    }
                    _ => json!({}),
                };
                (StatusCode::OK, axum::Json(reponse))
            }
        },
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, recu)
}

async fn banc() -> (TestApp, Recu) {
    let (base, recu) = faux_stripe().await;
    (TestApp::with_stripe(&base).await, recu)
}

/// Pose l'état réel de l'abonnement chez le faux Stripe.
async fn chez_stripe(app: &TestApp, objet: &serde_json::Value) {
    let api = &app.state.config.stripe.as_ref().unwrap().api;
    app.state
        .http
        .put(format!("{api}/test/abonnement"))
        .body(objet.to_string())
        .send()
        .await
        .unwrap();
}

/// Envoie un événement signé au webhook, signé à `t`, sans toucher à l'état
/// réel chez Stripe.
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

/// Un événement, l'abonnement qu'il porte étant aussi l'état réel chez Stripe.
async fn evenement(app: &TestApp, id: &str, genre: &str, objet: serde_json::Value) -> StatusCode {
    if genre.starts_with("customer.subscription.") {
        chez_stripe(app, &objet).await;
    }
    evenement_a(app, id, genre, objet, dashu::time::now()).await
}

/// Le jeton que `payer` aurait posé pour ce compte (voir [`abonnement`]).
async fn demande(app: &TestApp, compte: i64) {
    sqlx::query(
        "INSERT INTO abonnement_demandes (compte_id, palier, demande_le, jeton) VALUES (?, 'premium-mois', 0, ?)",
    )
    .bind(compte)
    .bind(format!("ref_{compte}"))
    .execute(&app.state.db)
    .await
    .unwrap();
}

/// Un abonnement Stripe tel que l'envoie `customer.subscription.*`, avec le
/// jeton de [`demande`].
fn abonnement(compte: i64, statut: &str, prix: &str, debut: i64) -> serde_json::Value {
    json!({
        "id": "sub_1", "object": "subscription", "customer": "cus_1", "status": statut,
        "metadata": {"ref": format!("ref_{compte}")}, "start_date": debut,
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

async fn statut(app: &TestApp, id: i64) -> Option<String> {
    sqlx::query_scalar("SELECT statut FROM abonnements WHERE compte_id = ?")
        .bind(id)
        .fetch_optional(&app.state.db)
        .await
        .unwrap()
}

/// Un essai fini hier (compte invité) : le compte est en lecture seule.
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
    assert!(page.body.contains("Ultra, à l"), "{}", page.body);

    // Sans la case de début immédiat : rien ne part chez Stripe.
    let refus = alice
        .post("/settings/abonnement/payer", &[("palier", "premium-an")])
        .await;
    assert_eq!(refus.status, StatusCode::SEE_OTHER);
    assert_eq!(refus.location(), "/settings/abonnement");
    assert!(recu.lock().unwrap().is_empty());

    let r = alice
        .post(
            "/settings/abonnement/payer",
            &[("palier", "premium-an"), ("demande", "1")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(r.location(), "https://checkout.stripe.com/c/pay/cs_test_1");
    let (methode, chemin, corps, _) = recu.lock().unwrap()[0].clone();
    assert_eq!(
        (methode, chemin.as_str()),
        (Method::POST, "/v1/checkout/sessions")
    );
    let champs: Vec<(String, String)> = form_urlencoded::parse(corps.as_bytes())
        .into_owned()
        .collect();
    let champ = |k: &str| champs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    assert_eq!(champ("mode"), Some("subscription"));
    assert_eq!(champ("line_items[0][price]"), Some("price_pa"));
    assert_eq!(champ("line_items[0][quantity]"), Some("1"));
    // Stripe ne reçoit jamais le numéro du compte, seulement un jeton
    // aléatoire gardé avec la demande expresse (et sa date).
    let jeton: String = sqlx::query_scalar(
        "SELECT jeton FROM abonnement_demandes WHERE compte_id = ? AND demande_le > 0",
    )
    .bind(id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(jeton.len(), 64);
    assert_eq!(champ("client_reference_id"), Some(jeton.as_str()));
    assert_eq!(
        champ("subscription_data[metadata][ref]"),
        Some(jeton.as_str())
    );
    assert!(!corps.contains("compte"), "{corps}");
    assert_eq!(champ("customer_email"), Some(ALICE));
    assert_eq!(champ("customer"), None);
    assert_eq!(
        champ("success_url"),
        Some("http://localhost:3000/settings/abonnement?paiement=ok")
    );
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
async fn deja_abonne_payer_mene_au_portail() {
    let (app, recu) = banc().await;
    let id = app.user_id(ALICE).await;
    demande(&app, id).await;
    let objet = abonnement(id, "active", "price_pm", dashu::time::now());
    assert_eq!(
        evenement(&app, "evt_1", "customer.subscription.created", objet).await,
        StatusCode::OK
    );
    let mut alice = app.logged_in(ALICE).await;
    let r = alice
        .post(
            "/settings/abonnement/payer",
            &[("palier", "ultra-mois"), ("demande", "1")],
        )
        .await;
    assert_eq!(r.location(), "https://billing.stripe.com/p/session/bps_1");
    let appels = recu.lock().unwrap().clone();
    assert_eq!(appels.len(), 1, "{appels:?}");
    assert_eq!(appels[0].1, "/v1/billing_portal/sessions");
}

#[tokio::test]
async fn signature_valide_invalide_et_trop_vieille() {
    let (app, _) = banc().await;
    let id = app.user_id(ALICE).await;
    demande(&app, id).await;
    let objet = abonnement(id, "active", "price_pm", dashu::time::now());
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
async fn compte_invite_abonne_puis_fin_lecture_seule_et_quota_par_defaut() {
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
            &[("palier", "premium-mois"), ("demande", "1")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let jeton: String =
        sqlx::query_scalar("SELECT jeton FROM abonnement_demandes WHERE compte_id = ?")
            .bind(id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();

    let now = dashu::time::now();
    let session = json!({"id": "cs_1", "client_reference_id": jeton, "customer": "cus_1", "subscription": "sub_1"});
    assert_eq!(
        evenement(&app, "evt_1", "checkout.session.completed", session).await,
        StatusCode::OK
    );
    assert!(
        lecture_seule(&app, id).await,
        "pas d'abonnement actif encore"
    );
    // L'abonnement n'est relié que par le client (pas de jeton) : la session
    // l'a fait.
    let mut cinq = abonnement(id, "active", "price_pm", now);
    cinq["metadata"] = json!({});
    assert_eq!(
        evenement(&app, "evt_2", "customer.subscription.created", cinq).await,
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
    assert!(page.body.contains("Premium, au mois"), "{}", page.body);
    assert!(page.body.contains("Gérer mon abonnement"), "{}", page.body);

    // Changement de palier par le portail : le quota suit.
    let mut dix = abonnement(id, "active", "price_um", now);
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

    // Fin : compte invité à l'essai fini, donc lecture seule ; quota par
    // défaut ; rien de supprimé.
    dix["status"] = json!("canceled");
    assert_eq!(
        evenement(&app, "evt_6", "customer.subscription.deleted", dix).await,
        StatusCode::OK
    );
    assert!(lecture_seule(&app, id).await);
    assert_eq!(quota(&app, id).await, None);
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
async fn ancien_compte_abonne_puis_fin_revient_a_son_etat() {
    let (app, _) = banc().await;
    let id = app.user_id(ALICE).await;
    demande(&app, id).await;
    let mut objet = abonnement(id, "active", "price_um", dashu::time::now());
    assert_eq!(
        evenement(
            &app,
            "evt_1",
            "customer.subscription.created",
            objet.clone()
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(quota(&app, id).await, Some(10 * GO));
    objet["status"] = json!("canceled");
    assert_eq!(
        evenement(&app, "evt_2", "customer.subscription.deleted", objet).await,
        StatusCode::OK
    );
    // Jamais de lecture seule pour un compte sans essai ; quota par défaut.
    assert!(!lecture_seule(&app, id).await);
    assert_eq!(quota(&app, id).await, None);
    let mut alice = app.logged_in(ALICE).await;
    assert_eq!(
        alice
            .post("/settings/donnees/corbeille", &[("days", "7")])
            .await
            .status,
        StatusCode::SEE_OTHER
    );
}

#[tokio::test]
async fn evenement_rejoue_ou_desordonne_suit_l_etat_reel() {
    let (app, _) = banc().await;
    let id = app.user_id(ALICE).await;
    demande(&app, id).await;
    let now = dashu::time::now();
    let actif = abonnement(id, "active", "price_pm", now);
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
    // Un vieil événement « terminé » arrive après coup, dans la même
    // seconde : l'état relu chez Stripe (actif) l'emporte.
    let corps = abonnement(id, "canceled", "price_pm", now);
    assert_eq!(
        evenement_a(&app, "evt_0", "customer.subscription.deleted", corps, now).await,
        StatusCode::OK
    );
    assert_eq!(statut(&app, id).await.as_deref(), Some("active"));
    assert_eq!(quota(&app, id).await, Some(5 * GO));
}

#[tokio::test]
async fn la_fin_d_un_ancien_abonnement_ne_coupe_pas_le_nouveau() {
    let (app, _) = banc().await;
    let id = app.user_id(ALICE).await;
    demande(&app, id).await;
    let now = dashu::time::now();
    let mut nouveau = abonnement(id, "active", "price_pm", now);
    nouveau["id"] = json!("sub_2");
    assert_eq!(
        evenement(&app, "evt_1", "customer.subscription.created", nouveau).await,
        StatusCode::OK
    );
    // `sub_1`, terminé avant `sub_2`, est annoncé après lui.
    let ancien = abonnement(id, "canceled", "price_pm", now - JOUR);
    assert_eq!(
        evenement(&app, "evt_2", "customer.subscription.deleted", ancien).await,
        StatusCode::OK
    );
    assert_eq!(statut(&app, id).await.as_deref(), Some("active"));
    assert_eq!(quota(&app, id).await, Some(5 * GO));
    // La fin du nouveau, elle, compte.
    let mut fini = abonnement(id, "canceled", "price_pm", now);
    fini["id"] = json!("sub_2");
    assert_eq!(
        evenement(&app, "evt_3", "customer.subscription.deleted", fini).await,
        StatusCode::OK
    );
    assert_eq!(statut(&app, id).await.as_deref(), Some("canceled"));
}

#[tokio::test]
async fn compte_d_ecole_ignore_sans_options_premium() {
    let (app, recu) = banc().await;
    let id = app.user_id(BOB).await;
    ecole(&app, id, false).await;
    demande(&app, id).await;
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
            &[("palier", "premium-mois"), ("demande", "1")],
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert!(recu.lock().unwrap().is_empty());
    // Un événement pour ce compte : enregistré, sans effet.
    let avant = quota(&app, id).await;
    let objet = abonnement(id, "active", "price_um", dashu::time::now());
    assert_eq!(
        evenement(&app, "evt_e", "customer.subscription.created", objet).await,
        StatusCode::OK
    );
    assert_eq!(quota(&app, id).await, avant);
    assert_eq!(statut(&app, id).await, None);
    // Modules : rien de grisé, et jamais 1Life.
    let modules = bob.get("/settings/modules").await.body;
    assert!(!modules.contains("is-premium"), "{modules}");
    assert!(!modules.contains("1Life"), "{modules}");
}

#[tokio::test]
async fn compte_d_ecole_premium_grise_sans_achat() {
    let (app, recu) = banc().await;
    let id = app.user_id(BOB).await;
    ecole(&app, id, true).await;
    demande(&app, id).await;
    let mut bob = app.logged_in(BOB).await;
    let modules = bob.get("/settings/modules").await.body;
    assert!(
        modules.contains("Premium : bientôt disponible"),
        "{modules}"
    );
    assert!(modules.contains("Connecteur Claude et API"), "{modules}");
    assert!(modules.contains("is-premium"), "{modules}");
    assert!(!modules.contains("Passer à Premium"), "{modules}");
    assert!(!modules.contains("1Life"), "{modules}");
    // La carte dit « bientôt disponible », sans bouton d'achat.
    let page = bob.get("/settings/abonnement").await.body;
    assert!(page.contains("Premium\u{a0}: bientôt disponible"), "{page}");
    assert!(!page.contains("/settings/abonnement/payer"), "{page}");
    // Le serveur refuse aussi l'achat.
    for palier in ["premium-mois", "premium-an"] {
        let r = bob
            .post(
                "/settings/abonnement/payer",
                &[("palier", palier), ("demande", "1")],
            )
            .await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
    assert!(recu.lock().unwrap().is_empty());
    // Un événement pour ce compte : sans effet.
    let avant = quota(&app, id).await;
    let objet = abonnement(id, "active", "price_pm", dashu::time::now());
    assert_eq!(
        evenement(&app, "evt_1", "customer.subscription.created", objet).await,
        StatusCode::OK
    );
    assert_eq!(quota(&app, id).await, avant);
    assert_eq!(statut(&app, id).await, None);
    assert!(!lecture_seule(&app, id).await);
}

#[tokio::test]
async fn suppression_arrete_l_abonnement_et_le_numero_reutilise_ne_recoit_rien() {
    let (app, recu) = banc().await;
    let id = app.user_id(BOB).await;
    demande(&app, id).await;
    let mut objet = abonnement(id, "active", "price_um", dashu::time::now());
    objet["refuser"] = json!(true);
    assert_eq!(
        evenement(
            &app,
            "evt_1",
            "customer.subscription.created",
            objet.clone()
        )
        .await,
        StatusCode::OK
    );
    let mut bob = app.logged_in(BOB).await;
    // Stripe refuse la résiliation : le compte n'est pas supprimé.
    let refus = bob
        .post("/settings/donnees/supprimer", &[("password", PASSWORD)])
        .await;
    assert_ne!(refus.location(), "/login?compte=supprime");
    assert_eq!(app.user_id(BOB).await, id);
    // Stripe répond : l'abonnement est arrêté, puis le compte supprimé.
    objet["refuser"] = json!(false);
    chez_stripe(&app, &objet).await;
    let fait = bob
        .post("/settings/donnees/supprimer", &[("password", PASSWORD)])
        .await;
    assert_eq!(fait.location(), "/login?compte=supprime", "{}", fait.body);
    // L'abonnement arrêté (deux fois : le refus, puis l'essai), puis le
    // client Stripe supprimé : carte et adresse ne restent pas chez Stripe.
    let appels: Vec<_> = recu
        .lock()
        .unwrap()
        .iter()
        .map(|(m, c, _, k)| (m.clone(), c.clone(), k.clone()))
        .collect();
    let sub = (
        Method::DELETE,
        "/v1/subscriptions/sub_1".to_string(),
        Some("suppression-sub_1".to_string()),
    );
    let client = (
        Method::DELETE,
        "/v1/customers/cus_1".to_string(),
        Some("suppression-cus_1".to_string()),
    );
    assert_eq!(appels, [sub.clone(), sub, client]);
    // SQLite redonne le même numéro à un nouveau compte : les événements de
    // l'ancien abonnement (jeton, client) ne le touchent pas.
    app.add_user("carol@example.test").await;
    let carol = app.user_id("carol@example.test").await;
    assert_eq!(carol, id, "numéro réutilisé");
    objet["status"] = json!("canceled");
    assert_eq!(
        evenement(
            &app,
            "evt_2",
            "customer.subscription.deleted",
            objet.clone()
        )
        .await,
        StatusCode::OK
    );
    objet["status"] = json!("active");
    assert_eq!(
        evenement(&app, "evt_3", "customer.subscription.updated", objet).await,
        StatusCode::OK
    );
    let session =
        json!({"id": "cs_1", "client_reference_id": format!("ref_{id}"), "customer": "cus_1"});
    assert_eq!(
        evenement(&app, "evt_4", "checkout.session.completed", session).await,
        StatusCode::OK
    );
    assert_eq!(statut(&app, carol).await, None);
    assert_eq!(quota(&app, carol).await, None);
}

#[tokio::test]
async fn retractation_au_prorata_puis_bouton_absent_apres_14_jours() {
    let (app, recu) = banc().await;
    let id = app.user_id(ALICE).await;
    demande(&app, id).await;
    let now = dashu::time::now();
    let debut = now - 3 * JOUR;
    let objet = abonnement(id, "active", "price_pm", debut);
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
    assert_eq!(
        appels[1].3.as_deref(),
        Some("retractation-remboursement-sub_1")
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
    assert_eq!(
        appels[2].3.as_deref(),
        Some("retractation-resiliation-sub_1")
    );
    // Compte sans essai : il revient à son état d'avant, jamais en lecture seule.
    assert!(!lecture_seule(&app, id).await);
    assert!(
        !alice
            .get("/settings/abonnement")
            .await
            .body
            .contains("Me rétracter")
    );
    // Second clic : rien ne repart chez Stripe.
    alice.post("/settings/abonnement/retracter", &[]).await;
    assert_eq!(recu.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn retractation_deja_en_cours_ne_rembourse_pas_deux_fois() {
    let (app, recu) = banc().await;
    let id = app.user_id(ALICE).await;
    demande(&app, id).await;
    let objet = abonnement(id, "active", "price_pm", dashu::time::now() - JOUR);
    assert_eq!(
        evenement(&app, "evt_1", "customer.subscription.created", objet).await,
        StatusCode::OK
    );
    // Un premier clic tient le verrou (requête encore en cours).
    sqlx::query("UPDATE abonnements SET retracte_le = 1 WHERE compte_id = ?")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let mut alice = app.logged_in(ALICE).await;
    let r = alice.post("/settings/abonnement/retracter", &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert!(recu.lock().unwrap().is_empty());
    assert_eq!(statut(&app, id).await.as_deref(), Some("active"));
}

#[tokio::test]
async fn pas_de_retractation_apres_14_jours() {
    let (app, recu) = banc().await;
    let id = app.user_id(ALICE).await;
    demande(&app, id).await;
    let debut = dashu::time::now() - 15 * JOUR;
    let objet = abonnement(id, "active", "price_pm", debut);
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
    assert_eq!(statut(&app, id).await.as_deref(), Some("active"));
}

#[tokio::test]
async fn portail_client() {
    let (app, recu) = banc().await;
    let id = app.user_id(ALICE).await;
    demande(&app, id).await;
    let objet = abonnement(id, "active", "price_pm", dashu::time::now() - 20 * JOUR);
    assert_eq!(
        evenement(&app, "evt_1", "customer.subscription.created", objet).await,
        StatusCode::OK
    );
    let mut alice = app.logged_in(ALICE).await;
    let r = alice.post("/settings/abonnement/gerer", &[]).await;
    assert_eq!(r.location(), "https://billing.stripe.com/p/session/bps_1");
    let (_, chemin, corps, _) = recu.lock().unwrap()[0].clone();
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
            &[("palier", "premium-mois"), ("demande", "1")],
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
        ("STRIPE_PRIX_PREMIUM_MOIS", "p1"),
        ("STRIPE_PRIX_PREMIUM_AN", "p2"),
        ("STRIPE_PRIX_ULTRA_MOIS", "p3"),
        ("STRIPE_PRIX_ULTRA_AN", "p4"),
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
    assert_eq!(on.prix.len(), 4);
    assert_eq!(on.prix[3], "p4");
    assert!(!format!("{on:?}").contains("sk_test_x"));
    assert!(!format!("{on:?}").contains("whsec_x"));
    // Allumé sans un prix : le serveur refuse de démarrer.
    let sans = dashu::config::StripeConfig::from_env(&Env::from_pairs([
        ("PAIEMENT_ACTIF", "1"),
        ("STRIPE_SECRET_KEY", "sk_test_x"),
    ]));
    assert!(sans.is_err());
}

/// Paiement allumé : Basic n'a ni connecteur ni API ; Premium les ouvre,
/// Ultra ajoute la Mémoire ; la résiliation ramène aux droits Basic.
/// L'administrateur et l'octroi à la main gardent le connecteur.
#[tokio::test]
async fn niveau_donne_les_droits_et_la_resiliation_les_retire() {
    let (app, _) = banc().await;
    let id = app.user_id(BOB).await;
    demande(&app, id).await;
    let droits = |app: &TestApp| {
        let state = app.state.clone();
        async move {
            let api = dashu::abonnement::api_permise(&state, id).await.unwrap();
            let memoire = dashu::registry::granted(&state.db, id)
                .await
                .unwrap()
                .contains(&"memoire".to_string());
            (api, memoire)
        }
    };
    let mut bob = app.logged_in(BOB).await;
    assert_eq!(droits(&app).await, (false, false));
    assert_eq!(
        bob.get("/settings/connexions").await.status,
        StatusCode::NOT_FOUND
    );
    let modules = bob.get("/settings/modules").await.body;
    assert!(modules.contains("Avec Premium"), "{modules}");
    assert!(modules.contains("Voir les abonnements"), "{modules}");
    let page = bob.get("/settings/abonnement").await.body;
    assert!(page.contains("niveau is-current"), "{page}");
    assert!(page.contains("Ultra"), "{page}");

    let mut objet = abonnement(id, "active", "price_pm", dashu::time::now());
    assert_eq!(
        evenement(
            &app,
            "evt_1",
            "customer.subscription.created",
            objet.clone()
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(droits(&app).await, (true, false));
    assert_eq!(bob.get("/settings/connexions").await.status, StatusCode::OK);
    objet["items"]["data"][0]["price"]["id"] = json!("price_ua");
    assert_eq!(
        evenement(
            &app,
            "evt_2",
            "customer.subscription.updated",
            objet.clone()
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(droits(&app).await, (true, true));
    assert_eq!(quota(&app, id).await, Some(10 * GO));

    objet["status"] = json!("canceled");
    assert_eq!(
        evenement(&app, "evt_3", "customer.subscription.deleted", objet).await,
        StatusCode::OK
    );
    assert_eq!(droits(&app).await, (false, false));
    assert_eq!(quota(&app, id).await, None);

    // L'octroi à la main (comptes d'avant) et l'administrateur.
    assert!(
        dashu::registry::grant(&app.state.db, BOB, dashu::registry::DROIT_API)
            .await
            .unwrap()
    );
    assert_eq!(droits(&app).await, (true, false));
    let alice = app.user_id(ALICE).await;
    assert!(
        dashu::abonnement::api_permise(&app.state, alice)
            .await
            .unwrap()
    );
}

/// Paiement éteint : rien ne change, tout compte personnel a le connecteur.
#[tokio::test]
async fn paiement_eteint_droits_inchanges() {
    let app = TestApp::new().await;
    let id = app.user_id(BOB).await;
    assert!(
        dashu::abonnement::api_permise(&app.state, id)
            .await
            .unwrap()
    );
    let mut bob = app.logged_in(BOB).await;
    assert_eq!(bob.get("/settings/connexions").await.status, StatusCode::OK);
    assert!(
        !bob.get("/settings/modules")
            .await
            .body
            .contains("is-premium")
    );
}

/// Rétractation : remboursement fait, arrêt en échec, nouvel essai. Le
/// remboursement n'est demandé qu'une fois ; le second essai ne refait que
/// l'arrêt, même hors des 14 jours.
#[tokio::test]
async fn retractation_rembourse_une_fois_puis_ne_refait_que_l_arret() {
    let (app, recu) = banc().await;
    let id = app.user_id(ALICE).await;
    demande(&app, id).await;
    let mut objet = abonnement(id, "active", "price_pm", dashu::time::now() - 2 * JOUR);
    objet["refuser"] = json!(true);
    assert_eq!(
        evenement(
            &app,
            "evt_1",
            "customer.subscription.created",
            objet.clone()
        )
        .await,
        StatusCode::OK
    );
    let mut alice = app.logged_in(ALICE).await;
    alice.post("/settings/abonnement/retracter", &[]).await;
    assert_eq!(statut(&app, id).await.as_deref(), Some("active"));
    let page = alice.get("/settings/abonnement").await.body;
    assert!(page.contains("Me rétracter"), "{page}");

    // Plus tard (le délai de 14 jours est même passé), Stripe répond.
    sqlx::query("UPDATE abonnements SET debut = debut - 20 * 86400 WHERE compte_id = ?")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    objet["refuser"] = json!(false);
    chez_stripe(&app, &objet).await;
    alice.post("/settings/abonnement/retracter", &[]).await;
    assert_eq!(statut(&app, id).await.as_deref(), Some("canceled"));
    let chemins: Vec<String> = recu
        .lock()
        .unwrap()
        .iter()
        .map(|(m, c, _, _)| format!("{m} {c}"))
        .collect();
    let remboursements = chemins.iter().filter(|c| c.contains("/v1/refunds")).count();
    let factures = chemins
        .iter()
        .filter(|c| c.contains("/v1/invoices"))
        .count();
    let arrets = chemins
        .iter()
        .filter(|c| *c == "DELETE /v1/subscriptions/sub_1")
        .count();
    assert_eq!((factures, remboursements, arrets), (1, 1, 2), "{chemins:?}");
    // Arrêté : plus rien à rétracter.
    alice.post("/settings/abonnement/retracter", &[]).await;
    assert_eq!(recu.lock().unwrap().len(), 4);
}

/// Paiement éteint avec un abonnement encore actif : la suppression du
/// compte n'est pas bloquée (droit à l'effacement), et les identifiants
/// Stripe restent listés pour Rémi.
#[tokio::test]
async fn paiement_eteint_suppression_permise_et_orphelin_liste() {
    let app = TestApp::new().await;
    let id = app.user_id(BOB).await;
    assert_eq!(
        dashu::abonnement::orphelins(&app.state.db).await.unwrap(),
        "Aucun abonnement orphelin.\n"
    );
    sqlx::query(
        "INSERT INTO abonnements (compte_id, client_stripe, abonnement_stripe, statut, maj_le)
         VALUES (?, 'cus_9', 'sub_9', 'active', 0)",
    )
    .bind(id)
    .execute(&app.state.db)
    .await
    .unwrap();
    let mut bob = app.logged_in(BOB).await;
    let fait = bob
        .post("/settings/donnees/supprimer", &[("password", PASSWORD)])
        .await;
    assert_eq!(fait.location(), "/login?compte=supprime", "{}", fait.body);
    let liste = dashu::abonnement::orphelins(&app.state.db).await.unwrap();
    assert!(liste.contains("cus_9  abonnement : sub_9"), "{liste}");
    assert!(!liste.contains(BOB), "{liste}");
}

/// Le premier démarrage paiement allumé autorise les comptes personnels
/// d'avant (sans essai) au connecteur, une seule fois.
#[tokio::test]
async fn octroi_api_au_premier_allumage_une_seule_fois() {
    let (app, _) = banc().await;
    let bob = app.user_id(BOB).await;
    let invite = app.user_id(ALICE).await;
    essai_fini(&app, invite).await;
    assert!(
        !dashu::abonnement::api_permise(&app.state, bob)
            .await
            .unwrap()
    );
    let n = dashu::abonnement::octroi_premier_allumage(&app.state.db)
        .await
        .unwrap();
    assert_eq!(n, 1, "Bob seul : Alice a un essai");
    assert!(
        dashu::abonnement::api_permise(&app.state, bob)
            .await
            .unwrap()
    );
    // Un compte créé ensuite reste Basic, même après un redémarrage.
    app.add_user("carol@example.test").await;
    let carol = app.user_id("carol@example.test").await;
    assert_eq!(
        dashu::abonnement::octroi_premier_allumage(&app.state.db)
            .await
            .unwrap(),
        0
    );
    assert!(
        !dashu::abonnement::api_permise(&app.state, carol)
            .await
            .unwrap()
    );
}
