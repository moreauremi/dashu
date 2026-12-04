//! Module Portfolio (SPEC, « Module Portfolio ») : widget, page « Synthèses »,
//! commandes, réglage dans Réglages › Instance.
//!
//! Le pilote du portfolio est remplacé par un faux pilote local, qui répond
//! comme le contrat (`pilot.openapi.yaml` du dépôt du portfolio) et retient
//! chaque requête. Aucun appel réel.

mod common;

use std::collections::VecDeque;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use common::*;
use serde_json::{Value, json};

/// Le jeton `dashu` des tests : il ne doit sortir de dashu que vers le pilote.
const TOKEN: &str = "jeton-dashu-de-test-Zx81_qPw-0123456789abcdefg";
/// Délai de lecture des tests (5 secondes en vrai).
const TIMEOUT: Duration = Duration::from_millis(800);

// ---------------------------------------------------------------------
// Le faux pilote
// ---------------------------------------------------------------------

/// Une requête reçue par le faux pilote.
#[derive(Clone, Debug)]
struct Seen {
    method: String,
    path: String,
    authorization: String,
    body: Value,
}

#[derive(Default)]
struct FakeState {
    seen: Vec<Seen>,
    /// Réponses imposées aux prochaines requêtes vers ce chemin (statut, corps).
    replies: VecDeque<(String, u16, Value)>,
    /// Délai avant chaque réponse.
    slow: Option<Duration>,
    /// GoatCounter configuré (sinon /api/visites répond 503).
    goatcounter: bool,
}

#[derive(Clone)]
struct Fake {
    base: String,
    state: Arc<Mutex<FakeState>>,
}

impl Fake {
    fn seen(&self) -> Vec<Seen> {
        self.state.lock().unwrap().seen.clone()
    }

    fn calls(&self, method: &str, path: &str) -> Vec<Seen> {
        self.seen()
            .into_iter()
            .filter(|s| s.method == method && s.path == path)
            .collect()
    }

    /// La prochaine requête vers `path` reçoit cette réponse.
    fn reply(&self, path: &str, status: u16, body: Value) {
        self.state
            .lock()
            .unwrap()
            .replies
            .push_back((path.into(), status, body));
    }

    fn slow(&self, delay: Duration) {
        self.state.lock().unwrap().slow = Some(delay);
    }
}

fn etat() -> Value {
    json!({
        "site": { "sha": "4f2a9c1e0b", "version": "20261207-070412-4f2a9c1" },
        "collecte": {
            "derniere": "Mon 2026-12-07 07:09:31 CET",
            "resultat": "success",
            "prochaine": "Mon 2026-12-14 07:00:00 CET"
        },
        "sujets": [
            { "id": "cybersecurite", "nom": "Cybersécurité", "miseAJour": "2026-12-07", "derniereSynthese": "2099-01-01", "aTraiter": 14 },
            { "id": "intelligence-artificielle", "nom": "Intelligence artificielle", "miseAJour": "2026-12-07", "derniereSynthese": null, "aTraiter": 18 }
        ],
        "echangesEmail": 1
    })
}

fn actualites() -> Value {
    json!([
        { "n": 1, "id": "8399b40c8498", "date": "2026-11-30", "titre": "Frigos piratés", "source": "UnderNews", "url": "https://example.test/frigos", "resume": "Des frigos connectés.", "tags": [] },
        { "n": 2, "id": "945d7e914e36", "date": "2026-11-29", "titre": "Bulletin CERTFR-2026-ACT-050", "source": "CERT-FR", "url": "javascript:alert(1)", "resume": "", "tags": [] },
        { "n": 3, "id": "a1b2c3d4e5f6", "date": "2026-11-28", "titre": "WP Rocket : faille <critique>", "source": "Veille", "url": "https://example.test/wp", "resume": "", "tags": [] }
    ])
}

