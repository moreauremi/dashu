//! La porte de l'app iPhone (src/appli, ios/ARCHITECTURE.md § 2 et § 3). Les
//! numéros sont ceux des tests du § 2.3 et de la revue de Nicolas Girard
//! (22 déc. 2026).

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use tower_sessions::Session;
use tower_sessions::session::Id;

use crate::common::{ALICE, API_TOKEN, BOB, Client, PASSWORD, TestApp, TestResponse, between};
use crate::microsoft;
use crate::notes_direct::{note_in, open, recv, recv_type, send, step};
use crate::oauth::{self, CHALLENGE as DEFI, VERIFIER};
use crate::organisations::{A1, B1, deux_ecoles};
use dashu::appli::editeur::{Editeur, SESSION};
use dashu::organisations;

pub(crate) const IPHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 27_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.3 Mobile/15E148 Safari/604.1";
pub(crate) const MAC: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.3 Safari/605.1.15";
const ETAT: &str = "etat-de-l-app-0123456789";
/// Un second couple PKCE : l'empreinte de « a » répété 43 fois.
const VERIFIER_2: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const JOUR: i64 = 86_400;

// ---------------------------------------------------------------------
// Outils
// ---------------------------------------------------------------------

fn defi(verificateur: &str) -> String {
    use base64::Engine as _;
    use sha2::{Digest, Sha256};
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verificateur))
}

pub(crate) fn adresse(defi: &str, etat: &str, canal: &str) -> String {
    format!("/app/connexion?defi={defi}&etat={etat}&canal={canal}")
}

/// L'app ouvre la page dans le navigateur de l'iPhone.
pub(crate) async fn demander(c: &mut Client) -> TestResponse {
    c.with_header("user-agent", IPHONE)
        .get(&adresse(DEFI, ETAT, "essai"))
        .await
}

fn champ(page: &TestResponse, nom: &str) -> String {
    between(&page.body, &format!("name=\"{nom}\" value=\""), "\"")
        .unwrap_or_else(|| panic!("champ {nom} absent ({}) : {}", page.status, page.body))
        .to_string()
}

/// Un bouton de la page, avec les champs qu'elle porte.
pub(crate) async fn toucher(c: &mut Client, page: &TestResponse, action: &str) -> TestResponse {
    let noms = ["_csrf", "defi", "etat", "canal", "compte"];
    let valeurs = noms.map(|nom| champ(page, nom));
    let mut form: Vec<(&str, &str)> = noms
        .iter()
        .zip(&valeurs)
        .map(|(n, v)| (*n, v.as_str()))
        .collect();
    form.push(("action", action));
    c.with_header("user-agent", IPHONE)
        .post_without_csrf("/app/connexion", &form)
        .await
}

pub(crate) fn code_de(retour: &TestResponse) -> String {
    let adresse = url::Url::parse(retour.location())
        .unwrap_or_else(|_| panic!("retour vers l'app : {} {}", retour.status, retour.body));
    assert_eq!(adresse.scheme(), "dev.survol.app");
    assert_eq!(adresse.path(), "/retour");
    adresse
        .query_pairs()
        .find(|(k, _)| k == "code")
        .map(|(_, v)| v.into_owned())
        .expect("code")
}

async fn code(c: &mut Client) -> String {
    let page = demander(c).await;
    code_de(&toucher(c, &page, "continuer").await)
}

async fn jeton(app: &TestApp, corps: Value) -> (StatusCode, Value) {
    app.api(Method::POST, "/app/jeton", Some(corps), None).await
}

pub(crate) async fn echanger(app: &TestApp, code: &str, verificateur: &str) -> (StatusCode, Value) {
    jeton(
        app,
        json!({ "sorte": "code", "code": code, "verificateur": verificateur }),
    )
    .await
}

pub(crate) async fn renouveler(app: &TestApp, ancien: &str) -> (StatusCode, Value) {
    jeton(app, json!({ "sorte": "renouvellement", "jeton": ancien })).await
}

pub(crate) fn refuse((statut, corps): (StatusCode, Value)) {
    assert_eq!(statut, StatusCode::BAD_REQUEST, "{corps}");
    assert_eq!(corps, json!({ "error": "invalid_grant" }));
}

/// Accès et renouvellement d'une réponse de `/app/jeton`.
pub(crate) fn paire((statut, corps): (StatusCode, Value)) -> (String, String) {
    assert_eq!(statut, StatusCode::OK, "{corps}");
    assert_eq!(corps["expire_dans"], 3600);
    let texte = |nom: &str| corps[nom].as_str().unwrap().to_string();
    (texte("acces"), texte("renouvellement"))
}

/// Un téléphone connecté pour ce navigateur déjà ouvert.
pub(crate) async fn connecter(app: &TestApp, c: &mut Client) -> (String, String) {
    let code = code(c).await;
    paire(echanger(app, &code, VERIFIER).await)
}

pub(crate) async fn telephone(app: &TestApp, email: &str) -> (String, String) {
    let mut c = app.logged_in(email).await;
    connecter(app, &mut c).await
}

async fn statut(app: &TestApp, methode: Method, chemin: &str, acces: &str) -> StatusCode {
    app.api(methode, chemin, None, Some(acces)).await.0
}

pub(crate) async fn lit(app: &TestApp, acces: &str) -> StatusCode {
    statut(app, Method::GET, "/api/app/v1/tasks", acces).await
}

