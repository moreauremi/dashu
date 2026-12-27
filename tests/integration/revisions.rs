//! Révisions (src/revisions) : un module que chaque compte allume lui-même
//! (Réglages › Modules), éteint au départ ; des paquets de fiches rangés dans
//! un espace (partagés avec ses membres) et une progression personnelle que
//! personne d'autre ne lit.
//!
//! Dépôt public : textes fictifs, aucun nom de client ni d'employeur.

use crate::common::{ALICE, BOB, Client, PASSWORD, TestApp, between, command_node, token};
use crate::organisations::{A1, A2, ADMIN_A, B1, deux_ecoles};
use axum::http::{Method, StatusCode};
use chrono::{Duration, NaiveDate};
use dashu::revisions::{aujourdhui, iso};
use serde_json::{Value, json};

const OWN: &str = "/settings/donnees/supprimer";

// ---------------------------------------------------------------------
// Aides
// ---------------------------------------------------------------------

fn sidebar(body: &str) -> Vec<String> {
    let nav = between(body, r#"<div id="nav-tools""#, "</ul>").expect("outils de la barre");
    nav.split(r#"data-tool=""#)
        .skip(1)
        .filter_map(|item| item.split('"').next())
        .map(str::to_string)
        .collect()
}

async fn go_words(client: &mut Client) -> Vec<String> {
    let tree = client.catalogue("/").await;
    command_node(&tree, &["go"])["children"]
        .as_array()
        .expect("/go")
        .iter()
        .filter_map(|n| n["name"].as_str().map(str::to_string))
        .collect()
}

async fn allumer(client: &mut Client) {
    let r = client
        .post("/settings/modules/revisions", &[("actif", "1")])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
}

async fn eteindre(client: &mut Client) {
    let r = client.post("/settings/modules/revisions", &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
}

async fn nombre(app: &TestApp, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn nombre_de(app: &TestApp, sql: &str, id: i64) -> i64 {
    sqlx::query_scalar(sql)
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Un paquet écrit directement en base (aucune page, module éteint ou non).
async fn paquet_sql(app: &TestApp, espace: i64, nom: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO rev_paquets (space_id, created_by, nom, created_at)
         VALUES (?, NULL, ?, 0) RETURNING id",
    )
    .bind(espace)
    .bind(nom)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

async fn carte_sql(app: &TestApp, paquet: i64, question: &str, reponse: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO rev_cartes (paquet_id, question, reponse, created_by, created_at, updated_at)
         VALUES (?, ?, ?, NULL, 0, 0) RETURNING id",
    )
    .bind(paquet)
    .bind(question)
    .bind(reponse)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

/// `n` fiches « <prefixe>1 » à « <prefixe>n », dans l'ordre, créées par
/// `auteur` (`None` : sans auteur, elles ne comptent dans la limite de personne).
async fn cartes_en_masse(app: &TestApp, paquet: i64, n: i64, prefixe: &str, auteur: Option<i64>) {
    sqlx::query(
        "WITH RECURSIVE s(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM s WHERE i < ?2)
         INSERT INTO rev_cartes (paquet_id, question, reponse, created_by, created_at, updated_at)
         SELECT ?1, ?3 || i, 'réponse ' || i, ?4, 0, 0 FROM s",
    )
    .bind(paquet)
    .bind(n)
    .bind(prefixe)
    .bind(auteur)
    .execute(&app.state.db)
    .await
    .unwrap();
}

async fn progres_sql(app: &TestApp, user: i64, carte: i64, etape: i64, echeance: &str) {
    sqlx::query(
        "INSERT INTO rev_progres
           (user_id, carte_id, etape, echeance, premiere_vue_le, derniere_reponse_a, bonnes, ratees)
         VALUES (?, ?, ?, ?, '2020-01-01', 1000, 0, 0)",
    )
    .bind(user)
    .bind(carte)
    .bind(etape)
    .bind(echeance)
    .execute(&app.state.db)
    .await
    .unwrap();
}

async fn etape_de(app: &TestApp, user: i64, carte: i64) -> i64 {
    sqlx::query_scalar("SELECT etape FROM rev_progres WHERE user_id = ? AND carte_id = ?")
        .bind(user)
        .bind(carte)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

fn il_y_a(jours: i64) -> String {
    iso(aujourdhui() - Duration::days(jours))
}

/// Crée un paquet par la page et rend son identifiant.
async fn creer_paquet(client: &mut Client, espace: i64, nom: &str) -> i64 {
    let r = client
        .post(
            "/revisions/paquets",
            &[("nom", nom), ("space_id", &espace.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    r.location()
        .rsplit('/')
        .next()
        .and_then(|id| id.parse().ok())
        .expect("identifiant du paquet")
}

async fn ajouter(client: &mut Client, paquet: i64, question: &str, reponse: &str) -> StatusCode {
    client
        .post(
            &format!("/revisions/paquets/{paquet}/cartes"),
            &[("question", question), ("reponse", reponse)],
        )
        .await
        .status
}

async fn repondre(client: &mut Client, carte: i64, sait: &str, vu: i64) -> String {
    let r = client
        .post(
            &format!("/revisions/cartes/{carte}/reponse"),
            &[("sait", sait), ("vu", &vu.to_string()), ("fait", "0")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    r.location().to_string()
}

async fn api(
    app: &TestApp,
    t: &str,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    app.api(method, &format!("/api/v1{path}"), body, Some(t))
        .await
}

fn questions(seance: &Value) -> Vec<String> {
    seance["cards"]
        .as_array()
        .expect("cartes")
        .iter()
        .map(|c| c["question"].as_str().unwrap().to_string())
        .collect()
}

// ---------------------------------------------------------------------
// 1. Module activable, éteint au départ
// ---------------------------------------------------------------------

const GET_ADRESSES: &[&str] = &[
    "/revisions",
    "/revisions/seance",
    "/revisions/paquets/1",
    "/revisions/paquets/1/importer",
    "/revisions/paquets/1/export.csv",
];
const POST_ADRESSES: &[&str] = &[
    "/revisions/paquets",
    "/revisions/paquets/1",
    "/revisions/paquets/1/deplacer",
    "/revisions/paquets/1/supprimer",
    "/revisions/paquets/1/cartes",
    "/revisions/paquets/1/importer",
    "/revisions/cartes/1",
    "/revisions/cartes/1/supprimer",
    "/revisions/cartes/1/reponse",
];

#[tokio::test]
async fn un_compte_qui_n_a_pas_active_le_module_recoit_404_partout() {
    let app = TestApp::new().await;
    let mut bob = app.logged_in(BOB).await;
    let inexistante = bob.get("/nulle-part").await;
    assert_eq!(inexistante.status, StatusCode::NOT_FOUND);

    for adresse in GET_ADRESSES {
        let r = bob.get(adresse).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{adresse}");
        assert_eq!(r.body, inexistante.body, "{adresse}");
    }
    for adresse in POST_ADRESSES {
        let r = bob
            .post(
                adresse,
                &[
                    ("nom", "x"),
                    ("question", "x"),
                    ("reponse", "x"),
                    ("texte", "a;b"),
                ],
            )
            .await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{adresse}");
        assert_eq!(r.body, inexistante.body, "{adresse}");
    }
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_paquets").await, 0);

    // Ni dans la barre, ni dans /go, ni dans les réglages des espaces ; dans
    // Réglages › Modules, l'interrupteur est décoché.
    let home = bob.get("/e/perso/").await;
    assert!(!sidebar(&home.body).contains(&"revisions".to_string()));
    assert!(!go_words(&mut bob).await.contains(&"révisions".to_string()));
    let reglages = bob.get("/settings/espaces").await;
    assert!(!reglages.body.contains("/tools/revisions"));
    let page = bob.get("/settings/modules").await;
    let form = between(
        &page.body,
        r#"action="/settings/modules/revisions""#,
        "</form>",
    )
    .unwrap();
    assert!(!form.contains("checked"), "{form}");
    assert!(form.contains("Aucune IA ne lit tes fiches"));

    // Sans session : le comportement d'une page de module ordinaire (Notes).
    let mut anonyme = app.client();
    let notes = anonyme.get("/notes").await.status;
    for adresse in GET_ADRESSES {
        assert_eq!(anonyme.get(adresse).await.status, notes, "{adresse}");
    }
}

#[tokio::test]
async fn allumer_puis_eteindre_garde_paquets_fiches_et_progression() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.get("/e/ecole/").await;

    // Activation par l'interrupteur avec le fragment htmx : la barre suit.
    alice.with_header("hx-request", "true");
    alice.with_header("x-espace", "ecole");
    let r = alice
        .post("/settings/modules/revisions", &[("actif", "1")])
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(sidebar(&r.body).contains(&"revisions".to_string()));
    assert!(
        go_words(&mut alice)
            .await
            .contains(&"révisions".to_string())
    );
    assert!(sidebar(&alice.get("/e/ecole/").await.body).contains(&"revisions".to_string()));
    let page = alice.get("/revisions").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("Crée un paquet"));
    let ecole = app.space_id(ALICE, "ecole").await;
    let paquet = creer_paquet(&mut alice, ecole, "Réseaux").await;
    assert_eq!(
        ajouter(
            &mut alice,
            paquet,
            "Qu'est-ce qu'un VLAN ?",
            "Un réseau isolé"
        )
        .await,
        StatusCode::SEE_OTHER
    );
    let carte = nombre(&app, "SELECT id FROM rev_cartes").await;
    repondre(&mut alice, carte, "1", 0).await;

    eteindre(&mut alice).await;
    assert_eq!(alice.get("/revisions").await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        alice
            .get(&format!("/revisions/paquets/{paquet}"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        ajouter(&mut alice, paquet, "autre", "autre").await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_paquets").await, 1);
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_cartes").await, 1);
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_progres").await, 1);

    // Rallumé : tout revient, intact.
    allumer(&mut alice).await;
    let page = alice.get(&format!("/revisions/paquets/{paquet}")).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("VLAN"));
    // « Ajouter une fiche » est replié, sauf juste après un ajout : on en saisit plusieurs à la suite.
    assert!(!page.body.contains("<details open>"));
    let r = alice
        .post(
            &format!("/revisions/paquets/{paquet}/cartes"),
            &[("question", "Et un trunk ?"), ("reponse", "Plusieurs VLAN")],
        )
        .await;
    assert!(
        alice
            .get(r.location())
            .await
            .body
            .contains("<details open>")
    );
    // Une ligne de réglage seulement quand le module est allumé : pas de
    // `revisions` dans les listes de modules_compte.rs.
    let user = app.user_id(ALICE).await;
    let rows = dashu::registry::granted(&app.state.db, user).await.unwrap();
    assert_eq!(rows, ["revisions"]);
    eteindre(&mut alice).await;
    assert!(
        dashu::registry::granted(&app.state.db, user)
            .await
            .unwrap()
            .is_empty()
    );
}

// ---------------------------------------------------------------------
// 3. Séance
// ---------------------------------------------------------------------

#[tokio::test]
async fn la_seance_ordonne_les_fiches_plafonne_les_nouvelles_et_range_les_ratees_en_dernier() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let t = token(&app, ALICE, "essai").await;
    let alice_id = app.user_id(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let paquet = paquet_sql(&app, ecole, "Réseaux").await;

    // B échue il y a 3 jours (étape 1), A hier (étape 2), C demain (étape 3),
    // puis 25 fiches jamais vues.
    let b = carte_sql(&app, paquet, "QB", "RB").await;
    let a = carte_sql(&app, paquet, "QA", "RA").await;
    let c = carte_sql(&app, paquet, "QC", "RC").await;
    cartes_en_masse(&app, paquet, 25, "N", None).await;
    progres_sql(&app, alice_id, b, 1, &il_y_a(3)).await;
    progres_sql(&app, alice_id, a, 2, &il_y_a(1)).await;
    progres_sql(&app, alice_id, c, 3, &iso(aujourdhui() + Duration::days(1))).await;

    let (status, s) = api(&app, &t, Method::GET, "/revisions/session", None).await;
    assert_eq!(status, StatusCode::OK, "{s}");
    assert_eq!(s["due"], 2);
    // 25 nouvelles existent, 20 au plus sont proposées.
    assert_eq!(s["new"], 20);
    let mut attendues: Vec<String> = vec!["QB".into(), "QA".into()];
    attendues.extend((1..=20).map(|i| format!("N{i}")));
    assert_eq!(questions(&s), attendues);

    // La page : la plus ancienne d'abord, la question et la réponse dans la
    // page (la carte se retourne sans aller-retour), deux gros boutons.
    let page = alice.get("/e/ecole/revisions/seance").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("QB") && page.body.contains("RB"));
    assert!(!page.body.contains("QA"));
    assert!(page.body.contains("Voir la réponse"));
    assert!(page.body.contains(r#"name="sait" value="0""#));
    assert!(page.body.contains(r#"name="sait" value="1""#));
    assert!(page.body.contains("22 à revoir"), "{}", page.body);

    // Une fiche ratée repasse après toutes les autres, nouvelles comprises.
    let suite = repondre(&mut alice, b, "0", 1000).await;
    assert!(suite.ends_with("/revisions/seance?fait=1"), "{suite}");
    let (_, s) = api(&app, &t, Method::GET, "/revisions/session", None).await;
    let mut attendues: Vec<String> = vec!["QA".into()];
    attendues.extend((1..=20).map(|i| format!("N{i}")));
    attendues.push("QB".into());
    assert_eq!(questions(&s), attendues);
    assert!(
        s["cards"].as_array().unwrap().last().unwrap()["seen_at"]
            .as_i64()
            .unwrap()
            > 1000
    );

    // La 21e nouvelle du jour n'est pas proposée, mais les échues le sont.
    for i in 1..=20 {
        let id = nombre_de(
            &app,
            "SELECT id FROM rev_cartes WHERE question = 'N' || ?",
            i,
        )
        .await;
        let (status, r) = api(
            &app,
            &t,
            Method::POST,
            &format!("/revisions/cards/{id}/answer"),
            Some(json!({ "known": true, "seen_at": 0 })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{r}");
        assert_eq!(r["recorded"], true);
    }
    let (_, s) = api(&app, &t, Method::GET, "/revisions/session", None).await;
    assert_eq!(s["new"], 0);
    assert_eq!(s["due"], 2);
    assert_eq!(questions(&s), ["QA", "QB"]);
    let page = alice.get("/e/ecole/revisions/seance").await;
    assert!(page.body.contains("QA") && !page.body.contains("N21"));
}

#[tokio::test]
async fn la_cinquante_et_unieme_fiche_propose_de_continuer() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let t = token(&app, ALICE, "essai").await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let paquet = paquet_sql(&app, ecole, "Réseaux").await;
    cartes_en_masse(&app, paquet, 60, "F", None).await;
    sqlx::query(
        "INSERT INTO rev_progres
           (user_id, carte_id, etape, echeance, premiere_vue_le, derniere_reponse_a, bonnes, ratees)
         SELECT ?, id, 1, '2020-01-01', '2020-01-01', 5, 0, 0 FROM rev_cartes",
    )
    .bind(app.user_id(ALICE).await)
    .execute(&app.state.db)
    .await
    .unwrap();

    let (_, s) = api(&app, &t, Method::GET, "/revisions/session", None).await;
    assert_eq!(s["due"], 60);
    assert_eq!(s["cards"].as_array().unwrap().len(), 50);

    let encore = alice.get("/revisions/seance?fait=49").await;
    assert!(encore.body.contains(r#"name="sait""#));
    let pause = alice.get("/revisions/seance?fait=50").await;
    assert_eq!(pause.status, StatusCode::OK);
    assert!(pause.body.contains("50 fiches revues"));
    assert!(pause.body.contains("Continuer"));
    assert!(!pause.body.contains(r#"name="sait""#));
}

#[tokio::test]
async fn sans_fiche_a_revoir_la_seance_dit_quand_reviendre() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let paquet = paquet_sql(&app, ecole, "Réseaux").await;
    let carte = carte_sql(&app, paquet, "QA", "RA").await;
    progres_sql(
        &app,
        app.user_id(ALICE).await,
        carte,
        1,
        &iso(aujourdhui() + Duration::days(1)),
    )
    .await;
    let page = alice.get("/revisions/seance").await;
    assert!(page.body.contains("Rien à revoir"));
    assert!(
        page.body.contains("Prochaine séance demain : 1 fiche."),
        "{}",
        page.body
    );
    let sans = alice.get("/revisions").await;
    assert!(sans.body.contains("Prochaine séance demain"));
}

// ---------------------------------------------------------------------
// 4. Réponse
// ---------------------------------------------------------------------

fn jour(texte: &str) -> NaiveDate {
    NaiveDate::parse_from_str(texte, "%Y-%m-%d").unwrap()
}

#[tokio::test]
async fn une_reponse_avance_la_fiche_une_seule_fois() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    allumer(&mut bob).await;
    let alice_id = app.user_id(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let paquet = paquet_sql(&app, ecole, "Réseaux").await;
    let carte = carte_sql(&app, paquet, "QA", "RA").await;

    // « Je savais » sur une fiche nouvelle : étape 1, demain.
    repondre(&mut alice, carte, "1", 0).await;
    let (etape, echeance, premiere, derniere, bonnes, ratees): (
        i64,
        String,
        String,
        i64,
        i64,
        i64,
    ) = sqlx::query_as(
        "SELECT etape, echeance, premiere_vue_le, derniere_reponse_a, bonnes, ratees
               FROM rev_progres WHERE user_id = ? AND carte_id = ?",
    )
    .bind(alice_id)
    .bind(carte)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!((etape, bonnes, ratees), (1, 1, 0));
    assert_eq!(jour(&echeance), jour(&premiere) + Duration::days(1));

    // Le même envoi une seconde fois (double appui) : rien ne bouge, et le
    // compte de la séance non plus.
    let suite = repondre(&mut alice, carte, "1", 0).await;
    assert!(suite.ends_with("fait=0"), "{suite}");
    let (etape2, bonnes2): (i64, i64) =
        sqlx::query_as("SELECT etape, bonnes FROM rev_progres WHERE user_id = ? AND carte_id = ?")
            .bind(alice_id)
            .bind(carte)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!((etape2, bonnes2), (1, 1));

    // Une vraie seconde réponse (avec le `vu` affiché) monte d'une étape : 3 jours.
    repondre(&mut alice, carte, "1", derniere).await;
    let (etape3, echeance3): (i64, String) = sqlx::query_as(
        "SELECT etape, echeance FROM rev_progres WHERE user_id = ? AND carte_id = ?",
    )
    .bind(alice_id)
    .bind(carte)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(etape3, 2);
    assert_eq!(jour(&echeance3), jour(&premiere) + Duration::days(3));

    // « À revoir » : retour à l'étape 0, due aujourd'hui.
    let derniere: i64 = sqlx::query_scalar(
        "SELECT derniere_reponse_a FROM rev_progres WHERE user_id = ? AND carte_id = ?",
    )
    .bind(alice_id)
    .bind(carte)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    repondre(&mut alice, carte, "0", derniere).await;
    let (etape4, echeance4, ratees4): (i64, String, i64) = sqlx::query_as(
        "SELECT etape, echeance, ratees FROM rev_progres WHERE user_id = ? AND carte_id = ?",
    )
    .bind(alice_id)
    .bind(carte)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!((etape4, ratees4), (0, 1));
    assert_eq!(jour(&echeance4), jour(&premiere));

    // Une réponse inconnue est refusée ; une fiche d'un espace sans accès : 404, rien d'écrit.
    let r = alice
        .post(
            &format!("/revisions/cartes/{carte}/reponse"),
            &[("sait", "peut-être"), ("vu", "0")],
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = bob
        .post(
            &format!("/revisions/cartes/{carte}/reponse"),
            &[("sait", "1"), ("vu", "0"), ("fait", "0")],
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_progres").await, 1);
}

// ---------------------------------------------------------------------
// 5. Isolation des progressions
// ---------------------------------------------------------------------

#[tokio::test]
async fn chacun_garde_sa_progression_sur_une_fiche_partagee() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    allumer(&mut bob).await;
    let (alice_id, bob_id) = (app.user_id(ALICE).await, app.user_id(BOB).await);
    let ecole = app.space_id(ALICE, "ecole").await;
    let paquet = creer_paquet(&mut alice, ecole, "Réseaux").await;
    ajouter(
        &mut alice,
        paquet,
        "Que fait le DNS ?",
        "Il traduit les noms en adresses.",
    )
    .await;
    let carte = nombre(&app, "SELECT id FROM rev_cartes").await;
    repondre(&mut alice, carte, "1", 0).await;

    // Bob rejoint l'espace après : pour lui, la fiche est nouvelle.
    app.share_space(ALICE, "ecole", BOB).await;
    let page_bob = bob.get(&format!("/revisions/paquets/{paquet}")).await;
    assert_eq!(page_bob.status, StatusCode::OK);
    assert!(page_bob.body.contains("Que fait le DNS ?"));
    assert!(page_bob.body.contains("nouvelle"));
    assert!(!page_bob.body.contains("étape 1"), "la progression d'Alice");
    let page_alice = alice.get(&format!("/revisions/paquets/{paquet}")).await;
    assert!(
        page_alice.body.contains("étape 1 · demain"),
        "{}",
        page_alice.body
    );

    // Bob rate la fiche : Alice garde son étape 1.
    repondre(&mut bob, carte, "0", 0).await;
    assert_eq!(etape_de(&app, alice_id, carte).await, 1);
    assert_eq!(etape_de(&app, bob_id, carte).await, 0);
    let page_bob = bob.get(&format!("/revisions/paquets/{paquet}")).await;
    let page_alice = alice.get(&format!("/revisions/paquets/{paquet}")).await;
    assert!(!page_bob.body.contains("étape 1") && page_bob.body.contains("à revoir"));
    assert!(page_alice.body.contains("étape 1 · demain"));
    assert!(!page_alice.body.contains("étape 0"));
}

// ---------------------------------------------------------------------
// 6. Accès croisé
// ---------------------------------------------------------------------

#[tokio::test]
async fn bob_sans_acces_a_l_espace_d_alice_recoit_404_partout() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    allumer(&mut bob).await;
    let tb = token(&app, BOB, "essai").await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let ecole_bob = app.space_id(BOB, "ecole").await;
    let pa = creer_paquet(&mut alice, ecole, "RESEAUX-SECRETS-D-ALICE").await;
    ajouter(&mut alice, pa, "QUESTION-D-ALICE", "REPONSE-D-ALICE").await;
    let ca = nombre(&app, "SELECT id FROM rev_cartes").await;
    let pb = creer_paquet(&mut bob, ecole_bob, "Maths").await;
    let inconnu = bob.get("/revisions/paquets/999999").await;
    assert_eq!(inconnu.status, StatusCode::NOT_FOUND);

    let avant = (
        nombre(&app, "SELECT count(*) FROM rev_paquets").await,
        nombre(&app, "SELECT count(*) FROM rev_cartes").await,
        nombre(&app, "SELECT count(*) FROM rev_progres").await,
    );
    for adresse in [
        format!("/revisions/paquets/{pa}"),
        format!("/revisions/paquets/{pa}/importer"),
        format!("/revisions/paquets/{pa}/export.csv"),
    ] {
        let r = bob.get(&adresse).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{adresse}");
        assert_eq!(r.body, inconnu.body, "{adresse}");
    }
    let formulaire: &[(&str, &str)] = &[
        ("nom", "Piraté"),
        ("question", "Q piratée"),
        ("reponse", "R piratée"),
        ("texte", "a;b"),
        ("space_id", &ecole_bob.to_string()),
        ("sait", "1"),
        ("vu", "0"),
        ("fait", "0"),
    ];
    for adresse in [
        format!("/revisions/paquets/{pa}"),
        format!("/revisions/paquets/{pa}/deplacer"),
        format!("/revisions/paquets/{pa}/supprimer"),
        format!("/revisions/paquets/{pa}/cartes"),
        format!("/revisions/paquets/{pa}/importer"),
        format!("/revisions/cartes/{ca}"),
        format!("/revisions/cartes/{ca}/supprimer"),
        format!("/revisions/cartes/{ca}/reponse"),
    ] {
        let r = bob.post(&adresse, formulaire).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{adresse}");
        assert_eq!(r.body, inconnu.body, "{adresse}");
    }
    // Des identifiants d'Alice glissés dans ses propres formulaires.
    let r = bob
        .post(
            "/revisions/paquets",
            &[("nom", "Chez Alice"), ("space_id", &ecole.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = bob
        .post(
            &format!("/revisions/paquets/{pb}/deplacer"),
            &[("space_id", &ecole.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let apres = (
        nombre(&app, "SELECT count(*) FROM rev_paquets").await,
        nombre(&app, "SELECT count(*) FROM rev_cartes").await,
        nombre(&app, "SELECT count(*) FROM rev_progres").await,
    );
    assert_eq!(avant, apres);
    assert_eq!(
        nombre_de(&app, "SELECT space_id FROM rev_paquets WHERE id = ?", pb).await,
        ecole_bob
    );
    assert_eq!(
        nombre_de(
            &app,
            "SELECT count(*) FROM rev_paquets WHERE id = ? AND nom = 'RESEAUX-SECRETS-D-ALICE'",
            pa
        )
        .await,
        1
    );

    // La séance, l'accueil et l'API de Bob ne montrent rien d'Alice.
    for adresse in [
        "/revisions",
        "/revisions/seance",
        &format!("/revisions/paquets/{pb}"),
    ] {
        let r = bob.get(adresse).await;
        assert!(
            !r.body.contains("QUESTION-D-ALICE") && !r.body.contains("RESEAUX-SECRETS-D-ALICE"),
            "{adresse}"
        );
    }
    let (_, s) = api(&app, &tb, Method::GET, "/revisions/session", None).await;
    assert_eq!(s["cards"].as_array().unwrap().len(), 0);
    let (_, l) = api(&app, &tb, Method::GET, "/revisions/decks", None).await;
    assert_eq!(l.as_array().unwrap().len(), 1);
    for (methode, chemin, corps) in [
        (Method::GET, format!("/revisions/decks/{pa}/cards"), None),
        (
            Method::PATCH,
            format!("/revisions/decks/{pa}"),
            Some(json!({"name": "x"})),
        ),
        (Method::DELETE, format!("/revisions/decks/{pa}"), None),
        (
            Method::POST,
            format!("/revisions/decks/{pa}/cards"),
            Some(json!({"question": "q", "answer": "r"})),
        ),
        (
            Method::PATCH,
            format!("/revisions/cards/{ca}"),
            Some(json!({"question": "x"})),
        ),
        (Method::DELETE, format!("/revisions/cards/{ca}"), None),
        (
            Method::POST,
            format!("/revisions/cards/{ca}/answer"),
            Some(json!({"known": true, "seen_at": 0})),
        ),
    ] {
        let (status, _) = api(&app, &tb, methode, &chemin, corps).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{chemin}");
    }

    // Membre, puis retiré : 404 de nouveau.
    app.share_space(ALICE, "ecole", BOB).await;
    assert_eq!(
        bob.get(&format!("/revisions/paquets/{pa}")).await.status,
        StatusCode::OK
    );
    sqlx::query("DELETE FROM space_members WHERE user_id = ?")
        .bind(app.user_id(BOB).await)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        bob.get(&format!("/revisions/paquets/{pa}")).await.status,
        StatusCode::NOT_FOUND
    );
}

// ---------------------------------------------------------------------
// 7. Import et export
// ---------------------------------------------------------------------

async fn fiches_du_paquet(app: &TestApp, paquet: i64) -> Vec<(String, String)> {
    sqlx::query_as("SELECT question, reponse FROM rev_cartes WHERE paquet_id = ? ORDER BY id")
        .bind(paquet)
        .fetch_all(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn l_import_lit_guillemets_tabulations_bom_et_refuse_tout_ou_rien() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let paquet = creer_paquet(&mut alice, ecole, "Réseaux").await;
    let url = format!("/revisions/paquets/{paquet}/importer");

    assert_eq!(alice.get(&url).await.status, StatusCode::OK);
    let texte = "\u{feff}Question;Réponse\r\n\"Cours 1 ; 2\";\"ligne un\nligne deux\"\r\nQu'est-ce qu'un VLAN ?\tUn réseau isolé\r\n\r\n";
    let r = alice.post(&url, &[("texte", texte)]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert_eq!(
        fiches_du_paquet(&app, paquet).await,
        [
            (
                "Cours 1 ; 2".to_string(),
                "ligne un\nligne deux".to_string()
            ),
            (
                "Qu'est-ce qu'un VLAN ?".to_string(),
                "Un réseau isolé".to_string()
            ),
        ]
    );

    // Doublons ignorés (casse et espaces) et comptés ; une nouvelle passe.
    let r = alice
        .post(
            &url,
            &[(
                "texte",
                "qu'est-ce qu'un   vlan ?;autre\nCours 1 ; 2;x\nNouvelle;Oui",
            )],
        )
        .await;
    // « Cours 1 ; 2;x » a trois champs : refus total.
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = alice
        .post(
            &url,
            &[("texte", "qu'est-ce qu'un   vlan ?;autre\nNouvelle;Oui")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(fiches_du_paquet(&app, paquet).await.len(), 3);
    let page = alice.get(&format!("/revisions/paquets/{paquet}")).await;
    assert!(
        page.body.contains("1 fiche importée (1 doublon ignoré)"),
        "{}",
        page.body
    );

    // Une ligne à un ou trois champs refuse tout et la nomme.
    let r = alice
        .post(&url, &[("texte", "a;b\nseul\nc;d\nx;y;z")])
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(
        r.body.contains("Ligne 2") && r.body.contains("Ligne 4"),
        "{}",
        r.body
    );
    assert!(r.body.contains("Import refusé"), "{}", r.body);
    // Le texte collé reste dans le formulaire.
    assert!(r.body.contains("x;y;z"));
    assert_eq!(fiches_du_paquet(&app, paquet).await.len(), 3);

    // 500 lignes passent, 501 sont refusées.
    let trop = (1..=501)
        .map(|i| format!("q{i};r{i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let r = alice.post(&url, &[("texte", &trop)]).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("500 lignes au plus"));
    assert_eq!(fiches_du_paquet(&app, paquet).await.len(), 3);
    let juste = (1..=500)
        .map(|i| format!("q{i};r{i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let r = alice.post(&url, &[("texte", &juste)]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(fiches_du_paquet(&app, paquet).await.len(), 503);
    // Plus de 200 000 caractères : refusé avant tout.
    let gros = "x".repeat(200_001);
    let r = alice.post(&url, &[("texte", &gros)]).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn l_export_se_reimporte_a_l_identique() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let source = paquet_sql(&app, ecole, "Source").await;
    for (q, r) in [
        ("=SOMME(A1)", "+33 6 12"),
        ("-1 vaut quoi ?", "@mention"),
        ("a;b \"c\"", "ligne un\nligne deux"),
        ("Qu'est-ce que le DNS ?", "Il traduit les noms."),
    ] {
        carte_sql(&app, source, q, r).await;
    }
    let export = alice
        .get(&format!("/revisions/paquets/{source}/export.csv"))
        .await;
    assert_eq!(export.status, StatusCode::OK);
    assert!(export.header("content-type").starts_with("text/csv"));
    assert!(
        export
            .header("content-disposition")
            .starts_with("attachment")
    );
    assert_eq!(export.header("cache-control"), "private, no-store");
    assert!(export.body.starts_with("\u{feff}question;réponse\r\n"));
    // Neutralisé pour le tableur.
    assert!(export.body.contains("'=SOMME(A1)"));

    let copie = creer_paquet(&mut alice, ecole, "Copie").await;
    let r = alice
        .post(
            &format!("/revisions/paquets/{copie}/importer"),
            &[("texte", &export.body)],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert_eq!(
        fiches_du_paquet(&app, copie).await,
        fiches_du_paquet(&app, source).await
    );
}

// ---------------------------------------------------------------------
// 9. Déplacer un paquet
// ---------------------------------------------------------------------

#[tokio::test]
async fn deplacer_un_paquet_le_partage_ou_cesse_de_le_partager() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    allumer(&mut bob).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let entreprise = app.space_id(ALICE, "entreprise").await;
    let bob_perso = app.space_id(BOB, "perso").await;
    app.share_space(ALICE, "ecole", BOB).await;
    let paquet = creer_paquet(&mut alice, ecole, "Réseaux").await;
    ajouter(&mut alice, paquet, "QA", "RA").await;
    let carte = nombre(&app, "SELECT id FROM rev_cartes").await;
    repondre(&mut bob, carte, "1", 0).await;
    assert_eq!(
        bob.get(&format!("/revisions/paquets/{paquet}"))
            .await
            .status,
        StatusCode::OK
    );

    // Vers un espace sans accès : 404, rien ne bouge.
    let r = alice
        .post(
            &format!("/revisions/paquets/{paquet}/deplacer"),
            &[("space_id", &bob_perso.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(
        nombre_de(
            &app,
            "SELECT space_id FROM rev_paquets WHERE id = ?",
            paquet
        )
        .await,
        ecole
    );

    // Vers Entreprise, que Bob ne lit pas : les fiches suivent, Bob ne voit plus rien.
    let r = alice
        .post(
            &format!("/revisions/paquets/{paquet}/deplacer"),
            &[("space_id", &entreprise.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert_eq!(
        nombre_de(
            &app,
            "SELECT space_id FROM rev_paquets WHERE id = ?",
            paquet
        )
        .await,
        entreprise
    );
    assert_eq!(
        nombre_de(
            &app,
            "SELECT count(*) FROM rev_cartes WHERE paquet_id = ?",
            paquet
        )
        .await,
        1
    );
    assert_eq!(
        bob.get(&format!("/revisions/paquets/{paquet}"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let r = bob
        .post(
            &format!("/revisions/cartes/{carte}/reponse"),
            &[("sait", "1"), ("vu", "0")],
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(
        alice
            .get(&format!("/revisions/paquets/{paquet}"))
            .await
            .status,
        StatusCode::OK
    );

    // Un nom déjà pris dans l'espace d'arrivée : refusé.
    paquet_sql(&app, ecole, "RéSEAUX").await;
    let r = alice
        .post(
            &format!("/revisions/paquets/{paquet}/deplacer"),
            &[("space_id", &ecole.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("porte déjà ce nom"));
    assert_eq!(
        nombre_de(
            &app,
            "SELECT space_id FROM rev_paquets WHERE id = ?",
            paquet
        )
        .await,
        entreprise
    );
}

// ---------------------------------------------------------------------
// 10. Limites
// ---------------------------------------------------------------------

#[tokio::test]
async fn les_limites_refusent_avec_le_nom_du_champ_et_n_ecrivent_rien() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let paquet = creer_paquet(&mut alice, ecole, "Réseaux").await;
    let url = format!("/revisions/paquets/{paquet}/cartes");

    let r = alice
        .post(&url, &[("question", &"x".repeat(501)), ("reponse", "ok")])
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(
        r.body.contains("Question") && r.body.contains("500"),
        "{}",
        r.body
    );
    let r = alice
        .post(&url, &[("question", "ok"), ("reponse", &"y".repeat(2001))])
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("Réponse") && r.body.contains("2000"));
    let r = alice
        .post(&url, &[("question", "   "), ("reponse", "ok")])
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_cartes").await, 0);

    // Nom trop long, nom en double (casse ignorée).
    let r = alice
        .post(
            "/revisions/paquets",
            &[("nom", &"n".repeat(61)), ("space_id", &ecole.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("Nom du paquet") && r.body.contains("60"));
    let r = alice
        .post(
            "/revisions/paquets",
            &[("nom", "RéSEAUX"), ("space_id", &ecole.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("porte déjà ce nom"), "{}", r.body);
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_paquets").await, 1);

    // 1 000 fiches par paquet : la 1 001e est refusée.
    cartes_en_masse(&app, paquet, 1000, "P", Some(app.user_id(ALICE).await)).await;
    assert_eq!(
        ajouter(&mut alice, paquet, "de trop", "oui").await,
        StatusCode::BAD_REQUEST
    );
    let r = alice
        .post(
            &format!("/revisions/paquets/{paquet}/importer"),
            &[("texte", "de trop;oui")],
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("1000 fiches au plus par paquet"));
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_cartes").await, 1000);

    // 5 000 fiches par compte (celles qu'il a créées).
    for i in 0..4 {
        let p = paquet_sql(&app, ecole, &format!("Plein {i}")).await;
        cartes_en_masse(&app, p, 1000, "Z", Some(app.user_id(ALICE).await)).await;
    }
    let dernier = creer_paquet(&mut alice, ecole, "Dernier").await;
    assert_eq!(
        ajouter(&mut alice, dernier, "de trop", "oui").await,
        StatusCode::BAD_REQUEST
    );
    let r = alice
        .post(
            &format!("/revisions/paquets/{dernier}/cartes"),
            &[("question", "de trop"), ("reponse", "oui")],
        )
        .await;
    assert!(
        r.body.contains("5000 fiches au plus par compte"),
        "{}",
        r.body
    );

    // 50 paquets par espace : le 51e est refusé.
    let perso = app.space_id(ALICE, "perso").await;
    for i in 0..50 {
        paquet_sql(&app, perso, &format!("Matière {i}")).await;
    }
    let r = alice
        .post(
            "/revisions/paquets",
            &[("nom", "Un de trop"), ("space_id", &perso.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("50 paquets au plus"), "{}", r.body);
    assert_eq!(
        nombre_de(
            &app,
            "SELECT count(*) FROM rev_paquets WHERE space_id = ?",
            perso
        )
        .await,
        50
    );
}

// ---------------------------------------------------------------------
// 11. Suppression de compte
// ---------------------------------------------------------------------

#[tokio::test]
async fn supprimer_un_membre_garde_ses_fiches_et_efface_sa_progression() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    allumer(&mut bob).await;
    let (alice_id, bob_id) = (app.user_id(ALICE).await, app.user_id(BOB).await);
    let ecole = app.space_id(ALICE, "ecole").await;
    let paquet = creer_paquet(&mut alice, ecole, "Réseaux").await;
    app.share_space(ALICE, "ecole", BOB).await;
    for i in 1..=3 {
        assert_eq!(
            ajouter(&mut bob, paquet, &format!("Fiche de Bob {i}"), "réponse").await,
            StatusCode::SEE_OTHER
        );
    }
    ajouter(&mut alice, paquet, "Fiche d'Alice", "réponse").await;
    let cartes = nombre(&app, "SELECT count(*) FROM rev_cartes").await;
    assert_eq!(cartes, 4);
    assert_eq!(
        nombre_de(
            &app,
            "SELECT count(*) FROM rev_cartes WHERE created_by = ?",
            bob_id
        )
        .await,
        3
    );
    let une = nombre(&app, "SELECT min(id) FROM rev_cartes").await;
    repondre(&mut bob, une, "1", 0).await;
    repondre(&mut alice, une, "1", 0).await;

    let done = bob.post(OWN, &[("password", PASSWORD)]).await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);

    // Les fiches restent chez Alice, sans auteur ; la progression de Bob a disparu, pas celle d'Alice.
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_cartes").await, 4);
    assert_eq!(
        nombre(
            &app,
            "SELECT count(*) FROM rev_cartes WHERE created_by IS NULL"
        )
        .await,
        3
    );
    assert_eq!(
        nombre_de(
            &app,
            "SELECT count(*) FROM rev_progres WHERE user_id = ?",
            bob_id
        )
        .await,
        0
    );
    assert_eq!(
        nombre_de(
            &app,
            "SELECT count(*) FROM rev_progres WHERE user_id = ?",
            alice_id
        )
        .await,
        1
    );
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_paquets").await, 1);
}

#[tokio::test]
async fn supprimer_le_proprietaire_efface_paquets_fiches_et_progressions() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    allumer(&mut bob).await;
    let bob_ecole = app.space_id(BOB, "ecole").await;
    let paquet = creer_paquet(&mut bob, bob_ecole, "Maths").await;
    app.share_space(BOB, "ecole", ALICE).await;
    ajouter(&mut bob, paquet, "Q1", "R1").await;
    ajouter(&mut alice, paquet, "Q2", "R2").await;
    let une = nombre(&app, "SELECT min(id) FROM rev_cartes").await;
    repondre(&mut alice, une, "1", 0).await;
    repondre(&mut bob, une, "1", 0).await;
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_progres").await, 2);

    let done = bob.post(OWN, &[("password", PASSWORD)]).await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    for table in ["rev_paquets", "rev_cartes", "rev_progres"] {
        assert_eq!(
            nombre(&app, &format!("SELECT count(*) FROM {table}")).await,
            0,
            "{table}"
        );
    }
}

// ---------------------------------------------------------------------
// 12. Export du compte et démo
// ---------------------------------------------------------------------

#[tokio::test]
async fn l_export_du_compte_porte_revisions_csv_sans_les_fiches_des_autres() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    // Le module n'est pas allumé : la portabilité suit la donnée.
    let (alice_id, ecole) = (app.user_id(ALICE).await, app.space_id(ALICE, "ecole").await);
    let p = paquet_sql(&app, ecole, "Réseaux").await;
    let c = carte_sql(&app, p, "QUESTION-D-ALICE", "REPONSE; ALICE").await;
    carte_sql(&app, p, "=formule", "jamais répondue").await;
    progres_sql(&app, alice_id, c, 2, "2026-12-30").await;
    // Un espace de Bob qu'Alice a rejoint : ses fiches ne sont pas à elle.
    app.logged_in(BOB).await;
    let bob_ecole = app.space_id(BOB, "ecole").await;
    app.share_space(BOB, "ecole", ALICE).await;
    let pb = paquet_sql(&app, bob_ecole, "Maths").await;
    carte_sql(&app, pb, "QUESTION-DE-BOB", "x").await;

    let response = alice.get("/settings/donnees/export.zip").await;
    assert_eq!(response.status, StatusCode::OK);
    let Some(entries) = crate::export::read_zip(&response.bytes) else {
        eprintln!("python3 absent : archive non vérifiée");
        return;
    };
    let csv = String::from_utf8(entries["revisions.csv"].clone()).unwrap();
    assert!(
        csv.starts_with("\u{feff}espace;paquet;question;réponse;étape;échéance\r\n"),
        "{csv}"
    );
    assert!(
        csv.contains("QUESTION-D-ALICE;\"REPONSE; ALICE\";2;2026-12-30"),
        "{csv}"
    );
    assert!(csv.contains("'=formule;jamais répondue;;"), "{csv}");
    assert!(!csv.contains("QUESTION-DE-BOB"));
    let lisez = String::from_utf8(entries["LISEZMOI.txt"].clone()).unwrap();
    assert!(lisez.contains("revisions.csv"));

    // Sans fiche, pas de fichier.
    let mut bob = app.logged_in(BOB).await;
    sqlx::query("DELETE FROM rev_paquets WHERE space_id = ?")
        .bind(bob_ecole)
        .execute(&app.state.db)
        .await
        .unwrap();
    let r = bob.get("/settings/donnees/export.zip").await;
    if let Some(entries) = crate::export::read_zip(&r.bytes) {
        assert!(!entries.contains_key("revisions.csv"));
    }
}

#[test]
fn la_demo_statique_n_exporte_pas_les_revisions() {
    let source = include_str!("../../src/demo/export.rs");
    assert!(source.contains("\"/revisions\","));
}

// ---------------------------------------------------------------------
// API
// ---------------------------------------------------------------------

#[tokio::test]
async fn l_api_gere_paquets_fiches_et_seance() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let t = token(&app, ALICE, "app").await;

    // Sans jeton : 401. Espace inconnu : 400.
    let (status, _) = app
        .api(Method::GET, "/api/v1/revisions/decks", None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, e) = api(
        &app,
        &t,
        Method::POST,
        "/revisions/decks",
        Some(json!({"space": "nulle", "name": "x"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{e}");

    let (status, p) = api(
        &app,
        &t,
        Method::POST,
        "/revisions/decks",
        Some(json!({"space": "ecole", "name": "Réseaux"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{p}");
    assert_eq!(
        (p["name"].as_str(), p["space"].as_str(), p["cards"].as_i64()),
        (Some("Réseaux"), Some("ecole"), Some(0))
    );
    let id = p["id"].as_i64().unwrap();
    let (status, e) = api(
        &app,
        &t,
        Method::POST,
        "/revisions/decks",
        Some(json!({"space": "ecole", "name": "réseaux"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{e}");

    let (status, c) = api(
        &app,
        &t,
        Method::POST,
        &format!("/revisions/decks/{id}/cards"),
        Some(json!({"question": "Que fait le DNS ?", "answer": "Il traduit les noms."})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{c}");
    assert_eq!(c["step"], Value::Null);
    let carte = c["id"].as_i64().unwrap();
    let (status, e) = api(
        &app,
        &t,
        Method::POST,
        &format!("/revisions/decks/{id}/cards"),
        Some(json!({"question": "x".repeat(501), "answer": "r"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(e["error"].as_str().unwrap().contains("Question"), "{e}");

    let (_, l) = api(&app, &t, Method::GET, "/revisions/decks?space=ecole", None).await;
    assert_eq!(
        (
            l[0]["cards"].as_i64(),
            l[0]["new"].as_i64(),
            l[0]["due"].as_i64()
        ),
        (Some(1), Some(1), Some(0))
    );
    let (status, _) = api(
        &app,
        &t,
        Method::GET,
        "/revisions/decks?space=entreprise",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // La séance, la réponse (une seule fois), puis plus rien à revoir.
    let (_, s) = api(&app, &t, Method::GET, "/revisions/session?limit=1", None).await;
    assert_eq!(s["new"], 1);
    assert_eq!(s["cards"][0]["id"].as_i64(), Some(carte));
    assert_eq!(s["cards"][0]["seen_at"], 0);
    let corps = json!({"known": true, "seen_at": 0});
    let (_, r1) = api(
        &app,
        &t,
        Method::POST,
        &format!("/revisions/cards/{carte}/answer"),
        Some(corps.clone()),
    )
    .await;
    let (_, r2) = api(
        &app,
        &t,
        Method::POST,
        &format!("/revisions/cards/{carte}/answer"),
        Some(corps),
    )
    .await;
    assert_eq!(
        (r1["recorded"].as_bool(), r2["recorded"].as_bool()),
        (Some(true), Some(false))
    );
    let (_, s) = api(&app, &t, Method::GET, "/revisions/session", None).await;
    assert_eq!((s["due"].as_i64(), s["new"].as_i64()), (Some(0), Some(0)));
    let (_, liste) = api(
        &app,
        &t,
        Method::GET,
        &format!("/revisions/decks/{id}/cards"),
        None,
    )
    .await;
    assert_eq!(liste[0]["step"], 1);

    // Modifier, renommer, déplacer, supprimer.
    let (status, m) = api(
        &app,
        &t,
        Method::PATCH,
        &format!("/revisions/cards/{carte}"),
        Some(json!({"answer": "Noms vers adresses."})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{m}");
    assert_eq!(
        (m["question"].as_str(), m["answer"].as_str()),
        (Some("Que fait le DNS ?"), Some("Noms vers adresses."))
    );
    let (status, _) = api(
        &app,
        &t,
        Method::PATCH,
        &format!("/revisions/cards/{carte}"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, m) = api(
        &app,
        &t,
        Method::PATCH,
        &format!("/revisions/decks/{id}"),
        Some(json!({"name": "Réseaux 2", "space": "entreprise"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{m}");
    assert_eq!(
        (m["name"].as_str(), m["space"].as_str()),
        (Some("Réseaux 2"), Some("entreprise"))
    );
    let (status, _) = api(
        &app,
        &t,
        Method::DELETE,
        &format!("/revisions/cards/{carte}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = api(
        &app,
        &t,
        Method::DELETE,
        &format!("/revisions/decks/{id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_paquets").await, 0);
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_progres").await, 0);

    // Module coupé : 404 en JSON, données gardées.
    let (_, p) = api(
        &app,
        &t,
        Method::POST,
        "/revisions/decks",
        Some(json!({"space": "ecole", "name": "Garde"})),
    )
    .await;
    assert!(p["id"].is_i64());
    eteindre(&mut alice).await;
    for chemin in ["/revisions/decks", "/revisions/session"] {
        let (status, e) = api(&app, &t, Method::GET, chemin, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{chemin}");
        assert!(e["error"].is_string());
    }
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_paquets").await, 1);
}

#[tokio::test]
async fn l_api_ne_sert_pas_un_module_que_le_compte_n_a_pas_allume() {
    let app = TestApp::new().await;
    let t = token(&app, BOB, "app").await;
    let (status, e) = api(&app, &t, Method::GET, "/revisions/decks", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(e["error"].is_string());
    let (status, _) = api(
        &app,
        &t,
        Method::POST,
        "/revisions/decks",
        Some(json!({"space": "perso", "name": "x"})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_paquets").await, 0);
}

// ---------------------------------------------------------------------
// Comptes d'école
// ---------------------------------------------------------------------

#[tokio::test]
async fn un_eleve_s_en_sert_et_ni_les_autres_eleves_ni_la_direction_n_en_voient_rien() {
    let (app, _, _) = deux_ecoles().await;
    let mut a1 = app.logged_in(A1).await;
    let mut a2 = app.logged_in(A2).await;
    let mut b1 = app.logged_in(B1).await;
    let mut direction = app.logged_in(ADMIN_A).await;

    // Éteint au départ, comme pour tout compte : 404.
    assert_eq!(a1.get("/revisions").await.status, StatusCode::NOT_FOUND);

    // A1 l'allume, crée un paquet dans son espace École et s'en sert.
    allumer(&mut a1).await;
    assert_eq!(a1.get("/revisions").await.status, StatusCode::OK);
    let ecole = app.space_id(A1, "ecole").await;
    let paquet = creer_paquet(&mut a1, ecole, "Droit du travail").await;
    assert_eq!(
        ajouter(&mut a1, paquet, "QUESTION-DE-A1", "REPONSE-DE-A1").await,
        StatusCode::SEE_OTHER
    );
    let carte = nombre(&app, "SELECT id FROM rev_cartes").await;
    let seance = a1.get("/revisions/seance").await;
    assert_eq!(seance.status, StatusCode::OK);
    assert!(seance.body.contains("QUESTION-DE-A1"));
    repondre(&mut a1, carte, "1", 0).await;
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_progres").await, 1);
    let csv = a1
        .get(&format!("/revisions/paquets/{paquet}/export.csv"))
        .await;
    assert_eq!(csv.status, StatusCode::OK);
    assert!(csv.body.contains("QUESTION-DE-A1"));

    // Un autre élève de la même école, un élève d'une autre école et la
    // direction : d'abord sans le module, puis avec, 404 partout, jamais un
    // mot du contenu.
    for tour in ["sans le module", "avec le module"] {
        for (client, qui) in [
            (&mut a2, "élève de la même école"),
            (&mut b1, "élève d'une autre école"),
            (&mut direction, "direction"),
        ] {
            if tour == "avec le module" {
                allumer(client).await;
                assert_eq!(
                    client.get("/revisions").await.status,
                    StatusCode::OK,
                    "{qui}"
                );
            }
            let inconnue = client.get("/nulle-part").await;
            for adresse in [
                format!("/revisions/paquets/{paquet}"),
                format!("/revisions/paquets/{paquet}/importer"),
                format!("/revisions/paquets/{paquet}/export.csv"),
            ] {
                let r = client.get(&adresse).await;
                assert_eq!(r.status, StatusCode::NOT_FOUND, "{qui} {tour} {adresse}");
                assert_eq!(r.body, inconnue.body, "{qui} {tour} {adresse}");
            }
            for adresse in [
                format!("/revisions/paquets/{paquet}"),
                format!("/revisions/paquets/{paquet}/deplacer"),
                format!("/revisions/paquets/{paquet}/supprimer"),
                format!("/revisions/paquets/{paquet}/cartes"),
                format!("/revisions/paquets/{paquet}/importer"),
                format!("/revisions/cartes/{carte}"),
                format!("/revisions/cartes/{carte}/supprimer"),
                format!("/revisions/cartes/{carte}/reponse"),
            ] {
                let r = client
                    .post(
                        &adresse,
                        &[
                            ("nom", "Piraté"),
                            ("question", "Q piratée"),
                            ("reponse", "R piratée"),
                            ("texte", "a;b"),
                            ("space_id", &ecole.to_string()),
                            ("sait", "1"),
                            ("vu", "0"),
                            ("fait", "0"),
                        ],
                    )
                    .await;
                assert_eq!(r.status, StatusCode::NOT_FOUND, "{qui} {tour} {adresse}");
            }
            if tour == "avec le module" {
                for adresse in ["/revisions", "/revisions/seance"] {
                    let r = client.get(adresse).await;
                    assert!(
                        !r.body.contains("QUESTION-DE-A1") && !r.body.contains("Droit du travail"),
                        "{qui} {adresse}"
                    );
                }
            }
        }
    }

    // Rien n'a bougé chez A1, et rien n'a été créé ailleurs.
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_paquets").await, 1);
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_cartes").await, 1);
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_progres").await, 1);

    // La page « Gérer l'école » ne dit rien du contenu.
    let page = direction.get("/ecole").await;
    assert_eq!(page.status, StatusCode::OK);
    // (la barre latérale de la direction peut nommer le module qu'elle a allumé : on ne cherche que le contenu)
    for absent in ["QUESTION-DE-A1", "REPONSE-DE-A1", "Droit du travail"] {
        assert!(!page.body.contains(absent), "{absent} sur /ecole");
    }

    // L'invariant des écoles tient : zéro accès croisé.
    let croises = dashu::organisations::croisements(&app.state.db)
        .await
        .unwrap();
    assert!(croises.is_empty(), "accès croisés : {croises:?}");
}

// ---------------------------------------------------------------------
// Corrections de la relecture (Yasmine) : R1 gérer un paquet, R3 la limite
// ---------------------------------------------------------------------

/// Alice (propriétaire d'« École ») et Bob (membre) partagent l'espace.
/// Renvoie l'identifiant de l'espace.
async fn espace_partage(app: &TestApp, alice: &mut Client, bob: &mut Client) -> i64 {
    allumer(alice).await;
    allumer(bob).await;
    app.share_space(ALICE, "ecole", BOB).await;
    app.space_id(ALICE, "ecole").await
}

#[tokio::test]
async fn un_membre_ne_supprime_ni_ne_deplace_le_paquet_d_un_autre() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let ecole = espace_partage(&app, &mut alice, &mut bob).await;
    let entreprise = app.space_id(ALICE, "entreprise").await;
    let (alice_id, bob_id) = (app.user_id(ALICE).await, app.user_id(BOB).await);
    let pa = creer_paquet(&mut alice, ecole, "Réseaux").await;
    ajouter(&mut alice, pa, "QA", "RA").await;
    let ca = nombre(&app, "SELECT id FROM rev_cartes").await;
    repondre(&mut alice, ca, "1", 0).await;

    // Bob lit, ajoute, modifie et renomme : tout le monde le peut.
    assert_eq!(
        bob.get(&format!("/revisions/paquets/{pa}")).await.status,
        StatusCode::OK
    );
    assert_eq!(
        ajouter(&mut bob, pa, "QB", "RB").await,
        StatusCode::SEE_OTHER
    );
    let r = bob
        .post(
            &format!("/revisions/cartes/{ca}"),
            &[("question", "QA bis"), ("reponse", "RA bis")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let r = bob
        .post(&format!("/revisions/paquets/{pa}"), &[("nom", "Réseaux 2")])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);

    // Mais il ne le supprime ni ne l'emporte : 403, rien ne bouge, et les
    // boutons ne lui sont pas montrés (à Alice, oui).
    let page_bob = bob.get(&format!("/revisions/paquets/{pa}")).await;
    assert!(
        !page_bob
            .body
            .contains(&format!("/revisions/paquets/{pa}/supprimer"))
    );
    assert!(
        !page_bob
            .body
            .contains(&format!("/revisions/paquets/{pa}/deplacer"))
    );
    assert!(page_bob.body.contains("Seuls le créateur"));
    let page_alice = alice.get(&format!("/revisions/paquets/{pa}")).await;
    assert!(
        page_alice
            .body
            .contains(&format!("/revisions/paquets/{pa}/supprimer"))
    );
    assert!(
        page_alice
            .body
            .contains(&format!("/revisions/paquets/{pa}/deplacer"))
    );
    let r = bob
        .post(&format!("/revisions/paquets/{pa}/supprimer"), &[])
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = bob
        .post(
            &format!("/revisions/paquets/{pa}/deplacer"),
            &[("space_id", &app.space_id(BOB, "perso").await.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(
        nombre_de(&app, "SELECT space_id FROM rev_paquets WHERE id = ?", pa).await,
        ecole
    );
    assert_eq!(nombre(&app, "SELECT count(*) FROM rev_cartes").await, 2);
    assert_eq!(
        nombre_de(
            &app,
            "SELECT count(*) FROM rev_progres WHERE user_id = ?",
            alice_id
        )
        .await,
        1
    );

    // L'API dit la même chose, sans rien appliquer à moitié.
    let tb = token(&app, BOB, "app").await;
    let ta = token(&app, ALICE, "app").await;
    let (_, liste) = api(&app, &tb, Method::GET, "/revisions/decks", None).await;
    let du_paquet = |l: &Value| {
        l.as_array()
            .unwrap()
            .iter()
            .find(|d| d["id"].as_i64() == Some(pa))
            .map(|d| d["can_manage"].clone())
    };
    assert_eq!(du_paquet(&liste), Some(json!(false)));
    let (_, liste) = api(&app, &ta, Method::GET, "/revisions/decks", None).await;
    assert_eq!(du_paquet(&liste), Some(json!(true)));
    let (status, _) = api(
        &app,
        &tb,
        Method::PATCH,
        &format!("/revisions/decks/{pa}"),
        Some(json!({"name": "Piraté", "space": "perso"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        nombre_de(
            &app,
            "SELECT count(*) FROM rev_paquets WHERE id = ? AND nom = 'Réseaux 2'",
            pa
        )
        .await,
        1,
        "ni renommé ni déplacé à moitié"
    );
    let (status, _) = api(
        &app,
        &tb,
        Method::DELETE,
        &format!("/revisions/decks/{pa}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // Renommer seul reste permis à un membre.
    let (status, _) = api(
        &app,
        &tb,
        Method::PATCH,
        &format!("/revisions/decks/{pa}"),
        Some(json!({"name": "Réseaux 3"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Le créateur gère son propre paquet, même dans l'espace d'un autre.
    let pb = creer_paquet(&mut bob, ecole, "Maths").await;
    assert_eq!(
        nombre_de(&app, "SELECT created_by FROM rev_paquets WHERE id = ?", pb).await,
        bob_id
    );
    let r = bob
        .post(
            &format!("/revisions/paquets/{pb}/deplacer"),
            &[("space_id", &app.space_id(BOB, "perso").await.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let r = bob
        .post(
            &format!("/revisions/paquets/{pb}/deplacer"),
            &[("space_id", &ecole.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);

    // Le propriétaire de l'espace garde la main sur le paquet d'un membre :
    // il le déplace, puis, le créateur ayant quitté l'espace, le supprime.
    let r = alice
        .post(
            &format!("/revisions/paquets/{pb}/deplacer"),
            &[("space_id", &entreprise.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let r = alice
        .post(
            &format!("/revisions/paquets/{pb}/deplacer"),
            &[("space_id", &ecole.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    sqlx::query("DELETE FROM space_members WHERE user_id = ?")
        .bind(bob_id)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        bob.get(&format!("/revisions/paquets/{pb}")).await.status,
        StatusCode::NOT_FOUND
    );
    let r = bob
        .post(&format!("/revisions/paquets/{pb}/supprimer"), &[])
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = alice
        .post(&format!("/revisions/paquets/{pb}/supprimer"), &[])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert_eq!(
        nombre_de(&app, "SELECT count(*) FROM rev_paquets WHERE id = ?", pb).await,
        0
    );
}

#[tokio::test]
async fn la_limite_de_5000_fiches_ne_compte_que_les_fiches_du_compte() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let ecole = espace_partage(&app, &mut alice, &mut bob).await;
    let alice_id = app.user_id(ALICE).await;

    // Alice a créé 5 000 fiches dans l'espace partagé : elle est à sa limite.
    for i in 0..5 {
        let p = paquet_sql(&app, ecole, &format!("Plein {i}")).await;
        cartes_en_masse(&app, p, 1000, "Z", Some(alice_id)).await;
    }
    let libre = creer_paquet(&mut alice, ecole, "Libre").await;
    assert_eq!(
        ajouter(&mut alice, libre, "de trop", "oui").await,
        StatusCode::BAD_REQUEST
    );
    let r = alice
        .post(
            &format!("/revisions/paquets/{libre}/importer"),
            &[("texte", "de trop;oui")],
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(
        r.body.contains("5000 fiches au plus par compte"),
        "{}",
        r.body
    );

    // Bob lit les mêmes 5 000 fiches, mais elles ne sont pas à lui : il peut en ajouter.
    assert_eq!(
        ajouter(&mut bob, libre, "QB", "RB").await,
        StatusCode::SEE_OTHER
    );
    let r = bob
        .post(
            &format!("/revisions/paquets/{libre}/importer"),
            &[("texte", "QB2;RB2")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert_eq!(
        nombre_de(
            &app,
            "SELECT count(*) FROM rev_cartes WHERE created_by = ?",
            app.user_id(BOB).await
        )
        .await,
        2
    );
    // Alice, elle, reste à sa limite.
    assert_eq!(
        ajouter(&mut alice, libre, "encore", "oui").await,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn la_page_montre_les_paquets_de_tous_les_espaces_chacun_avec_le_sien() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    allumer(&mut bob).await;
    let perso = app.space_id(ALICE, "perso").await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let p = paquet_sql(&app, perso, "Maths-de-perso").await;
    carte_sql(&app, p, "Q1", "R1").await;
    carte_sql(&app, p, "Q2", "R2").await;
    let e = paquet_sql(&app, ecole, "Reseaux-d-ecole").await;
    carte_sql(&app, e, "Q3", "R3").await;
    // Un paquet d'un autre compte, dans un espace que celui-ci ne lit pas.
    let ecole_bob = app.space_id(BOB, "ecole").await;
    let b = paquet_sql(&app, ecole_bob, "Secret-de-bob").await;
    carte_sql(&app, b, "Q4", "R4").await;

    // Depuis École : les deux paquets d'Alice, le compte des deux espaces, et
    // la séance reprend les trois fiches.
    let page = alice.get("/e/ecole/revisions").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("Maths-de-perso") && page.body.contains("Reseaux-d-ecole"));
    assert!(!page.body.contains("Secret-de-bob"));
    assert!(page.body.contains("<b>3</b> à revoir"), "{}", page.body);
    let seance = alice.get("/e/ecole/revisions/seance").await;
    assert!(seance.body.contains("3 à revoir"), "{}", seance.body);

    // Où Révisions est masqué, les paquets ne comptent plus.
    let alice_id = app.user_id(ALICE).await;
    sqlx::query(
        "INSERT INTO space_tools (user_id, space_id, tool, shown) VALUES (?, ?, 'revisions', 0)",
    )
    .bind(alice_id)
    .bind(perso)
    .execute(&app.state.db)
    .await
    .unwrap();
    let page = alice.get("/e/ecole/revisions").await;
    assert!(!page.body.contains("Maths-de-perso") && page.body.contains("Reseaux-d-ecole"));
    assert!(page.body.contains("<b>1</b> à revoir"), "{}", page.body);

    // Et Bob ne voit toujours rien de ce qui n'est pas à lui.
    let page = bob.get("/e/ecole/revisions").await;
    assert!(page.body.contains("Secret-de-bob") && !page.body.contains("Reseaux-d-ecole"));
}