/// Le faux pilote : le contrat, sans aucune logique du portfolio.
async fn pilot(State(state): State<Arc<Mutex<FakeState>>>, request: Request) -> Response {
    let method = request.method().to_string();
    let path = request.uri().path().to_string();
    let query = request.uri().query().unwrap_or_default().to_string();
    let authorization = request
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let bytes = axum::body::to_bytes(request.into_body(), 1 << 20)
        .await
        .unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let (slow, imposed, goatcounter) = {
        let mut s = state.lock().unwrap();
        s.seen.push(Seen {
            method: method.clone(),
            path: path.clone(),
            authorization: authorization.clone(),
            body: body.clone(),
        });
        let imposed = s
            .replies
            .iter()
            .position(|(p, _, _)| *p == path)
            .and_then(|i| s.replies.remove(i));
        (s.slow, imposed, s.goatcounter)
    };
    if let Some(delay) = slow {
        tokio::time::sleep(delay).await;
    }
    if authorization != format!("Bearer {TOKEN}") {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "erreur": "Jeton manquant ou invalide." })),
        )
            .into_response();
    }
    if let Some((_, status, body)) = imposed {
        return (StatusCode::from_u16(status).unwrap(), Json(body)).into_response();
    }
    let ok = |value: Value| Json(value).into_response();
    let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match (method.as_str(), segments.as_slice()) {
        ("GET", ["api", "etat"]) => ok(etat()),
        ("GET", ["api", "visites"]) if goatcounter => {
            assert_eq!(query, "jours=30");
            ok(json!({ "jours": 30, "total": 412, "pages": [], "provenance": [] }))
        }
        ("GET", ["api", "visites"]) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "erreur": "Statistiques indisponibles : jeton GoatCounter absent." })),
        )
            .into_response(),
        ("GET", ["api", "veille", _, "actualites"]) => {
            assert_eq!(query, "a_traiter=true");
            ok(actualites())
        }
        ("DELETE", ["api", "veille", _, "actualites", _]) => ok(json!({ "sha": "9b1c2d3" })),
        ("POST", ["api", "veille", "collecte"]) => ok(json!({ "lancee": true })),
        ("POST", ["api", "syntheses"]) => ok(json!({
            "id": 12,
            "sujet": body["sujet"],
            "titre": "Objets connectés et PME",
            "texte": "Premier paragraphe.\n\nDeuxième paragraphe, à reformuler.",
            "sources": [{ "titre": "Frigos piratés", "source": "UnderNews", "url": "https://example.test/frigos" }]
        })),
        ("POST", ["api", "syntheses", _, "reformuler"]) => {
            ok(json!({ "texte": "Second paragraphe, reformulé." }))
        }
        ("POST", ["api", "syntheses", _, "publier"]) => {
            ok(json!({ "publie": true, "sha": "1a2b3c" }))
        }
        ("DELETE", ["api", "syntheses", _]) => ok(json!({ "abandonne": true })),
        ("POST", ["api", "publier"]) => ok(json!({
            "sortie": "Publication de 4f2a9c1…\nEn ligne : 20261207-101500-4f2a9c1."
        })),
        ("POST", ["api", "retour-arriere"]) => ok(json!({
            "sortie": "Retour arrière : 20261207-101500-4f2a9c1 → 20261207-070412-77d0e2b."
        })),
        _ => (
            StatusCode::NOT_FOUND,
            Json(json!({ "erreur": "Route inconnue." })),
        )
            .into_response(),
    }
}

/// Démarre le faux pilote sur un port libre.
async fn fake_pilot() -> Fake {
    let state = Arc::new(Mutex::new(FakeState {
        goatcounter: true,
        ..FakeState::default()
    }));
    let router = axum::Router::new()
        .fallback(pilot)
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    Fake {
        base: format!("http://{addr}"),
        state,
    }
}

/// Une adresse où rien n'écoute : le pilote arrêté.
async fn stopped_pilot() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    format!("http://{addr}")
}

async fn app_with(base: &str) -> TestApp {
    captured_logs();
    TestApp::with_portfolio(base, TOKEN, TIMEOUT).await
}

/// Le widget Portfolio sur le dashboard de l'espace actif d'Alice.
async fn add_widget(client: &mut Client) {
    let response = client
        .post(
            "/dashboard/layout",
            &[("layout", "tasks:2x2,portfolio:2x2")],
        )
        .await;
    assert_eq!(response.status, StatusCode::NO_CONTENT, "{}", response.body);
}

/// Les messages affichés après une redirection.
async fn after(client: &mut Client, response: TestResponse) -> String {
    client.follow(response).await.body
}

// ---------------------------------------------------------------------
// Les tests
// ---------------------------------------------------------------------