pub(crate) async fn nombre(app: &TestApp, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

pub(crate) async fn executer(app: &TestApp, sql: &str) {
    sqlx::raw_sql(sql).execute(&app.state.db).await.unwrap();
}

/// Ce que ni l'app ni son éditeur ne doivent pouvoir créer.
async fn rien_de_cree(app: &TestApp) {
    for table in ["oauth_codes", "access_tokens", "oauth_grants"] {
        let n = nombre(app, &format!("SELECT count(*) FROM {table}")).await;
        assert_eq!(n, 0, "{table}");
    }
}

/// La session de ce navigateur, telle qu'elle est en base.
fn session_de(app: &TestApp, c: &Client) -> Session {
    let cookie = c.session_cookie().expect("cookie de session");
    let id: Id = cookie[cookie.len() - 22..].parse().expect("identifiant");
    let store = Arc::new(dashu::db::session_store(&app.state.db));
    Session::new(Some(id), store, None)
}

pub(crate) async fn ecrire_session(
    app: &TestApp,
    c: &Client,
    cle: &str,
    valeur: impl serde::Serialize,
) {
    let session = session_de(app, c);
    session.insert(cle, valeur).await.unwrap();
    session.save().await.unwrap();
}

async fn editeur_de(app: &TestApp, c: &Client) -> Option<Editeur> {
    session_de(app, c).get(SESSION).await.unwrap()
}

/// Un billet de l'éditeur pour cette note.
async fn billet(app: &TestApp, acces: &str, note: i64) -> String {
    let (statut, corps) = app
        .api(
            Method::POST,
            &format!("/api/app/v1/notes/{note}/editeur"),
            None,
            Some(acces),
        )
        .await;
    assert_eq!(statut, StatusCode::OK, "{corps}");
    assert_eq!(corps["url"], format!("/app/notes/{note}"));
    assert_eq!(corps["expire_dans"], 60);
    corps["billet"].as_str().unwrap().to_string()
}

pub(crate) async fn page_note(c: &mut Client, note: i64, billet: Option<&str>) -> TestResponse {
    if let Some(billet) = billet {
        c.with_header("x-survol-billet", billet);
    }
    let r = c.get(&format!("/app/notes/{note}")).await;
    assert!(!r.status.is_redirection(), "jamais de redirection");
    r
}

/// Une vue web de l'app, ouverte sur cette note.
pub(crate) async fn editeur(app: &TestApp, acces: &str, note: i64) -> Client {
    vue_web(app, acces, "notes", note).await
}

/// Une vue web de l'app, ouverte sur une note (`notes`) ou un tableau
/// (`tableaux`).
pub(crate) async fn vue_web(app: &TestApp, acces: &str, genre: &str, id: i64) -> Client {
    let chemin = format!("/api/app/v1/{genre}/{id}/editeur");
    let (statut, corps) = loop {
        let reponse = app.api(Method::POST, &chemin, None, Some(acces)).await;
        if reponse.0 != StatusCode::TOO_MANY_REQUESTS {
            break reponse;
        }
        // Une vue par route du site dépasse les 600 appels d'un coup : on attend son tour.
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };
    assert_eq!(statut, StatusCode::OK, "{corps}");
    assert_eq!(corps["url"], format!("/app/{genre}/{id}"));
    let mut vue = app.client();
    vue.with_header("x-survol-billet", corps["billet"].as_str().unwrap());
    let r = vue.get(corps["url"].as_str().unwrap()).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    vue
}

/// Les routes écrites dans un source : chaque `.route("…", …)`, ses méthodes.
pub(crate) fn routes(source: &str) -> Vec<(String, Vec<Method>)> {
    let mut trouvees = Vec::new();
    for (debut, _) in source.match_indices(".route(") {
        let reste = &source[debut + ".route(".len()..];
        let mut niveau = 1;
        let fin = reste
            .char_indices()
            .find(|(_, c)| {
                niveau += match c {
                    '(' => 1,
                    ')' => -1,
                    _ => 0,
                };
                niveau == 0
            })
            .expect("parenthèse fermée")
            .0;
        let bloc = &reste[..fin];
        let chemin = match between(bloc, "\"", "\"") {
            Some(chemin) => chemin.to_string(),
            None if bloc.trim().starts_with("portfolio::PAGE") => dashu::portfolio::PAGE.into(),
            None if bloc.trim().starts_with("annonces::PAGE") => dashu::annonces::PAGE.into(),
            None => panic!("chemin illisible : {bloc}"),
        };
        let methodes: Vec<Method> = [
            ("get(", Method::GET),
            ("post(", Method::POST),
            ("put(", Method::PUT),
            ("patch(", Method::PATCH),
            ("delete(", Method::DELETE),
        ]
        .into_iter()
        .filter(|(mot, _)| {
            bloc.match_indices(mot)
                .any(|(i, _)| !bloc[..i].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
        })
        .map(|(_, methode)| methode)
        .collect();
        assert!(!methodes.is_empty(), "route sans méthode : {chemin}");
        trouvees.push((chemin, methodes));
    }
    assert!(!trouvees.is_empty());
    trouvees
}

fn source(dossier: &str) -> String {
    let racine = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(dossier);
    let mut texte = String::new();
    for fichier in std::fs::read_dir(racine).unwrap() {
        let chemin = fichier.unwrap().path();
        if chemin.extension().is_some_and(|e| e == "rs") {
            texte += &std::fs::read_to_string(chemin).unwrap();
        }
    }
    texte
}

/// Un chemin en modèle, avec `valeur` à la place de chaque paramètre.
pub(crate) fn remplir(chemin: &str, valeur: &str) -> String {
    chemin
        .split('/')
        .map(|s| if s.starts_with('{') { valeur } else { s })
        .collect::<Vec<_>>()
        .join("/")
}

// ---------------------------------------------------------------------
// Qui entre, et par où
// ---------------------------------------------------------------------

/// N° 1 : école ouverte, compte Basic paiement allumé, compte personnel. Une
/// école est fermée par défaut.
#[tokio::test]
async fn t01_ecole_basic_et_personnel_se_connectent() {
    let (app, a, _) = deux_ecoles().await;
    let mut eleve = app.logged_in(A1).await;
    let page = demander(&mut eleve).await;
    assert_eq!(page.status, StatusCode::FORBIDDEN);
    assert!(
        page.body.contains("Pas encore pour ton école"),
        "{}",
        page.body
    );
    assert_eq!(
        nombre(&app, "SELECT count(*) FROM app_autorisations").await,
        0
    );

    dashu::appli::regler(&app.state.db, a, true).await.unwrap();
    let (acces, _) = connecter(&app, &mut eleve).await;
    assert_eq!(lit(&app, &acces).await, StatusCode::OK);
    // L'école voisine reste fermée.
    let mut voisin = app.logged_in(B1).await;
    assert_eq!(demander(&mut voisin).await.status, StatusCode::FORBIDDEN);
    let (acces, _) = telephone(&app, ALICE).await;
    assert_eq!(lit(&app, &acces).await, StatusCode::OK);

    let app = TestApp::with_stripe("http://127.0.0.1:9").await;
    let bob = app.user_id(BOB).await;
    assert!(
        !dashu::abonnement::api_permise(&app.state, bob)
            .await
            .unwrap()
    );
    let (acces, _) = telephone(&app, BOB).await;
    assert_eq!(lit(&app, &acces).await, StatusCode::OK);
}

/// Tout ce que l'app peut appeler. Une route ajoutée à `src/appli/mod.rs` sans
/// sa ligne ici fait échouer le test : elle s'ouvre aux comptes d'école.
const PORTE: &[(&str, &[Method])] = &[
    ("/app/jeton", &[Method::POST]),
    ("/app/revoquer", &[Method::POST]),
    ("/moi", &[Method::GET]),
    ("/tasks", &[Method::GET, Method::POST]),
    ("/tasks/{id}", &[Method::GET, Method::PATCH, Method::DELETE]),
    ("/tasks/{id}/items", &[Method::POST]),
    ("/tasks/{id}/items/{item}", &[Method::PATCH, Method::DELETE]),
    ("/notes", &[Method::GET, Method::POST]),
    ("/notes/{id}", &[Method::GET, Method::PATCH, Method::DELETE]),
    ("/notes/{id}/editeur", &[Method::POST]),
    ("/calendar", &[Method::GET]),
    ("/calendar/refresh", &[Method::POST]),
    ("/events", &[Method::POST]),
    (
        "/events/{id}",
        &[Method::GET, Method::PATCH, Method::DELETE],
    ),
    ("/files", &[Method::GET]),
    ("/files/stockage", &[Method::GET]),
    ("/files/uploads", &[Method::POST]),
    ("/files/uploads/{id}", &[Method::PUT, Method::DELETE]),
    ("/files/{id}", &[Method::GET, Method::PATCH, Method::DELETE]),
    ("/files/{id}/download", &[Method::GET]),
    ("/files/{id}/note", &[Method::POST]),
    ("/files/{id}/thumb", &[Method::GET]),
    ("/files/{id}/preview", &[Method::GET]),
    ("/folders", &[Method::GET, Method::POST]),
    ("/folders/{id}", &[Method::PATCH, Method::DELETE]),
    ("/trash", &[Method::GET]),
    ("/trash/{kind}/{id}/restore", &[Method::POST]),
    ("/spaces", &[Method::GET]),
    ("/spaces/{slug}", &[Method::GET, Method::PATCH]),
    ("/spaces/{slug}/dashboard", &[Method::GET]),
    ("/spaces/{slug}/tools", &[Method::GET]),
    ("/settings", &[Method::GET, Method::PATCH]),
    (
        "/settings/avatar",
        &[Method::GET, Method::PUT, Method::DELETE],
    ),
    ("/compte", &[Method::GET]),
    ("/compte/nom-utilisateur", &[Method::PUT]),
    ("/compte/visibilite", &[Method::PATCH]),
    ("/compte/mot-de-passe", &[Method::POST]),
    ("/compte/suppression", &[Method::POST]),
    ("/appareils", &[Method::GET]),
    ("/appareils/{id}", &[Method::DELETE]),
    ("/annonces", &[Method::GET]),
    ("/annonces/{id}/lue", &[Method::POST]),
    ("/reports", &[Method::GET, Method::POST]),
    ("/reports/reasons", &[Method::GET]),
    ("/blocks", &[Method::GET]),
    (
        "/blocks/{user}",
        &[Method::GET, Method::PUT, Method::DELETE],
    ),
    ("/messaging/conversations", &[Method::GET, Method::POST]),
    (
        "/messaging/conversations/{id}",
        &[Method::GET, Method::PATCH],
    ),
    ("/messaging/conversations/{id}/answer", &[Method::POST]),
    ("/messaging/conversations/{id}/leave", &[Method::POST]),
    ("/messaging/conversations/{id}/members", &[Method::POST]),
    (
        "/messaging/conversations/{id}/members/{user}",
        &[Method::DELETE],
    ),
    ("/messaging/conversations/{id}/messages", &[Method::POST]),
    ("/messaging/conversations/{id}/mute", &[Method::POST]),
    ("/messaging/conversations/{id}/read", &[Method::POST]),
    ("/messaging/groups", &[Method::POST]),
    ("/messaging/live", &[Method::GET]),
    ("/messaging/agreement", &[Method::PUT, Method::DELETE]),
    ("/messaging/messages/{id}", &[Method::PATCH, Method::DELETE]),
    ("/messaging/messages/{id}/reaction", &[Method::PUT]),
    ("/messaging/people", &[Method::GET]),
    ("/messaging/requests", &[Method::POST]),
    ("/messaging/requests/{id}/answer", &[Method::POST]),
    ("/messaging/settings", &[Method::GET, Method::PUT]),
    ("/settings/modules/{id}", &[Method::PUT]),
    ("/revisions/decks", &[Method::GET, Method::POST]),
    ("/revisions/decks/{id}", &[Method::PATCH, Method::DELETE]),
    ("/revisions/decks/{id}/cards", &[Method::GET, Method::POST]),
    ("/revisions/cards/{id}", &[Method::PATCH, Method::DELETE]),
    ("/revisions/cards/{id}/answer", &[Method::POST]),
    ("/revisions/session", &[Method::GET]),
    ("/candidatures", &[Method::GET, Method::POST]),
    (
        "/candidatures/{id}",
        &[Method::GET, Method::PATCH, Method::DELETE],
    ),
    ("/tableaux", &[Method::GET, Method::POST]),
    ("/tableaux/{id}", &[Method::PATCH, Method::DELETE]),
    ("/tableaux/{id}/editeur", &[Method::POST]),
    ("/minuteur", &[Method::GET]),
    ("/minuteur/start", &[Method::POST]),
    ("/minuteur/pause", &[Method::POST]),
    ("/minuteur/resume", &[Method::POST]),
    ("/minuteur/stop", &[Method::POST]),
    ("/minuteur/extend", &[Method::POST]),
    ("/minuteur/done", &[Method::POST]),
    ("/minuteur/week", &[Method::GET]),
];

/// N° 2 : l'inventaire. Rien ne s'ajoute par un autre chemin, et chaque route
/// sans jeton rend 401.
#[tokio::test]
async fn t02_les_routes_de_l_app_sont_celles_de_la_liste() {
    let texte = source("src/appli");
    let ecrire = |(chemin, methodes): (String, Vec<Method>)| {
        let mut noms: Vec<String> = methodes.iter().map(Method::to_string).collect();
        noms.sort();
        format!("{chemin} {}", noms.join(" "))
    };
    let trouvees: BTreeSet<String> = routes(&texte).into_iter().map(ecrire).collect();
    let attendues: BTreeSet<String> = PORTE
        .iter()
        .map(|(c, m)| ecrire((c.to_string(), m.to_vec())))
        .collect();
    assert_eq!(trouvees, attendues);
    for interdit in [
        ".merge(",
        ".route_service(",
        ".nest_service(",
        "any(",
        "on(",
        ".on(",
    ] {
        let n = texte
            .match_indices(interdit)
            .filter(|(i, _)| {
                !texte[..*i].ends_with(|c: char| c.is_ascii_alphanumeric() || "_.".contains(c))
            })
            .count();
        assert_eq!(n, 0, "{interdit}");
    }
    assert_eq!(texte.matches(".nest(").count(), 1);
    assert_eq!(texte.matches(".fallback").count(), 1);
    // Aucune route de l'app après le garde.
    let garde = texte.find("state.clone(), garde)").unwrap();
    let monte = texte.find(".nest(").unwrap();
    assert!(!texte[garde..monte].contains(".route("));

    let app = TestApp::new().await;
    for (chemin, methodes) in PORTE.iter().filter(|(c, _)| !c.starts_with("/app/")) {
        for methode in *methodes {
            let chemin = format!("/api/app/v1{}", remplir(chemin, "1"));
            let (statut, _) = app.api(methode.clone(), &chemin, None, None).await;
            assert_eq!(statut, StatusCode::UNAUTHORIZED, "{methode} {chemin}");
        }
    }
    // Une route inconnue ne se distingue qu'avec un jeton.
    let inconnue = "/api/app/v1/spaces/perso/members";
    assert_eq!(
        app.api(Method::GET, inconnue, None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (acces, _) = telephone(&app, ALICE).await;
    assert_eq!(
        statut(&app, Method::GET, inconnue, &acces).await,
        StatusCode::NOT_FOUND
    );
}

/// Chaque route de la liste est vraiment servie à un compte d'école : une route
/// oubliée serait un 404 dans l'app.
#[tokio::test]
async fn t02_chaque_route_est_servie_a_une_ecole() {
    let (app, a, _) = deux_ecoles().await;
    dashu::appli::regler(&app.state.db, a, true).await.unwrap();
    let (acces, _) = telephone(&app, A1).await;
    allumer_modules(&app, &acces).await;
    for (chemin, methodes) in PORTE.iter().filter(|(c, _)| !c.starts_with("/app/")) {
        for methode in *methodes {
            let chemin = format!("/api/app/v1{}", remplir(chemin, "1"));
            let (statut, corps) = app.api(methode.clone(), &chemin, None, Some(&acces)).await;
            assert!(
                ![
                    StatusCode::UNAUTHORIZED,
                    StatusCode::METHOD_NOT_ALLOWED,
                    StatusCode::INTERNAL_SERVER_ERROR
                ]
                .contains(&statut),
                "{methode} {chemin} : {statut}"
            );
            assert_ne!(
                corps["error"], "route d'API inconnue",
                "{methode} {chemin} : {statut}"
            );
        }
    }
    let (_, moi) = app
        .api(Method::GET, "/api/app/v1/moi", None, Some(&acces))
        .await;
    assert_eq!(moi["ecole"], "École A", "{moi}");
    assert_eq!(moi["email"], A1);
}

/// `PUT /settings/modules/{id}` : le statut, et les modules coupés ensuite.
async fn regler_module(app: &TestApp, acces: &str, id: &str, corps: Value) -> (StatusCode, Value) {
    let chemin = format!("/api/app/v1/settings/modules/{id}");
    app.api(Method::PUT, &chemin, Some(corps), Some(acces))
        .await
}

async fn allumer_modules(app: &TestApp, acces: &str) {
    for id in ["revisions", "candidatures", "minuteur", "tableaux"] {
        let (statut, recu) = regler_module(app, acces, id, json!({ "enabled": true })).await;
        assert_eq!(statut, StatusCode::OK, "{id} {recu}");
    }
}

/// Un module s'allume et s'éteint depuis l'app, école comprise ; `/moi` suit ;
/// ce qui n'est pas à régler répond 404, une école n'a jamais la Mémoire.
#[tokio::test]
async fn un_module_s_allume_et_s_eteint_depuis_l_app() {
    let (app, a, _) = deux_ecoles().await;
    dashu::appli::regler(&app.state.db, a, true).await.unwrap();
    let (acces, _) = telephone(&app, A1).await;
    let coupes = async || {
        let (_, moi) = app
            .api(Method::GET, "/api/app/v1/moi", None, Some(&acces))
            .await;
        moi["modules_coupes"].clone()
    };
    for (id, chemin) in [
        ("revisions", "/revisions/decks"),
        ("candidatures", "/candidatures"),
        ("minuteur", "/minuteur"),
        ("tableaux", "/tableaux"),
    ] {
        let chemin = format!("/api/app/v1{chemin}");
        let contient = |liste: &Value| liste.as_array().unwrap().contains(&json!(id));
        // Éteint tant que le compte ne l'a pas allumé, sauf Tableaux, allumé d'office pour un compte d'école.
        let d_office = id == "tableaux";
        assert_eq!(contient(&coupes().await), !d_office, "{id}");
        assert_eq!(
            statut(&app, Method::GET, &chemin, &acces).await,
            if d_office {
                StatusCode::OK
            } else {
                StatusCode::NOT_FOUND
            }
        );
        for allume in [true, false] {
            let (recu, corps) = regler_module(&app, &acces, id, json!({ "enabled": allume })).await;
            assert_eq!(recu, StatusCode::OK, "{id} {corps}");
            assert_eq!(corps["modules_coupes"], coupes().await, "{id}");
            assert_eq!(contient(&corps["modules_coupes"]), !allume, "{id}");
            let attendu = if allume {
                StatusCode::OK
            } else {
                StatusCode::NOT_FOUND
            };
            assert_eq!(
                statut(&app, Method::GET, &chemin, &acces).await,
                attendu,
                "{id} {allume}"
            );
        }
    }
    let (alice, _) = telephone(&app, ALICE).await;
    for jeton in [&acces, &alice] {
        for id in ["memoire", "1life", "dashboard", "inconnu"] {
            let (recu, _) = regler_module(&app, jeton, id, json!({ "enabled": true })).await;
            assert_eq!(recu, StatusCode::NOT_FOUND, "{id}");
        }
    }
    let (recu, _) = regler_module(&app, &acces, "minuteur", json!({})).await;
    assert_eq!(recu, StatusCode::BAD_REQUEST);
}

/// Un brouillon de l'iPhone n'écrase pas une note changée ailleurs.
#[tokio::test]
async fn une_revision_depassee_n_ecrit_rien() {
    let app = TestApp::new().await;
    let (acces, _) = telephone(&app, ALICE).await;
    let note = note_in(&app, ALICE, "perso", "Bonjour").await;
    let chemin = format!("/api/app/v1/notes/{note}");
    let (_, lue) = app.api(Method::GET, &chemin, None, Some(&acces)).await;
    let modifier = async |texte: &str| {
        let corps = json!({ "body_md": texte, "revision": lue["revision"] });
        app.api(Method::PATCH, &chemin, Some(corps), Some(&acces))
            .await
            .0
    };
    assert!(lue["revision"].is_i64(), "{lue}");
    assert_eq!(modifier("Du collègue").await, StatusCode::OK);
    assert_eq!(modifier("Du brouillon").await, StatusCode::CONFLICT);
    assert_eq!(app.note_text(note).await.1, "Du collègue");
}

/// N° 3 et 5 : le jeton d'app, même d'un compte d'école, n'ouvre ni l'API, ni
/// `/mcp`, ni une page du site.
#[tokio::test]
async fn t03_le_jeton_d_app_ne_sert_qu_a_l_app() {
    let (app, a, _) = deux_ecoles().await;
    // Les routes du signalement n'existent qu'avec l'interrupteur.
    let app = app.avec_signalement();
    dashu::appli::regler(&app.state.db, a, true).await.unwrap();
    let api = routes(&source("src/api"));
    assert!(api.len() > 30, "{}", api.len());
    for email in [A1, ALICE] {
        let (acces, renouvellement) = telephone(&app, email).await;
        for (chemin, methodes) in &api {
            for methode in methodes {
                let chemin = format!("/api/v1{}", remplir(chemin, "1"));
                assert_eq!(
                    statut(&app, methode.clone(), &chemin, &acces).await,
                    StatusCode::UNAUTHORIZED,
                    "{methode} {chemin}"
                );
            }
        }
        for jeton in [&acces, &renouvellement] {
            for methode in ["initialize", "tools/list", "tools/call"] {
                let corps = json!({ "jsonrpc": "2.0", "id": 1, "method": methode,
                    "params": { "name": "lister_taches", "arguments": {} } });
                let (statut, _) = app
                    .api(Method::POST, "/mcp", Some(corps), Some(jeton))
                    .await;
                assert_eq!(statut, StatusCode::UNAUTHORIZED, "{methode}");
            }
        }
        // Le renouvellement n'est pas un accès.
        assert_eq!(lit(&app, &renouvellement).await, StatusCode::UNAUTHORIZED);
        for page in ["/memoire", "/1life", "/settings/connexions", "/"] {
            let r = app
                .client()
                .with_header("authorization", &format!("Bearer {acces}"))
                .get(page)
                .await;
            // 404 : la mémoire n'est pas branchée dans ce montage.
            assert!(
                r.location() == "/login" || r.status == StatusCode::NOT_FOUND,
                "{page} : {}",
                r.status
            );
        }
    }
    rien_de_cree(&app).await;
}

/// N° 4 : aucun autre jeton n'ouvre l'app, et aucun code ne se croise.
#[tokio::test]
async fn t04_les_autres_jetons_et_codes_sont_refuses() {
    let app = TestApp::new().await;
    let personnel = crate::common::token(&app, ALICE, "Raccourcis").await;
    let mut c = app.logged_in(ALICE).await;
    let client = oauth::register(&app, oauth::CLAUDE_CALLBACK).await;
    let code_claude = oauth::authorize(&mut c, &client, oauth::CLAUDE_CALLBACK).await;
    refuse(echanger(&app, &code_claude, VERIFIER).await);
    let (statut_oauth, claude) =
        oauth::exchange(&app, &client, oauth::CLAUDE_CALLBACK, &code_claude).await;
    assert_eq!(statut_oauth, StatusCode::OK, "{claude}");
    let acces_claude = claude["access_token"].as_str().unwrap();
    refuse(renouveler(&app, claude["refresh_token"].as_str().unwrap()).await);
    for (chemin, methodes) in PORTE.iter().filter(|(c, _)| !c.starts_with("/app/")) {
        for methode in *methodes {
            let chemin = format!("/api/app/v1{}", remplir(chemin, "1"));
            for jeton in [personnel.as_str(), acces_claude, API_TOKEN] {
                let statut = statut(&app, methode.clone(), &chemin, jeton).await;
                // Le compteur des jetons inconnus finit par répondre 429.
                assert!(
                    [StatusCode::UNAUTHORIZED, StatusCode::TOO_MANY_REQUESTS].contains(&statut),
                    "{methode} {chemin} : {statut}"
                );
            }
        }
    }
    let code_app = code(&mut c).await;
    let (statut, corps) = oauth::exchange(&app, &client, oauth::CLAUDE_CALLBACK, &code_app).await;
    assert_eq!(statut, StatusCode::BAD_REQUEST);
    assert_eq!(corps["error"], "invalid_grant");
    // Exigence 2 : l'adresse de l'app ne s'enregistre pas chez OAuth.
    let (statut, _) = app
        .api(
            Method::POST,
            "/oauth/register",
            Some(json!({ "client_name": "Survol", "redirect_uris": ["dev.survol.app:/retour"] })),
            None,
        )
        .await;
    assert_eq!(statut, StatusCode::BAD_REQUEST);
}

/// N° 7 : chaque coupure vaut à la requête suivante.
#[tokio::test]
async fn t07_chaque_coupure_vaut_a_la_requete_suivante() {
    let app = TestApp::new().await;
    let mut mac = app.logged_in(ALICE).await;
    let (un, renouvellement) = telephone(&app, ALICE).await;
    let (autre, _) = telephone(&app, BOB).await;
    let (deux, _) = telephone(&app, ALICE).await;

    // L'appareil est dans la liste, une seule fois, et se retire.
    let page = mac.get("/settings/compte").await;
    assert_eq!(page.body.matches("App Survol · iPhone").count(), 2);
    let ligne = nombre(
        &app,
        "SELECT autorisation_id FROM app_jetons WHERE sorte = 'acces' ORDER BY autorisation_id",
    )
    .await;
    let retirer = format!("/settings/sessions/app/{ligne}/revoke");
    assert!(page.body.contains(&retirer));
    let mut bob = app.logged_in(BOB).await;
    assert_eq!(bob.post(&retirer, &[]).await.status, StatusCode::NOT_FOUND);
    assert_eq!(lit(&app, &un).await, StatusCode::OK);
    assert_eq!(mac.post(&retirer, &[]).await.location(), "/settings/compte");
    assert_eq!(lit(&app, &un).await, StatusCode::UNAUTHORIZED);
    refuse(renouveler(&app, &renouvellement).await);
    assert_eq!(lit(&app, &deux).await, StatusCode::OK);

    mac.post("/settings/sessions/revoke-others", &[]).await;
    assert_eq!(lit(&app, &deux).await, StatusCode::UNAUTHORIZED);
    assert_eq!(mac.get("/").await.status, StatusCode::OK);

    let (acces, _) = connecter(&app, &mut mac).await;
    assert_eq!(lit(&app, &acces).await, StatusCode::OK);
    let nouveau = "un nouveau mot de passe";
    mac.post(
        "/settings/password",
        &[
            ("current", PASSWORD),
            ("new", nouveau),
            ("confirm", nouveau),
        ],
    )
    .await;
    assert_eq!(lit(&app, &acces).await, StatusCode::UNAUTHORIZED);

    let (acces, _) = connecter(&app, &mut mac).await;
    dashu::auth::set_password(&app.state.db, ALICE, PASSWORD.into())
        .await
        .unwrap();
    assert_eq!(lit(&app, &acces).await, StatusCode::UNAUTHORIZED);

    // Bob n'a rien perdu ; son compte supprimé ne laisse aucune ligne.
    assert_eq!(lit(&app, &autre).await, StatusCode::OK);
    let r = bob
        .post("/settings/donnees/supprimer", &[("password", PASSWORD)])
        .await;
    assert_eq!(r.location(), "/login?compte=supprime", "{}", r.body);
    assert_eq!(lit(&app, &autre).await, StatusCode::UNAUTHORIZED);
    for table in ["app_autorisations", "app_jetons"] {
        assert_eq!(
            nombre(&app, &format!("SELECT count(*) FROM {table}")).await,
            0,
            "{table}"
        );
    }
}

/// N° 7 (école) et 22 : app coupée, école fermée, compte retiré, fin à 90
/// jours, coupure générale.
#[tokio::test]
async fn t22_couper_une_ecole_ou_toute_l_app() {
    let (app, a, b) = deux_ecoles().await;
    let db = &app.state.db;
    for ecole in [a, b] {
        dashu::appli::regler(db, ecole, true).await.unwrap();
    }
    let (chez_a, renouvellement_a) = telephone(&app, A1).await;
    let (chez_b, renouvellement_b) = telephone(&app, B1).await;
    let note = note_in(&app, B1, "perso", "Bonjour").await;
    let vue = editeur(&app, &chez_b, note).await;
    // Couper retire les téléphones : rouvrir n'en ranime aucun.
    dashu::appli::regler(db, a, false).await.unwrap();
    assert_eq!(lit(&app, &chez_a).await, StatusCode::UNAUTHORIZED);
    dashu::appli::regler(db, a, true).await.unwrap();
    assert_eq!(lit(&app, &chez_a).await, StatusCode::UNAUTHORIZED);
    refuse(renouveler(&app, &renouvellement_a).await);
    assert_eq!(lit(&app, &chez_b).await, StatusCode::OK);

    // Toute l'app : 503, personne n'est déconnecté.
    let comptes = [ALICE, BOB, A1, B1].join(",");
    let coupee = app
        .restarted(&[("APP_IOS", "off"), ("ALLOWED_EMAILS", &comptes)])
        .await;
    assert_eq!(lit(&coupee, &chez_b).await, StatusCode::SERVICE_UNAVAILABLE);
    let (statut, corps) = renouveler(&coupee, &renouvellement_b).await;
    assert_eq!(statut, StatusCode::SERVICE_UNAVAILABLE);
    assert_ne!(corps["error"], "invalid_grant");
    // Un éditeur déjà ouvert se ferme aussi, page et direct.
    let mut ouvert = coupee.client();
    ouvert.set_session_cookie(vue.session_cookie().unwrap());
    assert_eq!(
        page_note(&mut ouvert, note, None).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        ouvert.get(&format!("/notes/{note}/live")).await.status,
        StatusCode::UNAUTHORIZED
    );
    let mut c = coupee.logged_in(ALICE).await;
    assert_eq!(
        demander(&mut c).await.status,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        lit(&app, &chez_b).await,
        StatusCode::OK,
        "rallumée, rien à refaire"
    );

    // École fermée (sans attendre la suppression des comptes).
    executer(
        &app,
        &format!("UPDATE organisations SET closed_at = 1 WHERE id = {b}"),
    )
    .await;
    assert_eq!(lit(&app, &chez_b).await, StatusCode::UNAUTHORIZED);
    refuse(renouveler(&app, &renouvellement_b).await);

    // Un compte personnel entré dans une école : la fin à 90 jours compte
    // depuis la connexion.
    let (acces, renouvellement) = telephone(&app, BOB).await;
    executer(
        &app,
        &format!(
            "UPDATE app_autorisations SET cree_le = cree_le - {}",
            91 * JOUR
        ),
    )
    .await;
    assert_eq!(lit(&app, &acces).await, StatusCode::OK);
    executer(
        &app,
        &format!("UPDATE users SET organisation_id = {a} WHERE email = '{BOB}'"),
    )
    .await;
    assert_eq!(lit(&app, &acces).await, StatusCode::UNAUTHORIZED);
    refuse(renouveler(&app, &renouvellement).await);
    dashu::appli::jetons::purger(db, dashu::time::now())
        .await
        .unwrap();
    assert_eq!(
        nombre(
            &app,
            "SELECT count(*) FROM app_autorisations a JOIN users u ON u.id = a.user_id
              WHERE u.email = 'bob@example.test'"
        )
        .await,
        0
    );

    // 30 jours sans usage.
    let (acces, renouvellement) = telephone(&app, ALICE).await;
    executer(
        &app,
        &format!("UPDATE app_autorisations SET vu_le = vu_le - {}", 30 * JOUR),
    )
    .await;
    assert_eq!(lit(&app, &acces).await, StatusCode::UNAUTHORIZED);
    refuse(renouveler(&app, &renouvellement).await);
}

/// N° 7 : « Microsoft seul » activé après coup, puis retiré. N° 19 : compte créé
/// par Microsoft, compte à lier : le parcours revient à la page de l'app.
#[tokio::test]
async fn t19_par_microsoft_et_microsoft_seul() {
    let p = microsoft::pilote().await;
    let app = &p.app;
    let db = &app.state.db;
    dashu::appli::regler(db, p.a, true).await.unwrap();
    dashu::auth::set_password(db, microsoft::ADMIN_A, PASSWORD.into())
        .await
        .unwrap();
    let (par_mot_de_passe, renouvellement) = telephone(app, microsoft::ADMIN_A).await;

    // Compte créé pendant le parcours.
    let mut eleve = app.client();
    assert_eq!(demander(&mut eleve).await.location(), "/login");
    let depart = microsoft::partir(&mut eleve).await;
    let identite = microsoft::membre_a(&p, &depart, "oid-1", "eleve@ecole-a.test");
    let r = microsoft::revenir(&p, &mut eleve, &depart, &identite).await;
    assert_eq!(r.location(), "/auth/microsoft/creer", "{}", r.body);
    let cree = microsoft::creer(&mut eleve, true).await;
    assert_eq!(cree.location(), "/app/connexion", "{}", cree.body);
    let page = eleve
        .with_header("user-agent", IPHONE)
        .get("/app/connexion")
        .await;
    assert!(page.body.contains("eleve@ecole-a.test"), "{}", page.body);
    let code = code_de(&toucher(&mut eleve, &page, "continuer").await);
    let (par_microsoft, _) = paire(echanger(app, &code, VERIFIER).await);

    organisations::microsoft_seul(db, p.a, true).await.unwrap();
    assert_eq!(lit(app, &par_mot_de_passe).await, StatusCode::UNAUTHORIZED);
    assert_eq!(lit(app, &par_microsoft).await, StatusCode::OK);
    // Déjà connecté au site, puis par Microsoft : retour direct à la page.
    let mut eleve = app.client();
    demander(&mut eleve).await;
    let depart = microsoft::partir(&mut eleve).await;
    let identite = microsoft::membre_a(&p, &depart, "oid-1", "eleve@ecole-a.test");
    let r = microsoft::revenir(&p, &mut eleve, &depart, &identite).await;
    assert_eq!(r.location(), "/app/connexion");

    // Compte à lier : la liaison d'abord, puis la page de l'app.
    let mut admin = app.logged_in(microsoft::ADMIN_A).await;
    assert_eq!(demander(&mut admin).await.location(), "/microsoft/lier");
    assert_eq!(
        nombre(
            app,
            "SELECT count(*) FROM app_jetons WHERE sorte = 'code' AND utilise_le IS NULL"
        )
        .await,
        0
    );
    let page = admin.get("/microsoft/lier").await;
    let csrf = microsoft::csrf_de(&page);
    let depart = microsoft::depart_de(
        &admin
            .post_without_csrf("/settings/microsoft/lier", &[("_csrf", &csrf)])
            .await,
    );
    let identite = microsoft::membre_a(&p, &depart, "oid-admin", microsoft::ADMIN_A);
    let r = microsoft::revenir(&p, &mut admin, &depart, &identite).await;
    assert_eq!(r.location(), "/app/connexion", "{}", r.body);
    let (acces, _) = connecter(app, &mut admin).await;
    assert_eq!(lit(app, &acces).await, StatusCode::OK);

    organisations::microsoft_seul(db, p.a, false).await.unwrap();
    assert_eq!(lit(app, &par_mot_de_passe).await, StatusCode::UNAUTHORIZED);
    refuse(renouveler(app, &renouvellement).await);
}

/// N° 19 : une autorisation de Claude en attente ne détourne pas l'app ;
/// périmée, elle ne détourne plus personne. « Changer de compte ». Exigence 3 :
/// la page n'est jamais sautée.
#[tokio::test]
async fn t19_le_retour_apres_connexion_ne_se_perd_pas() {
    let app = TestApp::new().await;
    let client = oauth::register(&app, oauth::CLAUDE_CALLBACK).await;
    let claude = oauth::authorize_url(&client, oauth::CLAUDE_CALLBACK, oauth::CHALLENGE);
    let mut c = app.client();
    c.get(&claude).await;
    assert_eq!(demander(&mut c).await.location(), "/login");
    assert!(
        c.get("/login")
            .await
            .body
            .contains("pour ouvrir Survol sur ton iPhone")
    );
    assert_eq!(c.login(ALICE, PASSWORD).await.location(), "/app/connexion");
    let page = c
        .with_header("user-agent", IPHONE)
        .get("/app/connexion")
        .await;
    assert!(page.body.contains(ALICE));
    assert_eq!(page.header("cache-control"), "no-store");
    assert!(
        page.header("content-security-policy")
            .contains("form-action 'self' dev.survol.app:;"),
        "{}",
        page.header("content-security-policy")
    );

    // Changer de compte.
    let r = toucher(&mut c, &page, "changer").await;
    assert_eq!(r.location(), "/login");
    assert_eq!(
        c.get("/settings/compte").await.location(),
        "/login",
        "session vidée"
    );
    assert_eq!(c.login(BOB, PASSWORD).await.location(), "/app/connexion");
    let page = c
        .with_header("user-agent", IPHONE)
        .get("/app/connexion")
        .await;
    assert!(page.body.contains(BOB) && !page.body.contains(ALICE));
    let r = toucher(&mut c, &page, "continuer").await;
    assert_eq!(r.header("cache-control"), "no-store");
    assert!(r.location().ends_with(&format!("&etat={ETAT}")));
    let (acces, _) = paire(echanger(&app, &code_de(&r), VERIFIER).await);
    let (_, taches) = app
        .api(Method::GET, "/api/app/v1/settings", None, Some(&acces))
        .await;
    assert_eq!(taches["email"], BOB, "{taches}");
    // Deux connexions de suite : deux pages.
    let page = demander(&mut c).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("Continuer"));

    // Session révoquée ailleurs : la demande survit à la session vidée.
    let mut vieux = app.logged_in(ALICE).await;
    executer(&app, "UPDATE users SET session_epoch = session_epoch + 1").await;
    assert_eq!(demander(&mut vieux).await.location(), "/login");
    assert_eq!(
        vieux.login(ALICE, PASSWORD).await.location(),
        "/app/connexion"
    );

    // Une attente de Claude périmée est ignorée ; valable, elle passe.
    let mut c = app.client();
    c.get(&claude).await;
    let session = session_de(&app, &c);
    let mut attente: Value = session.get("oauth_pending").await.unwrap().unwrap();
    attente["created_at"] = json!(0);
    ecrire_session(&app, &c, "oauth_pending", attente).await;
    assert_eq!(c.login(ALICE, PASSWORD).await.location(), "/");
    let mut c = app.client();
    c.get(&claude).await;
    assert_eq!(
        c.login(ALICE, PASSWORD).await.location(),
        "/oauth/authorize"
    );
}

/// Un lien reçu par courriel ouvre la session dans le même Safari : il revient
/// aussi à la page de l'app.
#[tokio::test]
async fn t19_apres_un_mot_de_passe_reinitialise() {
    let (app, faux) = crate::reinit::app().await;
    let (acces, _) = telephone(&app, ALICE).await;
    crate::reinit::demander(&app, ALICE).await;
    let lien = crate::rejoindre::jeton_du(&crate::rejoindre::attendre(&faux, 1).await[0]);
    let mut c = app.client();
    demander(&mut c).await;
    let mdp = crate::reinit::NOUVEAU;
    let r = crate::reinit::changer(&mut c, &lien, mdp, mdp).await;
    assert_eq!(r.location(), "/app/connexion", "{}", r.body);
    assert_eq!(lit(&app, &acces).await, StatusCode::UNAUTHORIZED);
}

/// N° 20 : deux onglets, compte changé entre-temps, CSRF ; n° 21 : demande mal
/// formée ; I6 : un ordinateur n'a rien à faire ici.
#[tokio::test]
async fn t20_la_page_ne_vaut_que_pour_ce_qu_elle_montre() {
    let app = TestApp::new().await;
    let mut c = app.logged_in(ALICE).await;
    // Deux onglets, deux défis : le second ne change pas le premier.
    let premier = demander(&mut c).await;
    let second = c
        .with_header("user-agent", IPHONE)
        .get(&adresse(&defi(VERIFIER_2), "un-autre-etat", "essai"))
        .await;
    let un = code_de(&toucher(&mut c, &premier, "continuer").await);
    let deux = code_de(&toucher(&mut c, &second, "continuer").await);
    refuse(echanger(&app, &un, VERIFIER_2).await);
    paire(echanger(&app, &deux, VERIFIER_2).await);
    let un = code(&mut c).await;
    paire(echanger(&app, &un, VERIFIER).await);

    // Le compte a changé entre la page et le bouton.
    let page = demander(&mut c).await;
    let avant = nombre(&app, "SELECT count(*) FROM app_jetons").await;
    c.post("/logout", &[]).await;
    c.login(BOB, PASSWORD).await;
    let csrf = c.csrf.clone().unwrap();
    let form = |compte: String| {
        vec![
            ("_csrf", csrf.clone()),
            ("defi", DEFI.to_string()),
            ("etat", ETAT.to_string()),
            ("canal", "essai".to_string()),
            ("compte", compte),
            ("action", "continuer".to_string()),
        ]
    };
    let envoi = form(champ(&page, "compte"));
    let envoi: Vec<(&str, &str)> = envoi.iter().map(|(n, v)| (*n, v.as_str())).collect();
    let r = c.post_without_csrf("/app/connexion", &envoi).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains(BOB), "la page est remontrée");
    assert_eq!(
        nombre(&app, "SELECT count(*) FROM app_jetons").await,
        avant,
        "aucun code"
    );
    // Sans jeton CSRF.
    let bob = app.user_id(BOB).await.to_string();
    let envoi = form(bob);
    let envoi: Vec<(&str, &str)> = envoi[1..].iter().map(|(n, v)| (*n, v.as_str())).collect();
    assert_eq!(
        c.post_without_csrf("/app/connexion", &envoi).await.status,
        StatusCode::FORBIDDEN
    );

    for mauvaise in [
        adresse("court", ETAT, "essai"),
        adresse(DEFI, "court", "essai"),
        adresse(DEFI, "avec%26un%3Dautre", "essai"),
        adresse(DEFI, ETAT, "autre"),
        format!("/app/connexion?etat={ETAT}&canal=essai"),
    ] {
        let r = c.with_header("user-agent", IPHONE).get(&mauvaise).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{mauvaise}");
    }
    assert_eq!(
        app.client()
            .with_header("user-agent", IPHONE)
            .get("/app/connexion")
            .await
            .status,
        StatusCode::BAD_REQUEST,
        "rien en attente"
    );
    for agent in ["Windows NT 10.0", "Android 16", "X11; Linux x86_64"] {
        let r = c
            .with_header("user-agent", agent)
            .get(&adresse(DEFI, ETAT, "essai"))
            .await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{agent}");
    }
    // Un iPad se présente comme un Mac.
    let r = c
        .with_header("user-agent", MAC)
        .get(&adresse(DEFI, ETAT, "essai"))
        .await;
    assert_eq!(r.status, StatusCode::OK);
}

/// Règle 4.8 d'Apple : la version de l'App Store ne montre pas Google.
#[tokio::test]
async fn t20_le_canal_store_cache_google() {
    let app = TestApp::with_google("http://127.0.0.1:9").await;
    for (canal, visible) in [("essai", true), ("store", false)] {
        let mut c = app.client();
        c.with_header("user-agent", IPHONE)
            .get(&adresse(DEFI, ETAT, canal))
            .await;
        let page = c.get("/login").await;
        assert_eq!(page.body.contains("/auth/google"), visible, "{canal}");
    }
}

/// N° 21 : le code. Mauvais vérificateur, 61 secondes, rejoué, mot de passe
/// changé ou école fermée entre-temps ; cinq codes vivants au plus.
#[tokio::test]
async fn t21_un_code_ne_sert_qu_une_fois_et_pas_longtemps() {
    let app = TestApp::new().await;
    let mut c = app.logged_in(ALICE).await;
    // Pas encore échangé : invisible dans Appareils.
    let un = code(&mut c).await;
    assert!(
        !c.get("/settings/compte")
            .await
            .body
            .contains("App Survol ·")
    );
    refuse(echanger(&app, &un, VERIFIER_2).await);
    refuse(echanger(&app, &un, VERIFIER).await);

    let un = code(&mut c).await;
    executer(&app, "UPDATE app_jetons SET expire_le = expire_le - 61").await;
    refuse(echanger(&app, &un, VERIFIER).await);

    let un = code(&mut c).await;
    let (acces, renouvellement) = paire(echanger(&app, &un, VERIFIER).await);
    assert_eq!(lit(&app, &acces).await, StatusCode::OK);
    refuse(echanger(&app, &un, VERIFIER).await);
    assert_eq!(lit(&app, &acces).await, StatusCode::UNAUTHORIZED);
    refuse(renouveler(&app, &renouvellement).await);

    let un = code(&mut c).await;
    executer(&app, "UPDATE users SET session_epoch = session_epoch + 1").await;
    refuse(echanger(&app, &un, VERIFIER).await);

    let mut c = app.logged_in(ALICE).await;
    let mut codes = Vec::new();
    for _ in 0..6 {
        codes.push(code(&mut c).await);
    }
    assert_eq!(
        nombre(&app, "SELECT count(*) FROM app_autorisations").await,
        5
    );
    refuse(echanger(&app, &codes[0], VERIFIER).await);
    paire(echanger(&app, &codes[1], VERIFIER).await);
    // Ménage : les codes oubliés partent avec leur autorisation.
    dashu::appli::jetons::purger(&app.state.db, dashu::time::now() + 61)
        .await
        .unwrap();
    assert_eq!(
        nombre(&app, "SELECT count(*) FROM app_autorisations").await,
        1
    );
    // Corps illisible : 400, mais jamais « invalid_grant », qui déconnecte.
    let (statut, corps) = jeton(&app, json!({ "sorte": "autre" })).await;
    assert_eq!(statut, StatusCode::BAD_REQUEST);
    assert_ne!(corps["error"], "invalid_grant");

    let (app, a, _) = deux_ecoles().await;
    dashu::appli::regler(&app.state.db, a, true).await.unwrap();
    let mut eleve = app.logged_in(A1).await;
    let un = code(&mut eleve).await;
    executer(
        &app,
        &format!("UPDATE organisations SET closed_at = 1 WHERE id = {a}"),
    )
    .await;
    refuse(echanger(&app, &un, VERIFIER).await);
}

// ---------------------------------------------------------------------
// Le renouvellement
// ---------------------------------------------------------------------

const VIVANTS: &str = "SELECT count(*) FROM app_jetons
    WHERE sorte = 'renouvellement' AND utilise_le IS NULL AND remplace_le IS NULL";

async fn vieillir(app: &TestApp, secondes: i64) {
    executer(
        app,
        &format!("UPDATE app_jetons SET utilise_le = utilise_le - {secondes}"),
    )
    .await;
}

/// N° 8 : R0 → R1 → R2, puis R0 ; deux demandes en parallèle.
#[tokio::test]
async fn t08_un_ancien_jeton_qui_revient_coupe_tout() {
    let app = TestApp::new().await;
    let (_, r0) = telephone(&app, ALICE).await;
    let (_, r1) = paire(renouveler(&app, &r0).await);
    let (a2, r2) = paire(renouveler(&app, &r1).await);
    assert_eq!(nombre(&app, VIVANTS).await, 1);
    refuse(renouveler(&app, &r0).await);
    assert_eq!(lit(&app, &a2).await, StatusCode::UNAUTHORIZED);
    refuse(renouveler(&app, &r2).await);

    // En parallèle : une seule suite vit, et l'autre coupe tout.
    let (_, r0) = telephone(&app, ALICE).await;
    let (x, y) = tokio::join!(renouveler(&app, &r0), renouveler(&app, &r0));
    assert_eq!(nombre(&app, VIVANTS).await, 1);
    let ((ax, rx), (ay, ry)) = (paire(x), paire(y));
    let x_vit = lit(&app, &ax).await == StatusCode::OK;
    let y_vit = lit(&app, &ay).await == StatusCode::OK;
    assert!(x_vit != y_vit, "un seul accès vaut");
    refuse(renouveler(&app, if x_vit { &ry } else { &rx }).await);
    let vivant = if x_vit { &ax } else { &ay };
    assert_eq!(lit(&app, vivant).await, StatusCode::UNAUTHORIZED);
}

/// N° 14 et A3 de Yasmine : la réponse perdue. R0 est repris une fois, dans les
/// 24 heures, si ni R1 ni son accès n'ont servi.
#[tokio::test]
async fn t14_une_reponse_perdue_est_reprise_une_fois() {
    let app = TestApp::new().await;
    let tout_est_tombe = async |acces: &str| {
        assert_eq!(lit(&app, acces).await, StatusCode::UNAUTHORIZED);
        assert_eq!(
            nombre(&app, "SELECT count(*) FROM app_autorisations").await,
            0
        );
    };
    // À 10 secondes, à 10 minutes, à 23 heures : R1'. Le voleur qui avait R1
    // n'a plus d'accès, et son retour coupe tout.
    for age in [10, 600, 23 * 3600] {
        let (_, r0) = telephone(&app, ALICE).await;
        let (a1, r1) = paire(renouveler(&app, &r0).await);
        vieillir(&app, age).await;
        let (a1b, r1b) = paire(renouveler(&app, &r0).await);
        assert_eq!(nombre(&app, VIVANTS).await, 1, "à {age} s");
        assert_eq!(lit(&app, &a1).await, StatusCode::UNAUTHORIZED);
        assert_eq!(lit(&app, &a1b).await, StatusCode::OK);
        refuse(renouveler(&app, &r1).await);
        tout_est_tombe(&a1b).await;
        refuse(renouveler(&app, &r1b).await);
    }
    // La suite reprise continue normalement.
    let (_, r0) = telephone(&app, ALICE).await;
    paire(renouveler(&app, &r0).await);
    let (_, r1b) = paire(renouveler(&app, &r0).await);
    let (a2, r2) = paire(renouveler(&app, &r1b).await);
    assert_eq!(lit(&app, &a2).await, StatusCode::OK);
    // Une troisième fois : tout tombe.
    refuse(renouveler(&app, &r0).await);
    tout_est_tombe(&a2).await;
    refuse(renouveler(&app, &r2).await);

    let (_, r0) = telephone(&app, ALICE).await;
    paire(renouveler(&app, &r0).await);
    let (a1b, _) = paire(renouveler(&app, &r0).await);
    refuse(renouveler(&app, &r0).await);
    tout_est_tombe(&a1b).await;

    // Au bout de 24 heures : tout tombe.
    let (_, r0) = telephone(&app, ALICE).await;
    let (a1, _) = paire(renouveler(&app, &r0).await);
    vieillir(&app, JOUR).await;
    refuse(renouveler(&app, &r0).await);
    tout_est_tombe(&a1).await;
}

/// Un vol reste détecté : dès que l'un des deux a servi, R0 coupe tout, même à
/// 1 seconde. Que le voleur soit passé avant ou après n'y change rien.
#[tokio::test]
async fn t14_un_vol_reste_detecte() {
    let app = TestApp::new().await;
    // L'accès de R1 a servi : la réponse n'était pas perdue.
    let (_, r0) = telephone(&app, ALICE).await;
    let (a1, r1) = paire(renouveler(&app, &r0).await);
    assert_eq!(lit(&app, &a1).await, StatusCode::OK);
    refuse(renouveler(&app, &r0).await);
    assert_eq!(lit(&app, &a1).await, StatusCode::UNAUTHORIZED);
    refuse(renouveler(&app, &r1).await);

    // R1 a servi : même chose.
    let (_, r0) = telephone(&app, ALICE).await;
    let (_, r1) = paire(renouveler(&app, &r0).await);
    let (a2, _) = paire(renouveler(&app, &r1).await);
    refuse(renouveler(&app, &r0).await);
    assert_eq!(lit(&app, &a2).await, StatusCode::UNAUTHORIZED);

    // La victime perd sa réponse, le voleur reprend R0 et s'en sert : la
    // victime, en revenant, coupe tout.
    let (_, r0) = telephone(&app, ALICE).await;
    paire(renouveler(&app, &r0).await);
    let (vole, _) = paire(renouveler(&app, &r0).await);
    assert_eq!(lit(&app, &vole).await, StatusCode::OK);
    refuse(renouveler(&app, &r0).await);
    assert_eq!(lit(&app, &vole).await, StatusCode::UNAUTHORIZED);

    // Le ménage ne fait pas oublier que l'accès a servi.
    let (_, r0) = telephone(&app, ALICE).await;
    let (a1, _) = paire(renouveler(&app, &r0).await);
    assert_eq!(lit(&app, &a1).await, StatusCode::OK);
    executer(&app, "UPDATE app_jetons SET expire_le = expire_le - 7200").await;
    dashu::appli::jetons::purger(&app.state.db, dashu::time::now())
        .await
        .unwrap();
    refuse(renouveler(&app, &r0).await);
}

/// La déconnexion : tout jeton connu suffit, toujours 200.
#[tokio::test]
async fn t13_se_deconnecter_marche_avec_tout_jeton_connu() {
    let app = TestApp::new().await;
    let revoquer = async |jeton: &str| {
        let (statut, _) = app
            .api(
                Method::POST,
                "/app/revoquer",
                Some(json!({ "jeton": jeton })),
                None,
            )
            .await;
        assert_eq!(statut, StatusCode::OK);
        nombre(&app, "SELECT count(*) FROM app_autorisations").await
    };
    // Vivant, déjà utilisé, remplacé.
    let (_, r0) = telephone(&app, ALICE).await;
    assert_eq!(revoquer(&r0).await, 0);
    let (_, r0) = telephone(&app, ALICE).await;
    paire(renouveler(&app, &r0).await);
    assert_eq!(revoquer(&r0).await, 0);
    let (_, r0) = telephone(&app, ALICE).await;
    let (_, r1) = paire(renouveler(&app, &r0).await);
    paire(renouveler(&app, &r0).await);
    assert_eq!(revoquer(&r1).await, 0);
    telephone(&app, ALICE).await;
    assert_eq!(revoquer("survolapp_inconnu").await, 1);
    let (statut, _) = app
        .api(Method::POST, "/app/revoquer", Some(json!([])), None)
        .await;
    assert_eq!(statut, StatusCode::OK);
}

/// N° 13 : lecture seule, module coupé, débit par compte.
#[tokio::test]
async fn t13_les_regles_de_l_api_valent_pour_l_app() {
    let app = TestApp::new().await.avec_paiement().await;
    let mut bob = app.logged_in(BOB).await;
    let note = note_in(&app, BOB, "perso", "Bonjour").await;
    let (acces, _) = connecter(&app, &mut bob).await;
    let corps = json!({ "title": "Réviser", "space": "perso" });
    let creer = async |acces: &str| {
        app.api(
            Method::POST,
            "/api/app/v1/tasks",
            Some(corps.clone()),
            Some(acces),
        )
        .await
        .0
    };
    assert_eq!(creer(&acces).await, StatusCode::CREATED);
    executer(
        &app,
        &format!("UPDATE users SET essai_jusqu_au = 1 WHERE email = '{BOB}'"),
    )
    .await;
    assert_eq!(creer(&acces).await, StatusCode::FORBIDDEN);
    assert_eq!(lit(&app, &acces).await, StatusCode::OK);
    assert_eq!(
        statut(
            &app,
            Method::POST,
            &format!("/api/app/v1/notes/{note}/editeur"),
            &acces
        )
        .await,
        StatusCode::FORBIDDEN
    );
    // Se connecter et renouveler restent possibles.
    let (acces, renouvellement) = connecter(&app, &mut bob).await;
    assert_eq!(lit(&app, &acces).await, StatusCode::OK);
    paire(renouveler(&app, &renouvellement).await);
    // Un espace ne se restaure pas depuis l'app.
    let (alice, _) = telephone(&app, ALICE).await;
    assert_eq!(
        statut(
            &app,
            Method::POST,
            "/api/app/v1/trash/espace/1/restore",
            &alice
        )
        .await,
        StatusCode::FORBIDDEN
    );

    let mut c = app.logged_in(ALICE).await;
    c.post("/settings/modules/tasks", &[]).await;
    assert_eq!(lit(&app, &alice).await, StatusCode::NOT_FOUND);
    let agenda = "/api/app/v1/calendar";
    assert_eq!(
        statut(&app, Method::GET, agenda, &alice).await,
        StatusCode::OK
    );

    let id = app.user_id(ALICE).await;
    while app.state.debit_api.check_key(&id).is_ok() {}
    assert_eq!(
        statut(&app, Method::GET, agenda, &alice).await,
        StatusCode::TOO_MANY_REQUESTS
    );
}

/// Débit de `/app/jeton` : les jetons inventés sont vite arrêtés, sans gêner
/// ceux qui valent quelque chose derrière la même adresse.
#[tokio::test]
async fn t18b_les_jetons_inventes_n_arretent_pas_les_autres() {
    let app = TestApp::new().await;
    let (acces, renouvellement) = telephone(&app, ALICE).await;
    let mut statuts = Vec::new();
    for n in 0..150 {
        statuts.push(renouveler(&app, &format!("survolapp_{n:064}")).await.0);
    }
    assert!(statuts[..100].iter().all(|s| *s == StatusCode::BAD_REQUEST));
    assert_eq!(statuts[149], StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        lit(&app, "survolapp_autre").await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(lit(&app, &acces).await, StatusCode::OK);
    paire(renouveler(&app, &renouvellement).await);
}

/// N° 15 : l'heure de connexion est celle de la session du site.
#[tokio::test]
async fn t15_l_heure_de_connexion_vient_de_la_session() {
    let app = TestApp::new().await;
    let mut c = app.logged_in(ALICE).await;
    let vieille = dashu::time::now() - 20 * JOUR;
    ecrire_session(&app, &c, "signed_in_at", vieille).await;
    connecter(&app, &mut c).await;
    assert_eq!(
        nombre(&app, "SELECT connecte_le FROM app_autorisations").await,
        vieille
    );
}

/// N° 9 : une ressource d'une autre école répond comme une ressource inconnue.
#[tokio::test]
async fn t09_rien_ne_distingue_ce_qui_est_a_un_autre() {
    let (app, a, b) = deux_ecoles().await;
    let app = app.avec_messagerie().await;
    for ecole in [a, b] {
        dashu::messagerie::regler(&app.state.db, ecole, true)
            .await
            .unwrap();
        dashu::appli::regler(&app.state.db, ecole, true)
            .await
            .unwrap();
    }
    let (chez_a, _) = telephone(&app, A1).await;
    let (chez_b, _) = telephone(&app, B1).await;
    let creer = async |chemin: &str, corps: Value| {
        let (statut, recu) = app
            .api(
                Method::POST,
                &format!("/api/app/v1{chemin}"),
                Some(corps),
                Some(&chez_b),
            )
            .await;
        assert_eq!(statut, StatusCode::CREATED, "{chemin} {recu}");
        recu
    };
    let tache = creer("/tasks", json!({ "title": "Secret", "space": "ecole" })).await["id"].clone();
    let note = creer("/notes", json!({ "title": "Secret", "space": "ecole" })).await["id"].clone();
    let evenement = creer(
        "/events",
        json!({ "title": "Secret", "date": "2026-12-23", "all_day": true, "space": "ecole" }),
    )
    .await["id"]
        .clone();
    let dossier =
        creer("/folders", json!({ "name": "Secret", "space": "ecole" })).await["id"].clone();
    let envoi = creer(
        "/files/uploads",
        json!({ "name": "secret.txt", "size": 4, "space": "ecole" }),
    )
    .await["upload"]
        .clone();
    let (statut_envoi, _, recu) = app
        .api_bytes(
            Method::PUT,
            &format!(
                "/api/app/v1/files/uploads/{}?offset=0",
                envoi.as_str().unwrap()
            ),
            Some(b"mot!".to_vec()),
            Some(&chez_b),
        )
        .await;
    assert_eq!(statut_envoi, StatusCode::CREATED);
    let fichier = serde_json::from_slice::<Value>(&recu).unwrap()["id"].clone();
    let corbeille =
        creer("/notes", json!({ "title": "Jetée", "space": "ecole" })).await["id"].clone();
    statut(
        &app,
        Method::DELETE,
        &format!("/api/app/v1/notes/{corbeille}"),
        &chez_b,
    )
    .await;
    executer(
        &app,
        &format!(
            "INSERT INTO spaces (user_id, slug, name, color, icon, position)
             SELECT id, 'clubb', 'Club', 'blue', 'home', 9 FROM users WHERE email = '{B1}'"
        ),
    )
    .await;
    assert_eq!(
        statut(&app, Method::GET, "/api/app/v1/spaces/clubb", &chez_b).await,
        StatusCode::OK
    );

    // Les modules allumés des deux côtés : c'est l'accès qui refuse, pas le module.
    for jeton in [&chez_a, &chez_b] {
        allumer_modules(&app, jeton).await;
    }
    let paquet = creer(
        "/revisions/decks",
        json!({ "name": "Secret", "space": "ecole" }),
    )
    .await["id"]
        .clone();
    let carte = creer(
        &format!("/revisions/decks/{paquet}/cards"),
        json!({ "question": "Secret", "answer": "Secret" }),
    )
    .await["id"]
        .clone();
    let candidature = creer(
        "/candidatures",
        json!({ "organization": "Secret", "position": "Secret" }),
    )
    .await["id"]
        .clone();

    // Une conversation et un message, entre deux comptes de l'école B.
    dashu::annuaire::regler(&app.state.db, b, true)
        .await
        .unwrap();
    executer(
        &app,
        "UPDATE users SET username = 'direction.b' WHERE email = 'direction@ecole-b.test'",
    )
    .await;
    let ecrire = async |chemin: &str, corps: Value| {
        let chemin = format!("/api/app/v1/messaging{chemin}");
        let (statut, recu) = app
            .api(Method::POST, &chemin, Some(corps), Some(&chez_b))
            .await;
        assert_eq!(statut, StatusCode::OK, "{chemin} {recu}");
        recu["id"].clone()
    };
    let direction = app.user_id("direction@ecole-b.test").await;
    let conversation = ecrire("/conversations", json!({ "user": direction })).await;
    let message = ecrire(
        &format!("/conversations/{conversation}/messages"),
        json!({ "text": "Secret", "key": "message-b" }),
    )
    .await;

    let chez_b_ligne = nombre(
        &app,
        &format!(
            "SELECT a.id FROM app_autorisations a JOIN users u ON u.id = a.user_id
              WHERE u.email = '{B1}'"
        ),
    )
    .await;
    // Signaler : la personne, le message, la conversation et la note de B.
    let id_b1 = app.user_id(B1).await;
    let signaler = async |genre: &str, id: String| {
        let corps = json!({ "type": genre, "id": id.parse::<i64>().unwrap(), "reason": "haine" });
        app.api(
            Method::POST,
            "/api/app/v1/reports",
            Some(corps),
            Some(&chez_a),
        )
        .await
    };
    for (genre, id) in [
        ("person", id_b1.to_string()),
        ("message", message.to_string()),
        ("conversation", conversation.to_string()),
        ("note", note.to_string()),
    ] {
        let recu = signaler(genre, id).await;
        assert_eq!(recu.0, StatusCode::NOT_FOUND, "{genre}");
        assert_eq!(recu, signaler(genre, "999999".into()).await, "{genre}");
    }
    assert_eq!(nombre(&app, "SELECT count(*) FROM signalements").await, 0);

    // Une annonce d'avant l'inscription de A1 : elle ne lui est pas adressée.
    executer(
        &app,
        "INSERT INTO annonces (id, titre, texte, publiee_le, fin_le, comptes)
         VALUES (77, 'Secret', 'Secret', 1, 2, 1)",
    )
    .await;

    let tableau =
        creer("/tableaux", json!({ "title": "Secret", "space": "ecole" })).await["id"].clone();

    let mut essayees = 0;
    for (chemin, methodes) in PORTE.iter().filter(|(c, _)| c.contains('{')) {
        let messagerie = chemin.starts_with("/messaging/");
        let module = ["/revisions/", "/candidatures/", "/tableaux/"]
            .iter()
            .any(|debut| chemin.starts_with(debut));
        // Un envoi est un numéro tiré au hasard, propre au compte.
        let (a_lui, inconnu) = match chemin.split('/').nth(1).unwrap() {
            "tasks" => (tache.to_string(), "999999"),
            "notes" => (note.to_string(), "999999"),
            "events" => (evenement.to_string(), "999999"),
            "folders" => (dossier.to_string(), "999999"),
            "files" if chemin.contains("uploads") => continue,
            "files" => (fichier.to_string(), "999999"),
            "trash" => (corbeille.to_string(), "999999"),
            "spaces" => ("clubb".to_string(), "zzzzz"),
            "appareils" => (format!("app-{chez_b_ligne}"), "app-999999"),
            // Un module n'est à personne.
            "settings" => continue,
            "revisions" if chemin.contains("/cards/{id}") => (carte.to_string(), "999999"),
            "revisions" => (paquet.to_string(), "999999"),
            "candidatures" => (candidature.to_string(), "999999"),
            "tableaux" => (tableau.to_string(), "999999"),
            "annonces" => ("77".to_string(), "999999"),
            "blocks" => (id_b1.to_string(), "999999"),
            "messaging" if chemin.contains("/messages/{id}") => (message.to_string(), "999999"),
            "messaging" => (conversation.to_string(), "999999"),
            autre => panic!("route à essayer : {autre}"),
        };
        for methode in *methodes {
            let corps = [Method::PATCH, Method::POST, Method::PUT]
                .contains(methode)
                .then(|| {
                    if messagerie {
                        // De quoi remplir chaque corps : c'est l'accès qui refuse.
                        return json!({ "title": "Pris", "text": "Pris", "key": "message-a",
                        "up_to": 1, "muted": true, "accept": true, "users": [1], "emoji": "👍" });
                    }
                    if module {
                        return json!({ "name": "Pris", "title": "Pris", "question": "Pris", "answer": "Pris",
                            "known": true, "position": "Pris" });
                    }
                    // Le nom d'un fichier, d'un dossier ou d'un espace ; le titre du reste.
                    json!({ "name": "Pris", "title": "Pris" })
                });
            let mut reponses = Vec::new();
            for valeur in [a_lui.as_str(), inconnu] {
                let chemin = remplir(&chemin.replace("{kind}", "note"), valeur);
                let (statut, recu) = app
                    .api(
                        methode.clone(),
                        &format!("/api/app/v1{chemin}"),
                        corps.clone(),
                        Some(&chez_a),
                    )
                    .await;
                assert!(statut.is_client_error(), "{methode} {chemin} : {statut}");
                assert_ne!(statut, StatusCode::METHOD_NOT_ALLOWED);
                if messagerie || module {
                    assert_eq!(statut, StatusCode::NOT_FOUND, "{methode} {chemin}");
                }
                reponses.push((statut, recu.to_string().replace(valeur, "…")));
            }
            assert_eq!(reponses[0], reponses[1], "{methode} {chemin}");
            essayees += 1;
        }
    }
    assert!(essayees >= 26, "{essayees}");
    assert_eq!(
        app.api(
            Method::GET,
            &format!("/api/app/v1/tasks/{tache}"),
            None,
            Some(&chez_b)
        )
        .await
        .1["title"],
        "Secret"
    );
}

// ---------------------------------------------------------------------
// L'éditeur
// ---------------------------------------------------------------------

/// N° 11 et l'ordre du § 3.2 : billet rejoué, d'une autre note, d'une
/// autorisation retirée ; session du site ouverte ; connexion depuis la vue.
#[tokio::test]
async fn t11_le_billet_ouvre_une_note_une_fois() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (acces, _) = connecter(&app, &mut alice).await;
    let note = note_in(&app, ALICE, "perso", "Bonjour").await;
    let autre = note_in(&app, ALICE, "perso", "Autre").await;
    app.logged_in(BOB).await;
    let de_bob = note_in(&app, BOB, "perso", "À Bob").await;
    for inconnue in [de_bob, 999_999] {
        assert_eq!(
            statut(
                &app,
                Method::POST,
                &format!("/api/app/v1/notes/{inconnue}/editeur"),
                &acces
            )
            .await,
            StatusCode::NOT_FOUND
        );
    }

    // Billet usé avec sa session : la page (un rechargement le renvoie).
    let un = billet(&app, &acces, note).await;
    let mut vue = app.client();
    let r = page_note(&mut vue, note, Some(&un)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.header("cache-control"), "no-store");
    assert!(!r.body.contains(&un));
    assert_eq!(
        page_note(&mut vue, note, Some(&un)).await.status,
        StatusCode::OK
    );
    assert_eq!(page_note(&mut vue, note, None).await.status, StatusCode::OK);
    // Sans sa session : refus, avec ou sans billet.
    for b in [Some(un.as_str()), Some("inconnu"), None] {
        let r = page_note(&mut app.client(), note, b).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    }
    // Un billet d'une autre note ne sert pas ici, et il est usé.
    let pour_autre = billet(&app, &acces, autre).await;
    let mut vue_2 = app.client();
    for page in [note, autre] {
        assert_eq!(
            page_note(&mut vue_2, page, Some(&pour_autre)).await.status,
            StatusCode::UNAUTHORIZED
        );
    }

    // Une session du site n'est ni remplacée ni complétée, et le billet reste.
    let b = billet(&app, &acces, note).await;
    assert_eq!(
        page_note(&mut alice, note, Some(&b)).await.status,
        StatusCode::FORBIDDEN
    );
    assert!(editeur_de(&app, &alice).await.is_none());
    assert_eq!(
        alice.get("/settings/compte").await.status,
        StatusCode::OK,
        "session intacte"
    );
    assert_eq!(
        page_note(&mut app.client(), note, Some(&b)).await.status,
        StatusCode::OK
    );
    // Une session qui porterait les deux ne vaut rien.
    let editeur_vu = editeur_de(&app, &vue).await.unwrap();
    ecrire_session(&app, &alice, SESSION, editeur_vu).await;
    assert_eq!(alice.get("/").await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        page_note(&mut alice, note, None).await.status,
        StatusCode::FORBIDDEN
    );

    // Un billet vivant d'un autre téléphone efface la session.
    let (deuxieme, _) = telephone(&app, ALICE).await;
    let b = billet(&app, &deuxieme, note).await;
    assert_eq!(
        page_note(&mut vue, note, Some(&b)).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert!(vue.session_cookie().is_none(), "session effacée");

    // Autorisation retirée : billet et session refusés, 401 partout.
    let mut vue = editeur(&app, &acces, note).await;
    let b = billet(&app, &acces, note).await;
    executer(&app, "DELETE FROM app_autorisations").await;
    assert_eq!(
        page_note(&mut app.client(), note, Some(&b)).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        page_note(&mut vue, note, None).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        vue.get(&format!("/notes/{note}/live")).await.status,
        StatusCode::UNAUTHORIZED
    );

    // Se connecter dans la vue retire l'éditeur de la session.
    let (acces, _) = telephone(&app, ALICE).await;
    let mut vue = editeur(&app, &acces, note).await;
    assert_eq!(
        vue.login(ALICE, PASSWORD).await.status,
        StatusCode::SEE_OTHER
    );
    assert!(editeur_de(&app, &vue).await.is_none());
}

/// N° 10 et 6 : la session de l'éditeur n'ouvre rien d'autre que sa note, sur
/// chaque route du site ; elle ne crée ni code, ni jeton, ni autorisation.
#[tokio::test]
async fn t10_la_session_de_l_editeur_n_ouvre_que_sa_note() {
    let app = TestApp::new().await;
    let (acces, _) = telephone(&app, ALICE).await;
    let note = note_in(&app, ALICE, "perso", "Bonjour").await;
    // Une session par vue web : d'une note, ou d'un tableau, et de rien d'autre.
    allumer_modules(&app, &acces).await;
    let espace = app.space_id(ALICE, "perso").await;
    let id_alice = app.user_id(ALICE).await;
    let tableau = dashu::tableaux::creer(&app.state.db, id_alice, espace, "Plan")
        .await
        .unwrap();
    let vues: [(&str, i64, &[&str]); 2] = [
        (
            "notes",
            note,
            &[
                "/app/notes/{id}",
                "/notes/{id}/live",
                "/files/{id}/raw",
                "/files/{id}/thumb",
                "/files/{id}/preview",
            ],
        ),
        (
            "tableaux",
            tableau,
            &[
                "/app/tableaux/{id}",
                "/tableaux/{id}/live",
                "/tableaux/{id}/export",
            ],
        ),
    ];
    let client = oauth::register(&app, oauth::CLAUDE_CALLBACK).await;
    let mut site = routes(include_str!("../../src/lib.rs"));
    site.push(("/oauth/authorize".into(), vec![Method::GET, Method::POST]));
    assert!(site.len() > 200, "{}", site.len());
    let avant = app.note_text(note).await;
    let essais = site
        .into_iter()
        .filter(|(chemin, _)| !chemin.contains("{*"))
        .flat_map(|route| vues.map(|vue| (route.clone(), vue)));
    for ((chemin, methodes), (genre, id, ouvertes)) in essais {
        if ouvertes.contains(&chemin.as_str()) {
            continue;
        }
        let adresse = match chemin.as_str() {
            "/oauth/authorize" => oauth::authorize_url(&client, oauth::CLAUDE_CALLBACK, DEFI),
            _ => remplir(&chemin, &id.to_string()),
        };
        for methode in methodes {
            // La même demande, sans aucune session : ce qui est public le reste.
            let mut anonyme = app.client();
            let page = anonyme.get("/login").await;
            anonyme.csrf = Some(champ(&page, "_csrf"));
            // Le jeton CSRF n'est pas dans la page : même un script qui le
            // devinerait n'ouvre rien.
            let mut vue = vue_web(&app, &acces, genre, id).await;
            vue.csrf = session_de(&app, &vue).get("csrf").await.unwrap();
            assert!(vue.csrf.is_some());
            let mut essais = Vec::new();
            for c in [&mut vue, &mut anonyme] {
                essais.push(match methode {
                    Method::GET => c.get(&adresse).await,
                    Method::DELETE => c.delete(&adresse).await,
                    Method::PUT => c.put_chunk(&id.to_string(), 0, b"mot", true).await,
                    _ => c.post(&adresse, &[]).await,
                });
            }
            let (recu, public) = (&essais[0], &essais[1]);
            assert!(
                [
                    StatusCode::UNAUTHORIZED,
                    StatusCode::FORBIDDEN,
                    StatusCode::NOT_FOUND
                ]
                .contains(&recu.status)
                    || (recu.status == public.status && recu.location() == public.location()),
                "{genre} : {methode} {adresse} : {} {}",
                recu.status,
                recu.location()
            );
        }
    }
    assert_eq!(app.note_text(note).await, avant);
    assert_eq!(nombre(&app, "SELECT count(*) FROM tableaux").await, 1);
    rien_de_cree(&app).await;
}

/// N° 10, messagerie allumée et accord donné : la session d'une note ou d'un
/// tableau n'ouvre ni les conversations, ni l'accord, ni leur canal.
#[tokio::test]
async fn t10_la_session_de_l_editeur_n_ouvre_rien_de_la_messagerie() {
    let app = TestApp::new().await.avec_messagerie().await;
    let (acces, _) = telephone(&app, ALICE).await;
    allumer_modules(&app, &acces).await;
    let note = note_in(&app, ALICE, "perso", "Bonjour").await;
    let espace = app.space_id(ALICE, "perso").await;
    let id_alice = app.user_id(ALICE).await;
    let tableau = dashu::tableaux::creer(&app.state.db, id_alice, espace, "Plan")
        .await
        .unwrap();
    let mut messagerie: Vec<_> = routes(include_str!("../../src/messagerie/mod.rs"))
        .into_iter()
        .map(|(chemin, methodes)| (format!("/messages/api{chemin}"), methodes))
        .collect();
    messagerie.extend(
        routes(include_str!("../../src/lib.rs"))
            .into_iter()
            .filter(|(chemin, _)| chemin.starts_with("/messages")),
    );
    for attendue in [
        "/messages",
        "/messages/accord",
        "/messages/retrait",
        "/messages/api/agreement",
        "/messages/api/live",
    ] {
        assert!(messagerie.iter().any(|(c, _)| c == attendue), "{attendue}");
    }
    for (genre, id) in [("notes", note), ("tableaux", tableau)] {
        let mut vue = vue_web(&app, &acces, genre, id).await;
        vue.csrf = session_de(&app, &vue).get("csrf").await.unwrap();
        assert!(vue.csrf.is_some());
        for (chemin, methodes) in &messagerie {
            for methode in methodes {
                let chemin = remplir(chemin, "1");
                let r = match *methode {
                    Method::GET => vue.get(&chemin).await,
                    _ => vue.json(methode.clone(), &chemin, &json!({})).await,
                };
                assert_eq!(
                    r.status,
                    StatusCode::NOT_FOUND,
                    "{genre} : {methode} {chemin}"
                );
            }
        }
        // La vue, elle, vit toujours.
        let page = vue.get(&format!("/app/{genre}/{id}")).await;
        assert_eq!(page.status, StatusCode::OK);
    }
    let intact = "SELECT count(*) FROM users
                   WHERE messages_accord_le = 1 AND messages_retrait_le IS NULL";
    let comptes = nombre(&app, "SELECT count(*) FROM users").await;
    assert_eq!(nombre(&app, intact).await, comptes);
}

/// N° 16 : une autre note, en direct ou en envoi, et les fichiers d'un autre
/// espace.
#[tokio::test]
async fn t16_l_editeur_reste_dans_sa_note_et_son_espace() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (acces, _) = connecter(&app, &mut alice).await;
    let note = note_in(&app, ALICE, "perso", "Bonjour").await;
    let autre = note_in(&app, ALICE, "perso", "Autre").await;
    let fichier = async |c: &mut Client, nom: &str, espace: &str| {
        let espace = app.space_id(ALICE, espace).await;
        let envoi = c.start_upload_in(nom, 4, espace).await.body;
        let r = c.put_chunk(&envoi, 0, b"\x89PNG", true).await;
        assert_eq!(r.status, StatusCode::CREATED);
        r.header("x-file-id").to_string()
    };
    let ici = fichier(&mut alice, "image.png", "perso").await;
    let ailleurs = fichier(&mut alice, "image.png", "ecole").await;
    // Du même espace que la note, mais pas des images.
    let pdf = fichier(&mut alice, "cours.pdf", "perso").await;
    let video = fichier(&mut alice, "film.mp4", "perso").await;
    let mut vue = editeur(&app, &acces, note).await;
    vue.csrf = session_de(&app, &vue).get("csrf").await.unwrap();
    assert_eq!(
        vue.get(&format!("/files/{ici}/raw")).await.status,
        StatusCode::OK
    );
    for refusee in [
        format!("/files/{ailleurs}/raw"),
        format!("/files/{pdf}/raw"),
        format!("/files/{video}/raw"),
        format!("/files/{ici}"),
        format!("/files/{ici}/download"),
        format!("/notes/{note}"),
        format!("/notes/{autre}/live"),
        format!("/app/notes/{autre}"),
        "/notes/modeles".to_string(),
        "/e/ecole/notes".to_string(),
    ] {
        let attendu = if refusee.starts_with("/app/") {
            StatusCode::UNAUTHORIZED
        } else {
            StatusCode::NOT_FOUND
        };
        assert_eq!(vue.get(&refusee).await.status, attendu, "{refusee}");
    }
    for cible in [note, autre] {
        let r = vue
            .post(
                &format!("/notes/{cible}"),
                &[("title", "Pris"), ("body_md", "Pris"), ("revision", "0")],
            )
            .await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
    assert_eq!(app.note_text(note).await.1, "Bonjour");
    // Ni envoi de fichier : la photo part de l'app, avec son jeton.
    let envoi = vue
        .start_upload_in("image.png", 4, app.space_id(ALICE, "perso").await)
        .await;
    assert_eq!(envoi.status, StatusCode::NOT_FOUND);
    // Le site montre toujours les deux fichiers à Alice.
    assert_eq!(
        alice.get(&format!("/files/{ailleurs}/raw")).await.status,
        StatusCode::OK
    );
    // L'iPhone n'est pas listé une seconde fois par son éditeur.
    let lignes = "SELECT count(*) FROM user_sessions";
    assert_eq!(nombre(&app, lignes).await, 1);
}

/// N° 17 : 12 heures sans activité, quel que soit le cookie.
#[tokio::test]
async fn t17_l_editeur_se_ferme_apres_douze_heures_sans_activite() {
    let app = TestApp::new().await;
    let (acces, _) = telephone(&app, ALICE).await;
    let note = note_in(&app, ALICE, "perso", "Bonjour").await;
    let vieillie = async |heures: i64| {
        let vue = editeur(&app, &acces, note).await;
        let e = editeur_de(&app, &vue).await.unwrap();
        let vu = e.vu - heures * 3600 - 60;
        ecrire_session(&app, &vue, SESSION, Editeur { vu, ..e }).await;
        vue
    };
    // Une activité à 11 h repousse la fin.
    let mut active = vieillie(11).await;
    assert_eq!(
        page_note(&mut active, note, None).await.status,
        StatusCode::OK
    );
    assert!(editeur_de(&app, &active).await.unwrap().vu >= dashu::time::now() - 60);
    let mut morte = vieillie(12).await;
    assert_eq!(
        page_note(&mut morte, note, None).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        morte.get(&format!("/notes/{note}/live")).await.status,
        StatusCode::UNAUTHORIZED
    );
    // Un billet neuf la remplace.
    let b = billet(&app, &acces, note).await;
    assert_eq!(
        page_note(&mut morte, note, Some(&b)).await.status,
        StatusCode::OK
    );
}

/// N° 12 : un numéro d'autorisation n'est jamais redonné, à ce compte ni à un
/// autre.
#[tokio::test]
async fn t12_un_telephone_retire_ne_revit_pas() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    let note = note_in(&app, ALICE, "perso", "Bonjour").await;
    for suivant in [ALICE, BOB] {
        let (acces, _) = telephone(&app, ALICE).await;
        let mut vue = editeur(&app, &acces, note).await;
        let b = billet(&app, &acces, note).await;
        let numero = "SELECT max(id) FROM app_autorisations";
        let ancien = nombre(&app, numero).await;
        executer(&app, "DELETE FROM app_autorisations").await;
        telephone(&app, suivant).await;
        assert!(nombre(&app, numero).await > ancien);
        assert_eq!(
            page_note(&mut vue, note, None).await.status,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            page_note(&mut app.client(), note, Some(&b)).await.status,
            StatusCode::UNAUTHORIZED
        );
    }
}

/// N° 18 : taper marche ; téléphone retiré, l'étape suivante est refusée, et le
/// canal qui ne fait que lire se ferme au battement (30 secondes).
#[tokio::test]
async fn t18_le_direct_suit_le_telephone() {
    let app = TestApp::new().await;
    let (acces, _) = telephone(&app, ALICE).await;
    let note = note_in(&app, ALICE, "perso", "Bonjour").await;
    let addr = app.serve().await;
    let vue = editeur(&app, &acces, note).await;
    let mut ecrit = open(addr, &vue, note, None).await.unwrap();
    assert_eq!(recv(&mut ecrit).await["type"], "init");
    let vue_2 = editeur(&app, &acces, note).await;
    let mut lit = open(addr, &vue_2, note, None).await.unwrap();
    recv(&mut lit).await;
    let etape = |n: usize| {
        json!({ "type": "steps", "version": n - 1, "steps": [step(n)], "clientID": "a",
                "doc": format!("Écrit {n}"), "title": "Projet" })
    };
    send(&mut ecrit, etape(1)).await;
    assert_eq!(recv_type(&mut ecrit, "saved").await["version"], 1);
    assert_eq!(app.note_text(note).await.1, "Écrit 1");
    assert_eq!(recv_type(&mut lit, "saved").await["version"], 1);

    executer(&app, "DELETE FROM app_autorisations").await;
    send(&mut ecrit, etape(2)).await;
    assert!(recv_type(&mut ecrit, "steps").await.is_null());
    assert_eq!(app.note_text(note).await.1, "Écrit 1");
    tokio::time::sleep(std::time::Duration::from_secs(31)).await;
    assert!(recv_type(&mut lit, "steps").await.is_null());
}

/// N° 24 : la migration n'ajoute que ses tables, et l'app est fermée à chaque
/// école.
#[tokio::test]
async fn t24_la_migration_0063_ne_touche_a_rien() {
    use sqlx::{ConnectOptions, Connection};
    use std::str::FromStr;
    let path = std::env::temp_dir().join(format!("dashu-migration-0063-{}.db", std::process::id()));
    let effacer = || {
        for suffixe in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffixe}", path.display()));
        }
    };
    effacer();
    let url = format!("sqlite://{}", path.display());
    let mut conn = sqlx::sqlite::SqliteConnectOptions::from_str(&url)
        .unwrap()
        .create_if_missing(true)
        .connect()
        .await
        .unwrap();
    let mut avant = sqlx::migrate!();
    avant.migrations = std::borrow::Cow::Owned(
        avant
            .migrations
            .iter()
            .filter(|m| m.version < 63)
            .cloned()
            .collect(),
    );
    avant.run(&mut conn).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO organisations (id, nom, created_at) VALUES (1, 'École A', 0), (2, 'École B', 0);
         INSERT INTO users (id, email, created_at, organisation_id) VALUES
           (1, 'a@example.test', 0, NULL), (2, 'b@example.test', 0, 1);",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();
    let db = dashu::db::connect(&url).await.expect("migration 0063");
    let ouvertes: Vec<i64> = sqlx::query_scalar("SELECT app_ouverte FROM organisations")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(ouvertes, [0, 0]);
    let comptes: Vec<(i64, String, Option<i64>)> =
        sqlx::query_as("SELECT id, email, organisation_id FROM users ORDER BY id")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(
        comptes,
        [
            (1, "a@example.test".to_string(), None),
            (2, "b@example.test".to_string(), Some(1))
        ]
    );
    db.close().await;
    effacer();
}