#[tokio::test]
async fn le_widget_affiche_l_etat_du_pilote() {
    let fake = fake_pilot().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;

    // Au catalogue de l'administratrice.
    let page = alice.get("/").await;
    assert!(
        page.body
            .contains(r#"data-dash-option data-kind="portfolio""#)
    );
    add_widget(&mut alice).await;
    let page = alice.get("/").await;
    assert!(
        page.body
            .contains(r#"hx-get="/widgets/portfolio?w=2&amp;h=2""#)
    );

    let widget = alice.get_fragment("/widgets/portfolio?w=2&h=2").await;
    assert_eq!(widget.status, StatusCode::OK);
    let body = &widget.body;
    for expected in [
        "En ligne · version du 7 déc. 07:04",
        "prochaine lundi 14 déc.",
        "Cybersécurité",
        "14 à traiter · synthèse 1er janv.",
        "Intelligence artificielle",
        "18 à traiter · aucune synthèse",
        "en retard",
        "412 visites (30 j)",
        "Écrire une synthèse",
        r#"href="https://remim.me""#,
    ] {
        assert!(body.contains(expected), "{expected} absent : {body}");
    }
    // Un seul sujet en retard : celui sans synthèse.
    assert_eq!(body.matches("pf-late").count(), 1);
    assert!(body.contains("Veille : "));
    // Date de la collecte : relative au jour du test (« lundi 07:09 »…), le
    // format est vérifié par les tests unitaires de src/portfolio.
    assert!(body.contains(" ✓"));

    // Petit carré : le résumé.
    let small = alice.get_fragment("/widgets/portfolio?w=1&h=1").await;
    assert!(small.body.contains("En ligne"));
    assert!(small.body.contains("32 à traiter"));

    // État en cache 60 secondes : un seul appel pour les trois affichages.
    assert_eq!(fake.calls("GET", "/api/etat").len(), 1);
    assert_eq!(fake.calls("GET", "/api/visites").len(), 1);
}

#[tokio::test]
async fn visites_indisponibles_sans_goatcounter() {
    let fake = fake_pilot().await;
    fake.state.lock().unwrap().goatcounter = false;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;
    let widget = alice.get_fragment("/widgets/portfolio?w=2&h=2").await;
    assert!(widget.body.contains("GoatCounter non configuré"));
    // Le reste s'affiche.
    assert!(widget.body.contains("Cybersécurité"));
}

#[tokio::test]
async fn pilote_arrete_portfolio_injoignable() {
    let app = app_with(&stopped_pilot().await).await;
    let mut alice = app.logged_in(ALICE).await;
    add_widget(&mut alice).await;

    // Le dashboard s'affiche quand même, avec ses autres widgets.
    let page = alice.get("/").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains(r#"data-kind="portfolio""#));
    let tasks = alice.get_fragment("/widgets/tasks").await;
    assert_eq!(tasks.status, StatusCode::OK);

    // Le widget le dit, sans erreur de page.
    let widget = alice.get_fragment("/widgets/portfolio?w=2&h=2").await;
    assert_eq!(widget.status, StatusCode::OK);
    assert!(
        widget.body.contains("Portfolio injoignable"),
        "{}",
        widget.body
    );

    // La page « Synthèses » aussi.
    let page = alice.get("/portfolio/syntheses").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("Portfolio injoignable"));

    // Les commandes répondent un message, pas une erreur 500.
    let response = alice.command("/portfolio republier", "/").await;
    assert_eq!(response.status, StatusCode::BAD_REQUEST);
    assert!(response.body.contains("Portfolio injoignable"));
}

#[tokio::test]
async fn pilote_trop_lent_portfolio_injoignable_sans_attendre() {
    let fake = fake_pilot().await;
    fake.slow(Duration::from_secs(5));
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;
    let start = Instant::now();
    let widget = alice.get_fragment("/widgets/portfolio?w=2&h=2").await;
    assert!(widget.body.contains("Portfolio injoignable"));
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "délai non tenu : {:?}",
        start.elapsed()
    );
    // L'échec est gardé un moment : pas un nouvel appel à chaque affichage.
    let again = alice.get_fragment("/widgets/portfolio?w=2&h=2").await;
    assert!(again.body.contains("Portfolio injoignable"));
    assert_eq!(fake.calls("GET", "/api/etat").len(), 1);
}

#[tokio::test]
async fn jeton_refuse_par_le_pilote() {
    let fake = fake_pilot().await;
    let app = TestApp::with_portfolio(&fake.base, "un-autre-jeton-0123456789", TIMEOUT).await;
    let mut alice = app.logged_in(ALICE).await;
    let widget = alice.get_fragment("/widgets/portfolio?w=2&h=2").await;
    assert!(
        widget
            .body
            .contains("Portfolio injoignable : Jeton manquant ou invalide.")
    );
}

#[tokio::test]
async fn reserve_a_l_administrateur() {
    let fake = fake_pilot().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;
    add_widget(&mut alice).await;

    // Bob n'est pas administrateur : rien du module, 404 partout.
    let mut bob = app.logged_in(BOB).await;
    let page = bob.get("/").await;
    assert!(!page.body.contains(r#"data-kind="portfolio""#));
    for path in [
        "/widgets/portfolio?w=2&h=2",
        "/portfolio/syntheses",
        "/portfolio/brouillon/publier",
    ] {
        assert_eq!(bob.get(path).await.status, StatusCode::NOT_FOUND, "{path}");
    }
    for (path, form) in [
        ("/portfolio/collecte", vec![("sujet", "cybersecurite")]),
        (
            "/portfolio/actualites/retirer",
            vec![("sujet", "cybersecurite"), ("id", "8399b40c8498")],
        ),
        ("/portfolio/brouillon", vec![("sujet", "cybersecurite")]),
        ("/portfolio/brouillon/publier", vec![("id", "12")]),
        ("/portfolio/brouillon/abandonner", vec![("id", "12")]),
    ] {
        assert_eq!(
            bob.post(path, &form).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    let tree = bob.catalogue("/").await;
    assert!(command_node(&tree, &["portfolio"]).is_null());
    let response = bob.command("/portfolio republier", "/").await;
    assert_eq!(response.status, StatusCode::BAD_REQUEST);
    assert!(fake.seen().is_empty(), "Bob n'a rien fait partir");

    // Bob réorganise un espace sans voir le widget : il reste pour Alice.
    // (Ici l'espace Perso d'Alice n'est pas partagé : on vérifie la règle sur
    // celui de Bob, en y posant le widget à la main.)
    let bob_space = app.space_id(BOB, "perso").await;
    sqlx::query("UPDATE spaces SET dashboard = 'tasks:2x2,portfolio:2x2' WHERE id = ?")
        .bind(bob_space)
        .execute(&app.state.db)
        .await
        .unwrap();
    let response = bob
        .post("/dashboard/layout", &[("layout", "tasks:1x1")])
        .await;
    assert_eq!(response.status, StatusCode::NO_CONTENT);
    let saved: String = sqlx::query_scalar("SELECT dashboard FROM spaces WHERE id = ?")
        .bind(bob_space)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(saved, "tasks:1x1,portfolio:2x2");
}

#[tokio::test]
async fn sans_reglage_le_module_n_existe_pas() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/").await;
    assert!(!page.body.contains(r#"data-kind="portfolio""#));
    assert_eq!(
        alice.get("/widgets/portfolio").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        alice.get("/portfolio/syntheses").await.status,
        StatusCode::NOT_FOUND
    );
    let tree = alice.catalogue("/").await;
    assert!(command_node(&tree, &["portfolio"]).is_null());
    // Pas dans la liste des widgets de l'API non plus.
    let (status, json) = app
        .api(
            axum::http::Method::GET,
            "/api/v1/spaces/perso/dashboard",
            None,
            Some(API_TOKEN),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !json["available"]
            .as_array()
            .unwrap()
            .iter()
            .any(|k| k == "portfolio")
    );
}

#[tokio::test]
async fn ecrire_et_publier_une_synthese() {
    let fake = fake_pilot().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;

    // La page : sujets, actualités à traiter, cases à cocher.
    let page = alice.get("/portfolio/syntheses?sujet=cybersecurite").await;
    assert_eq!(page.status, StatusCode::OK);
    let body = &page.body;
    assert!(body.contains("À traiter · 3"));
    assert!(body.contains(r#"name="ids" value="8399b40c8498" form="pf-prepare""#));
    assert!(body.contains("Frigos piratés"));
    // Ce que répond le pilote est échappé ; un lien qui n'est pas http(s)
    // n'est pas rendu.
    assert!(body.contains("faille &#60;critique&#62;") || body.contains("faille &lt;critique&gt;"));
    assert!(!body.contains("javascript:alert"));
    assert!(body.contains(r#"href="https://example.test/frigos""#));
    assert_eq!(
        fake.calls("GET", "/api/veille/cybersecurite/actualites")
            .len(),
        1
    );

    // Préparer sans actualité cochée : refusé sans appel, l'avis est gardé.
    let response = alice
        .post(
            "/portfolio/brouillon",
            &[("sujet", "cybersecurite"), ("avis", "Mon avis tapé.")],
        )
        .await;
    let body = after(&mut alice, response).await;
    assert!(body.contains("Coche au moins une actualité."));
    assert!(body.contains("Mon avis tapé."));
    assert!(fake.calls("POST", "/api/syntheses").is_empty());

    // Le pilote refuse un avis trop court : son message s'affiche.
    fake.reply(
        "/api/syntheses",
        400,
        json!({ "erreur": "Avis trop court (30 caractères au moins)." }),
    );
    let response = alice
        .post(
            "/portfolio/brouillon",
            &[
                ("sujet", "cybersecurite"),
                ("ids", "8399b40c8498"),
                ("avis", "Court."),
            ],
        )
        .await;
    let body = after(&mut alice, response).await;
    assert!(body.contains("Avis trop court (30 caractères au moins)."));
    assert!(body.contains(r#"value="8399b40c8498" form="pf-prepare" checked"#));

    // Préparer : sujet, actualités cochées et avis partent au pilote.
    let avis =
        "Pour une PME industrielle,\r\nces deux affaires montrent que tout objet connecté compte.";
    let response = alice
        .post(
            "/portfolio/brouillon",
            &[
                ("sujet", "cybersecurite"),
                ("ids", "8399b40c8498"),
                ("ids", "a1b2c3d4e5f6"),
                ("avis", avis),
            ],
        )
        .await;
    let body = after(&mut alice, response).await;
    let sent = fake.calls("POST", "/api/syntheses");
    assert_eq!(sent.len(), 2);
    assert_eq!(
        sent[1].body,
        json!({
            "sujet": "cybersecurite",
            "ids": ["8399b40c8498", "a1b2c3d4e5f6"],
            "avis": avis.replace("\r\n", "\n"),
        })
    );
    assert!(body.contains("Brouillon n° 12"));
    assert!(body.contains("Objets connectés et PME"));
    assert!(body.contains("Deuxième paragraphe, à reformuler."));
    // Le brouillon reste quand on revient sur la page.
    let page = alice.get("/portfolio/syntheses").await;
    assert!(page.body.contains("Brouillon n° 12"));

    // Reformuler la sélection : le passage choisi, en caractères.
    let texte = "Premier paragraphe.\r\n\r\nDeuxième paragraphe, à reformuler.";
    let start = "Premier paragraphe.\n\n".chars().count().to_string();
    let end = "Premier paragraphe.\n\nDeuxième paragraphe, à reformuler."
        .chars()
        .count()
        .to_string();
    let response = alice
        .post(
            "/portfolio/brouillon/modifier",
            &[
                ("id", "12"),
                ("titre", "Objets connectés : un risque pour les PME"),
                ("texte", texte),
                ("debut", &start),
                ("fin", &end),
                ("faire", "reformuler"),
            ],
        )
        .await;
    let body = after(&mut alice, response).await;
    let rephrase = fake.calls("POST", "/api/syntheses/12/reformuler");
    assert_eq!(
        rephrase[0].body,
        json!({ "texte": "Deuxième paragraphe, à reformuler." })
    );
    assert!(body.contains("Second paragraphe, reformulé."));
    // Le titre retouché est gardé.
    assert!(body.contains("Objets connectés : un risque pour les PME"));

    // Remplacer la sélection par la proposition.
    let response = alice
        .post(
            "/portfolio/brouillon/modifier",
            &[
                ("id", "12"),
                ("titre", "Objets connectés : un risque pour les PME"),
                ("texte", texte),
                ("faire", "remplacer"),
            ],
        )
        .await;
    let body = after(&mut alice, response).await;
    assert!(body.contains("Premier paragraphe.\n\nSecond paragraphe, reformulé."));

    // « Publier » mène à la confirmation : rien n'est encore parti.
    let response = alice
        .post(
            "/portfolio/brouillon/modifier",
            &[
                ("id", "12"),
                ("titre", "Objets connectés : un risque pour les PME"),
                (
                    "texte",
                    "Premier paragraphe.\r\n\r\nSecond paragraphe, reformulé.",
                ),
                ("faire", "publier"),
            ],
        )
        .await;
    assert_eq!(response.location(), "/portfolio/brouillon/publier");
    let confirm = alice.follow(response).await;
    assert!(confirm.body.contains("Publier la synthèse ?"));
    assert!(
        confirm
            .body
            .contains(" - Objets connectés : un risque pour les PME")
    );
    assert!(confirm.body.contains("Oui, publier"));
    assert!(fake.calls("POST", "/api/syntheses/12/publier").is_empty());

    // Un onglet resté sur un autre brouillon ne publie pas celui-ci.
    let response = alice
        .post("/portfolio/brouillon/publier", &[("id", "11")])
        .await;
    let body = after(&mut alice, response).await;
    assert!(body.contains("plus en cours"));
    assert!(fake.calls("POST", "/api/syntheses/12/publier").is_empty());

    // Oui, publier : le titre et le texte relus partent.
    let response = alice
        .post("/portfolio/brouillon/publier", &[("id", "12")])
        .await;
    let body = after(&mut alice, response).await;
    let published = fake.calls("POST", "/api/syntheses/12/publier");
    assert_eq!(
        published[0].body,
        json!({
            "titre": "Objets connectés : un risque pour les PME",
            "texte": "Premier paragraphe.\n\nSecond paragraphe, reformulé.",
        })
    );
    assert!(body.contains("Synthèse publiée"));
    assert!(!body.contains("Brouillon n° 12"));
}

#[tokio::test]
async fn retirer_abandonner_et_relancer() {
    let fake = fake_pilot().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;

    // Retirer : confirmé dans la page.
    let page = alice.get("/portfolio/syntheses?sujet=cybersecurite").await;
    assert!(page.body.contains(
        r#"action="/portfolio/actualites/retirer" hx-confirm="Retirer « Frigos piratés »"#
    ));
    let response = alice
        .post(
            "/portfolio/actualites/retirer",
            &[("sujet", "cybersecurite"), ("id", "8399b40c8498")],
        )
        .await;
    assert_eq!(
        response.location(),
        "/portfolio/syntheses?sujet=cybersecurite"
    );
    let body = after(&mut alice, response).await;
    assert!(body.contains("Actualité retirée."));
    assert_eq!(
        fake.calls(
            "DELETE",
            "/api/veille/cybersecurite/actualites/8399b40c8498"
        )
        .len(),
        1
    );
    // Un identifiant qui sortirait de l'adresse n'est pas envoyé.
    let response = alice
        .post(
            "/portfolio/actualites/retirer",
            &[("sujet", "cybersecurite"), ("id", "../../etat")],
        )
        .await;
    let body = after(&mut alice, response).await;
    assert!(body.contains("invalide"));
    assert_eq!(
        fake.seen().iter().filter(|s| s.method == "DELETE").count(),
        1
    );

    // Relancer la collecte.
    let response = alice
        .post("/portfolio/collecte", &[("sujet", "cybersecurite")])
        .await;
    let body = after(&mut alice, response).await;
    assert!(body.contains("Collecte relancée"));
    assert_eq!(fake.calls("POST", "/api/veille/collecte").len(), 1);

    // Abandonner un brouillon : confirmé, puis oublié des deux côtés.
    let response = alice
        .post(
            "/portfolio/brouillon",
            &[
                ("sujet", "cybersecurite"),
                ("ids", "8399b40c8498"),
                ("avis", "Un avis assez long pour le pilote, bien sûr."),
            ],
        )
        .await;
    let body = after(&mut alice, response).await;
    assert!(body.contains(r#"hx-confirm="Abandonner le brouillon n° 12 ?"#));
    let response = alice
        .post("/portfolio/brouillon/abandonner", &[("id", "12")])
        .await;
    let body = after(&mut alice, response).await;
    assert!(body.contains("Brouillon abandonné."));
    assert!(!body.contains("Brouillon n° 12"));
    assert_eq!(fake.calls("DELETE", "/api/syntheses/12").len(), 1);
}

#[tokio::test]
async fn commandes_republier_et_revenir_en_arriere() {
    let fake = fake_pilot().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;

    let tree = alice.catalogue("/").await;
    let synthese = command_node(&tree, &["portfolio", "synthese"]);
    assert!(synthese.is_object());
    // Republier et revenir en arrière demandent un second Entrée.
    for path in [["portfolio", "republier"], ["portfolio", "retour"]] {
        let node = command_node(&tree, &path);
        assert!(
            node["confirm"]
                .as_str()
                .is_some_and(|c| c.contains("Entrée encore pour confirmer")),
            "{path:?}"
        );
    }

    let response = alice.command("/portfolio synthese", "/").await;
    assert_eq!(hx_location(&response)["path"], "/portfolio/syntheses");

    let response = alice.command("/portfolio republier", "/").await;
    hx_location(&response);
    assert_eq!(fake.calls("POST", "/api/publier").len(), 1);
    let page = alice.get("/").await;
    assert!(
        page.body
            .contains("Site republié : En ligne : 20261207-101500-4f2a9c1.")
    );

    let response = alice.command("/portfolio retour", "/").await;
    hx_location(&response);
    assert_eq!(fake.calls("POST", "/api/retour-arriere").len(), 1);

    // Publication refusée par les contrôles : le message et la fin de la sortie.
    fake.reply(
        "/api/publier",
        500,
        json!({
            "erreur": "Échec : le site reste sur la version en service.",
            "sortie": "Contrôles…\nlien cassé : /jury"
        }),
    );
    let response = alice.command("/portfolio republier", "/").await;
    assert_eq!(response.status, StatusCode::BAD_REQUEST);
    assert!(
        response
            .body
            .contains("Échec : le site reste sur la version en service. (lien cassé : /jury)"),
        "{}",
        response.body
    );
}

#[tokio::test]
async fn reglage_dans_reglages_instance() {
    let fake = fake_pilot().await;
    let app = TestApp::by_wizard().await;
    let mut alice = app.logged_in(ALICE).await;

    let settings = alice.get("/settings/instance").await;
    assert!(settings.body.contains("Activer le module Portfolio"));

    // Un jeton qui n'en est pas un est refusé.
    let response = alice
        .post(
            "/settings/instance/portfolio",
            &[("url", &fake.base), ("token", "court")],
        )
        .await;
    let body = after(&mut alice, response).await;
    assert!(body.contains("Jeton invalide"));

    let response = alice
        .post(
            "/settings/instance/portfolio",
            &[("url", &fake.base), ("token", TOKEN)],
        )
        .await;
    let body = after(&mut alice, response).await;
    assert!(body.contains("redémarre"));
    assert!(body.contains("jeton enregistré"));
    assert!(!body.contains(TOKEN));
    // Rangé chiffré en base.
    let stored: String =
        sqlx::query_scalar("SELECT value FROM instance_settings WHERE key = 'portfolio_token'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert!(!stored.contains(TOKEN));

    // Après la relance, le module marche.
    let restarted = app.restarted(&[]).await;
    let pilot = restarted
        .state
        .config
        .portfolio
        .as_ref()
        .expect("pilote réglé");
    assert_eq!(pilot.url, fake.base);
    assert_eq!(pilot.token, TOKEN);
    let mut alice = restarted.logged_in(ALICE).await;
    let widget = alice.get_fragment("/widgets/portfolio?w=2&h=2").await;
    assert!(widget.body.contains("Cybersécurité"));

    // Bob ne règle rien.
    let mut bob = restarted.logged_in(BOB).await;
    let response = bob
        .post(
            "/settings/instance/portfolio",
            &[("url", &fake.base), ("token", TOKEN)],
        )
        .await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);

    // Retirer : le module disparaît à la relance suivante.
    let response = alice.post("/settings/instance/portfolio/remove", &[]).await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    let again = restarted.restarted(&[]).await;
    assert!(again.state.config.portfolio.is_none());
}

#[tokio::test]
async fn variables_d_environnement() {
    let fake = fake_pilot().await;
    let app = TestApp::by_wizard().await;
    let restarted = app
        .restarted(&[("PORTFOLIO_URL", &fake.base), ("PORTFOLIO_TOKEN", TOKEN)])
        .await;
    assert!(restarted.state.config.portfolio.is_some());
    let mut alice = restarted.logged_in(ALICE).await;
    let settings = alice.get("/settings/instance").await;
    assert!(settings.body.contains("<code>PORTFOLIO_URL</code>"));
    assert!(!settings.body.contains(TOKEN));
    // Verrouillé : la carte ne le change pas.
    let response = alice
        .post(
            "/settings/instance/portfolio",
            &[("url", "https://ailleurs.test"), ("token", TOKEN)],
        )
        .await;
    let body = after(&mut alice, response).await;
    assert!(body.contains("dashu.env"));

    // L'une sans l'autre : dashu refuse de démarrer, sans afficher le jeton.
    let database_url = app.state.config.database_url.clone();
    let secret = app.state.config.session_secret.clone();
    let error = dashu::config::Config::load(&dashu::config::Env::from_pairs([
        ("DATABASE_URL", database_url.as_str()),
        ("SESSION_SECRET", secret.as_str()),
        ("PORTFOLIO_TOKEN", TOKEN),
    ]))
    .await
    .expect_err("refus");
    let message = format!("{error:#}");
    assert!(message.contains("PORTFOLIO_URL"));
    assert!(!message.contains(TOKEN));
}

// ---------------------------------------------------------------------
// Le jeton n'est jamais exposé (critère 3)
// ---------------------------------------------------------------------

/// Journaux de dashu, capturés pour tout ce binaire de test : un abonné
/// global (un abonné propre au fil manquerait des événements quand les tests
/// tournent en parallèle). Tous les tests de ce fichier y écrivent, avec le
/// même jeton : une fuite n'importe où fait échouer le test du jeton.
fn captured_logs() -> Logs {
    static LOGS: std::sync::OnceLock<Logs> = std::sync::OnceLock::new();
    LOGS.get_or_init(|| {
        let logs = Logs::default();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_ansi(false)
            .with_writer(logs.clone())
            .finish();
        tracing::subscriber::set_global_default(subscriber).expect("abonné global");
        logs
    })
    .clone()
}

#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl Write for Logs {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Logs {
    type Writer = Logs;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// Vérifie qu'une réponse de dashu (corps et en-têtes) ne contient pas le jeton.
fn clean(what: &str, response: &TestResponse) {
    assert!(
        !response.body.contains(TOKEN),
        "jeton dans le corps : {what}"
    );
    for (name, value) in &response.headers {
        assert!(
            !value.to_str().unwrap_or_default().contains(TOKEN),
            "jeton dans l'en-tête {name} : {what}"
        );
    }
}

#[tokio::test]
async fn le_jeton_n_est_jamais_expose() {
    let logs = captured_logs();

    let fake = fake_pilot().await;
    let app = app_with(&fake.base).await;
    assert!(!format!("{:?}", app.state.config).contains(TOKEN));
    assert!(!format!("{:?}", app.state.portfolio).contains(TOKEN));
    let mut alice = app.logged_in(ALICE).await;
    add_widget(&mut alice).await;

    // Toutes les pages et réponses du module, succès et erreurs.
    let mut responses = Vec::new();
    for path in [
        "/",
        "/widgets/portfolio?w=2&h=2",
        "/widgets/portfolio?w=1&h=1",
        "/portfolio/syntheses?sujet=cybersecurite",
        "/settings",
    ] {
        responses.push((path.to_string(), alice.get(path).await));
    }
    let catalogue = alice.catalogue("/").await;
    assert!(!catalogue.to_string().contains(TOKEN));
    for (path, form) in [
        ("/portfolio/collecte", vec![("sujet", "cybersecurite")]),
        (
            "/portfolio/actualites/retirer",
            vec![("sujet", "cybersecurite"), ("id", "8399b40c8498")],
        ),
        (
            "/portfolio/brouillon",
            vec![
                ("sujet", "cybersecurite"),
                ("ids", "8399b40c8498"),
                ("avis", "Un avis assez long pour le pilote, bien sûr."),
            ],
        ),
        (
            "/portfolio/brouillon/modifier",
            vec![
                ("id", "12"),
                ("titre", "Titre"),
                ("texte", "Texte"),
                ("faire", "reformuler"),
            ],
        ),
        (
            "/portfolio/brouillon/modifier",
            vec![
                ("id", "12"),
                ("titre", "Titre"),
                ("texte", "Texte"),
                ("faire", "publier"),
            ],
        ),
    ] {
        let response = alice.post(path, &form).await;
        clean(path, &response);
        let page = alice.follow(response).await;
        responses.push((path.to_string(), page));
    }
    responses.push((
        "publier".into(),
        alice
            .post("/portfolio/brouillon/publier", &[("id", "12")])
            .await,
    ));
    responses.push((
        "republier".into(),
        alice.command("/portfolio republier", "/").await,
    ));
    responses.push((
        "retour".into(),
        alice.command("/portfolio retour", "/").await,
    ));
    // Erreurs du pilote : refus, panne, sortie de publication.
    fake.reply(
        "/api/publier",
        500,
        json!({ "erreur": "Échec.", "sortie": "x" }),
    );
    responses.push((
        "republier en échec".into(),
        alice.command("/portfolio republier", "/").await,
    ));
    fake.reply(
        "/api/veille/collecte",
        401,
        json!({ "erreur": "Jeton manquant ou invalide." }),
    );
    let response = alice.post("/portfolio/collecte", &[("sujet", "x")]).await;
    responses.push(("collecte refusée".into(), alice.follow(response).await));
    fake.reply("/api/veille/collecte", 502, Value::Null);
    let response = alice.post("/portfolio/collecte", &[("sujet", "x")]).await;
    responses.push(("collecte illisible".into(), alice.follow(response).await));

    for (what, response) in &responses {
        clean(what, response);
    }

    // Le jeton est bien parti vers le pilote, dans l'en-tête seulement.
    let seen = fake.seen();
    assert!(seen.len() >= 10, "{} appels", seen.len());
    for call in &seen {
        assert_eq!(
            call.authorization,
            format!("Bearer {TOKEN}"),
            "{}",
            call.path
        );
        assert!(!call.path.contains(TOKEN));
        assert!(!call.body.to_string().contains(TOKEN));
    }

    // Les journaux parlent du module, jamais du jeton.
    let logs = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("portfolio"), "journaux vides ?");
    assert!(!logs.contains(TOKEN), "jeton dans les journaux");
}

#[tokio::test]
async fn l_ia_travaille_surcouche_et_boutons() {
    let fake = fake_pilot().await;
    let app = app_with(&fake.base).await;
    let mut alice = app.logged_in(ALICE).await;

    // L'avis : la surcouche, la zone pour lecteurs d'écran, le libellé du
    // bouton, et les boutons désactivés pendant l'appel.
    let page = alice.get("/portfolio/syntheses?sujet=cybersecurite").await;
    let body = &page.body;
    assert!(body.contains(
        r##"action="/portfolio/brouillon" hx-disabled-elt="#pf-prepare button[type=submit]""##
    ));
    assert!(
        body.contains(r#"data-pf-ai="L'IA rédige le brouillon…""#)
            || body.contains("data-pf-ai=\"L&#39;IA rédige le brouillon…\"")
    );
    assert_eq!(body.matches("data-pf-ai-zone").count(), 1);
    assert!(body.contains(r#"<span class="sr-only" role="status" data-pf-ai-status></span>"#));
    assert_eq!(body.matches(r#"class="pf-dot""#).count(), 12);
    // Au repos, rien n'est occupé.
    assert!(!body.contains("aria-busy"));

    // Le brouillon : sa propre zone, et « Reformuler » seul porte un libellé.
    let response = alice
        .post(
            "/portfolio/brouillon",
            &[
                ("sujet", "cybersecurite"),
                ("ids", "8399b40c8498"),
                ("avis", "Un avis assez long pour le pilote, bien sûr."),
            ],
        )
        .await;
    let body = alice.follow(response).await.body;
    assert_eq!(body.matches("data-pf-ai-zone").count(), 2);
    assert_eq!(body.matches("data-pf-ai=").count(), 2);
    assert!(body.contains(r#"value="reformuler" data-pf-ai="#));
    assert!(
        body.contains(r#"data-pf-draft hx-disabled-elt="[data-pf-draft] button[type=submit]""#)
    );
}