/// La console : `dashu organisation app <n°> on|off`.
#[tokio::test]
async fn la_console_ouvre_et_ferme_l_app() {
    let (app, a, _) = deux_ecoles().await;
    let numero = a.to_string();
    let ouverte = format!("SELECT app_ouverte FROM organisations WHERE id = {a}");
    let (ok, sortie, erreur) = app.run_binary(&["organisation", "app", &numero, "on"]);
    assert!(ok && sortie.contains("est ouverte"), "{sortie} {erreur}");
    assert_eq!(nombre(&app, &ouverte).await, 1);
    let (acces, _) = telephone(&app, A1).await;
    let (ok, sortie, erreur) = app.run_binary(&["organisation", "app", &numero, "off"]);
    assert!(ok && sortie.contains("est fermée"), "{sortie} {erreur}");
    assert_eq!(nombre(&app, &ouverte).await, 0);
    assert_eq!(lit(&app, &acces).await, StatusCode::UNAUTHORIZED);
    assert!(!app.run_binary(&["organisation", "app", "99", "on"]).0);
}

/// Un compte suspendu (`signalements`, `session_epoch` + 1) : son téléphone ne
/// lit plus, ne renouvelle plus, son éditeur et son direct se ferment, et la
/// page de connexion de l'app le renvoie vers `/suspendu`. Réactivé, l'ancien
/// téléphone reste mort ; un nouveau se connecte.
#[tokio::test]
async fn t25_un_telephone_suspendu_est_coupe_et_ne_revit_pas() {
    let app = TestApp::new().await;
    let (acces, renouvellement) = telephone(&app, ALICE).await;
    let note = note_in(&app, ALICE, "perso", "Bonjour").await;
    let addr = app.serve().await;
    let mut vue = editeur(&app, &acces, note).await;
    let mut direct = open(addr, &vue, note, None).await.unwrap();
    assert_eq!(recv(&mut direct).await["type"], "init");
    assert_eq!(lit(&app, &acces).await, StatusCode::OK);

    executer(
        &app,
        &format!(
            "UPDATE users SET suspended_at = 1, suspension_motif = 'essai',
                    session_epoch = session_epoch + 1 WHERE email = '{ALICE}'"
        ),
    )
    .await;
    assert_eq!(lit(&app, &acces).await, StatusCode::UNAUTHORIZED);
    refuse(renouveler(&app, &renouvellement).await);
    assert_eq!(
        page_note(&mut vue, note, None).await.status,
        StatusCode::UNAUTHORIZED
    );
    let etape = json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "a",
                        "doc": "Écrit", "title": "Projet" });
    send(&mut direct, etape).await;
    assert!(recv_type(&mut direct, "steps").await.is_null());
    assert_eq!(app.note_text(note).await.1, "Bonjour");

    // Connecté de nouveau, le compte n'a que sa raison, son export et son départ.
    let mut mac = app.logged_in(ALICE).await;
    let page = demander(&mut mac).await;
    assert_eq!(page.location(), "/suspendu", "{}", page.body);

    executer(
        &app,
        &format!(
            "UPDATE users SET suspended_at = NULL, suspension_motif = NULL
              WHERE email = '{ALICE}'"
        ),
    )
    .await;
    assert_eq!(lit(&app, &acces).await, StatusCode::UNAUTHORIZED);
    refuse(renouveler(&app, &renouvellement).await);
    assert_eq!(
        page_note(&mut vue, note, None).await.status,
        StatusCode::UNAUTHORIZED
    );
    let (neuf, _) = telephone(&app, ALICE).await;
    assert_eq!(lit(&app, &neuf).await, StatusCode::OK);
}

/// La page de connexion dit où demander une invitation, seulement sur l'instance
/// publique, et jamais à l'app iPhone (aucun lien vers le site n'y a sa place).
#[tokio::test]
async fn la_connexion_propose_une_invitation_sur_l_instance_publique_hors_de_l_app() {
    const LIEN: &str = "href=\"https://survol.dev/#invitation\"";
    let mut app = TestApp::new().await;
    let page = app.client().get("/login").await;
    assert!(!page.body.contains(LIEN), "{}", page.body);

    Arc::make_mut(&mut app.state.config).base_url = "https://app.survol.dev".into();
    app.refaire_le_routeur();
    let page = app.client().get("/login").await;
    assert!(page.body.contains(LIEN), "{}", page.body);

    let mut iphone = app.client();
    demander(&mut iphone).await;
    let page = iphone.get("/login").await;
    assert!(
        page.body.contains("ouvrir Survol sur ton iPhone"),
        "{}",
        page.body
    );
    assert!(!page.body.contains(LIEN), "{}", page.body);
}
