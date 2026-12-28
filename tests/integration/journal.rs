//! Journal d'alternance (SPEC, « Journal d'alternance ») : un module que
//! chaque compte allume lui-même (Réglages › Modules), éteint au départ ;
//! personnel, jamais lisible par un autre compte ; ses données restent quand
//! on l'éteint et partent avec le compte.
//!
//! Dépôt public : textes fictifs, aucun nom de client ni d'employeur.

use crate::common::{ALICE, BOB, Client, TestApp, between, command_node};
use crate::notes_telechargement::{fake_pdf, fake_worker};
use axum::http::StatusCode;

const JOUR: &str = "2026-12-15";
const TEXTE_ALICE: &str = "TEXTE-ALICE paramétré un module de facturation";

/// Les sept adresses du module, avec leurs paramètres.
const ADRESSES: &[&str] = &[
    "/journal",
    "/journal/semaine?date=2026-12-15",
    "/journal/export.md?du=2026-12-14&au=2026-12-20",
    "/journal/export.pdf?du=2026-12-14&au=2026-12-20",
    "/journal/2026-12-15",
];
const ECRITURES: &[&str] = &["/journal/2026-12-15", "/journal/2026-12-15/supprimer"];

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
        .post("/settings/modules/journal", &[("actif", "1")])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
}

async fn eteindre(client: &mut Client) {
    let r = client.post("/settings/modules/journal", &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
}

async fn ecrire(client: &mut Client, jour: &str, missions: &str) -> StatusCode {
    client
        .post(
            &format!("/journal/{jour}"),
            &[
                ("lieu", "entreprise"),
                ("missions", missions),
                ("appris", ""),
                ("difficultes", ""),
            ],
        )
        .await
        .status
}

async fn lignes(app: &TestApp, email: &str) -> i64 {
    let user = app.user_id(email).await;
    sqlx::query_scalar("SELECT count(*) FROM journal_jours WHERE user_id = ?")
        .bind(user)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn un_compte_qui_n_a_pas_active_le_module_recoit_404_partout() {
    let app = TestApp::new().await;
    app.add_user(BOB).await;
    let mut bob = app.logged_in(BOB).await;
    let inexistante = bob.get("/nulle-part").await;
    assert_eq!(inexistante.status, StatusCode::NOT_FOUND);

    // Les 7 routes du module : 404 identique à une adresse inconnue, en GET
    // comme en POST (garantit aussi que `/journal` est reconnu par
    // `module_of_path`).
    for adresse in ADRESSES {
        let r = bob.get(adresse).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{adresse}");
        assert_eq!(r.body, inexistante.body, "{adresse}");
    }
    for adresse in ECRITURES {
        let r = bob.post(adresse, &[("missions", "x")]).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{adresse}");
        assert_eq!(r.body, inexistante.body, "{adresse}");
    }
    assert_eq!(lignes(&app, BOB).await, 0);

    // Ni dans la barre, ni dans /go, ni dans les réglages des espaces ; dans
    // Réglages › Modules, l'interrupteur est décoché.
    let home = bob.get("/e/perso/").await;
    assert!(!sidebar(&home.body).contains(&"journal".to_string()));
    assert!(!go_words(&mut bob).await.contains(&"journal".to_string()));
    assert!(
        !bob.get("/settings/espaces")
            .await
            .body
            .contains("/tools/journal")
    );
    let page = bob.get("/settings/modules").await;
    let form = between(
        &page.body,
        r#"action="/settings/modules/alternance""#,
        "</form>",
    )
    .unwrap();
    assert!(!form.contains("checked"), "{form}");
    assert!(page.body.contains("Éteindre ne supprime rien"));

    // Sans session : le comportement d'une page de module ordinaire (Notes).
    let mut anonyme = app.client();
    let notes = anonyme.get("/notes").await.status;
    for adresse in ADRESSES {
        assert_eq!(anonyme.get(adresse).await.status, notes, "{adresse}");
    }
}

#[tokio::test]
async fn allumer_puis_eteindre_garde_les_donnees() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.get("/e/ecole/").await;

    // Activation par l'interrupteur, avec le fragment htmx : la barre suit.
    alice.with_header("hx-request", "true");
    alice.with_header("x-espace", "ecole");
    let r = alice
        .post("/settings/modules/journal", &[("actif", "1")])
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(r.body.contains(r#"id="modules-compte""#));
    assert!(sidebar(&r.body).contains(&"journal".to_string()));
    assert!(go_words(&mut alice).await.contains(&"journal".to_string()));
    assert!(sidebar(&alice.get("/e/ecole/").await.body).contains(&"journal".to_string()));

    let page = alice.get("/journal").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("serveur de Survol"), "bandeau");
    assert!(page.body.contains("Aucun jour noté"));
    // Première fois : l'avertissement entier, sans ligne courte.
    assert!(!page.body.contains("journal-pourquoi"));
    assert_eq!(
        ecrire(&mut alice, JOUR, TEXTE_ALICE).await,
        StatusCode::SEE_OTHER
    );
    assert_eq!(lignes(&app, ALICE).await, 1);
    // Ensuite : une ligne avec « Pourquoi ? » qui rouvre le même texte, sur les deux pages.
    for adresse in ["/journal", "/journal/semaine"] {
        let page = alice.get(adresse).await.body;
        assert!(page.contains("class=\"journal-pourquoi\""), "{adresse}");
        assert!(page.contains("<details class=\"alert alert-warn journal-bandeau\">"));
        assert!(
            page.contains("pas chez <strong>ton employeur</strong>"),
            "{adresse}"
        );
    }

    // Éteint : 404 de nouveau, la ligne reste en base.
    eteindre(&mut alice).await;
    assert_eq!(alice.get("/journal").await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        alice.get(&format!("/journal/{JOUR}")).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        ecrire(&mut alice, JOUR, "autre").await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(lignes(&app, ALICE).await, 1);

    // Rallumé : tout revient, intact.
    allumer(&mut alice).await;
    let jour = alice.get(&format!("/journal/{JOUR}")).await;
    assert_eq!(jour.status, StatusCode::OK);
    assert!(jour.body.contains("TEXTE-ALICE"));

    // Et il suit le registre : une ligne de réglage seulement quand le module est allumé.
    let user = app.user_id(ALICE).await;
    let rows = dashu::registry::granted(&app.state.db, user).await.unwrap();
    assert_eq!(rows, ["journal"]);
    eteindre(&mut alice).await;
    assert!(
        dashu::registry::granted(&app.state.db, user)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn bob_ne_voit_rien_d_alice() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    assert_eq!(
        ecrire(&mut alice, JOUR, TEXTE_ALICE).await,
        StatusCode::SEE_OTHER
    );

    // Bob n'a rien activé : 404 partout.
    for adresse in ADRESSES {
        assert_eq!(
            bob.get(adresse).await.status,
            StatusCode::NOT_FOUND,
            "{adresse}"
        );
    }

    // Bob active à son tour : un module vide, jamais un mot d'Alice.
    allumer(&mut bob).await;
    for adresse in [
        "/journal",
        "/journal/2026-12-15",
        "/journal/semaine?date=2026-12-15",
    ] {
        let r = bob.get(adresse).await;
        assert_eq!(r.status, StatusCode::OK, "{adresse}");
        assert!(!r.body.contains("TEXTE-ALICE"), "{adresse}");
    }
    let semaine = bob.get("/journal/semaine?date=2026-12-15").await;
    assert!(semaine.body.contains("0 jour rempli"), "{}", semaine.body);
    let md = bob
        .get("/journal/export.md?du=2026-12-14&au=2026-12-20")
        .await;
    assert_eq!(md.status, StatusCode::OK);
    assert!(!md.body.contains("TEXTE-ALICE") && md.body.contains("Aucun jour noté"));

    // Le PDF de Bob (faux service de conversion) ne contient pas le texte d'Alice.
    let (worker, vu) = fake_worker(app.work_dir.clone(), fake_pdf);
    let pdf = bob
        .get("/journal/export.pdf?du=2026-12-14&au=2026-12-20")
        .await;
    worker.abort();
    assert_eq!(pdf.status, StatusCode::OK, "{}", pdf.body);
    assert_eq!(pdf.bytes, b"%PDF-1.7 faux");
    assert!(
        vu.lock()
            .unwrap()
            .iter()
            .all(|(_, entree)| !entree.contains("TEXTE-ALICE"))
    );

    // Même jour chez Bob : deux lignes, chacune lisible par son seul propriétaire.
    assert_eq!(
        ecrire(&mut bob, JOUR, "TEXTE-BOB").await,
        StatusCode::SEE_OTHER
    );
    assert_eq!((lignes(&app, ALICE).await, lignes(&app, BOB).await), (1, 1));
    let chez_bob = bob.get(&format!("/journal/{JOUR}")).await.body;
    let chez_alice = alice.get(&format!("/journal/{JOUR}")).await.body;
    assert!(chez_bob.contains("TEXTE-BOB") && !chez_bob.contains("TEXTE-ALICE"));
    assert!(chez_alice.contains("TEXTE-ALICE") && !chez_alice.contains("TEXTE-BOB"));

    // Bob efface son jour : seule sa ligne part. Alice éteint : Bob n'est pas touché.
    let r = bob.post(&format!("/journal/{JOUR}/supprimer"), &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!((lignes(&app, ALICE).await, lignes(&app, BOB).await), (1, 0));
    eteindre(&mut alice).await;
    assert_eq!(bob.get("/journal").await.status, StatusCode::OK);
    assert_eq!(lignes(&app, ALICE).await, 1);
}

#[tokio::test]
async fn les_regles_de_saisie() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;

    // Les adresses fixes l'emportent sur `{jour}`.
    let semaine = alice.get("/journal/semaine").await;
    assert_eq!(semaine.status, StatusCode::OK);
    assert!(semaine.body.contains("Semaine du"));
    assert_eq!(
        alice.get("/journal/semaine?date=nimporte").await.status,
        StatusCode::NOT_FOUND
    );

    // Jour futur ou invalide : refusé.
    assert_eq!(
        ecrire(&mut alice, "2999-01-01", "x").await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        alice.get("/journal/2999-01-01").await.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        ecrire(&mut alice, "2026-2-3", "x").await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        ecrire(&mut alice, "2019-12-31", "x").await,
        StatusCode::NOT_FOUND
    );

    // Deux envois du même jour : une seule ligne, la dernière saisie.
    ecrire(&mut alice, JOUR, "première version").await;
    ecrire(&mut alice, JOUR, "seconde version").await;
    assert_eq!(lignes(&app, ALICE).await, 1);
    let page = alice.get(&format!("/journal/{JOUR}")).await.body;
    assert!(page.contains("seconde version") && !page.contains("première version"));

    // Un texte est échappé à l'affichage.
    ecrire(&mut alice, JOUR, "<script>alert(1)</script>").await;
    let page = alice.get(&format!("/journal/{JOUR}")).await.body;
    assert!(!page.contains("<script>alert(1)") && page.contains("&#60;script&#62;"));

    // 2 000 caractères passent, 2 001 sont refusés avec le nom du champ.
    let limite = "é".repeat(2000);
    assert_eq!(
        ecrire(&mut alice, "2026-12-16", &limite).await,
        StatusCode::SEE_OTHER
    );
    let long = "a".repeat(2001);
    let trop = alice
        .post(
            "/journal/2026-12-17",
            &[
                ("lieu", "autre"),
                ("missions", ""),
                ("appris", long.as_str()),
                ("difficultes", ""),
            ],
        )
        .await;
    assert_eq!(trop.status, StatusCode::BAD_REQUEST);
    assert!(trop.body.contains("Ce que j"), "{}", trop.body);
    // Lieu inconnu : refusé.
    let lieu = alice
        .post(
            "/journal/2026-12-17",
            &[("lieu", "lune"), ("missions", "x")],
        )
        .await;
    assert_eq!(lieu.status, StatusCode::BAD_REQUEST);

    // Trois champs vides : la ligne disparaît.
    assert_eq!(lignes(&app, ALICE).await, 2);
    assert_eq!(ecrire(&mut alice, JOUR, "   ").await, StatusCode::SEE_OTHER);
    assert_eq!(lignes(&app, ALICE).await, 1);

    // Période : 92 jours au plus, début avant la fin.
    for requete in [
        "du=2026-01-01&au=2026-04-03",
        "du=2026-12-20&au=2026-12-14",
        "du=hier&au=2026-12-14",
    ] {
        let r = alice.get(&format!("/journal/export.md?{requete}")).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{requete}");
    }
    let md = alice
        .get("/journal/export.md?du=2026-12-14&au=2026-12-20")
        .await;
    assert_eq!(md.status, StatusCode::OK);
    assert_eq!(md.header("content-type"), "text/markdown; charset=utf-8");
    assert!(
        md.body
            .contains("## mercredi 16 décembre 2026 (Entreprise)"),
        "{}",
        md.body
    );
    assert!(md.body.contains("Document personnel"));
}

#[tokio::test]
async fn sans_service_de_conversion_pas_de_pdf() {
    let app = TestApp::without_files().await;
    let mut alice = app.logged_in(ALICE).await;
    allumer(&mut alice).await;
    let page = alice.get("/journal/semaine?date=2026-12-15").await.body;
    assert!(page.contains("/journal/export.md") && !page.contains("export.pdf"));
    assert_eq!(
        alice
            .get("/journal/export.pdf?du=2026-12-14&au=2026-12-20")
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn l_export_du_compte_contient_le_journal_meme_eteint() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    allumer(&mut bob).await;
    ecrire(&mut alice, JOUR, "=1+1").await;
    ecrire(&mut bob, JOUR, "TEXTE-BOB").await;
    eteindre(&mut alice).await;

    let zip = alice.get("/settings/donnees/export.zip").await;
    assert_eq!(zip.status, StatusCode::OK);
    let Some(entries) = crate::export::read_zip(&zip.bytes) else {
        eprintln!("python3 absent : archive non vérifiée");
        return;
    };
    let csv = String::from_utf8(entries["journal-alternance.csv"].clone()).unwrap();
    assert!(
        csv.starts_with("\u{feff}jour;lieu;faits;appris;difficultés\r\n"),
        "{csv}"
    );
    // Une formule de tableur est neutralisée ; rien de Bob.
    assert!(csv.contains("2026-12-15;entreprise;'=1+1;;"), "{csv}");
    assert!(!csv.contains("TEXTE-BOB"));
    let lisez_moi = String::from_utf8(entries["LISEZMOI.txt"].clone()).unwrap();
    assert!(lisez_moi.contains("journal-alternance.csv"));

    // Sans ligne, pas de fichier.
    let vide = TestApp::new().await;
    let mut seule = vide.logged_in(ALICE).await;
    let zip = seule.get("/settings/donnees/export.zip").await;
    if let Some(entries) = crate::export::read_zip(&zip.bytes) {
        assert!(!entries.contains_key("journal-alternance.csv"));
    }
}

#[tokio::test]
async fn supprimer_le_compte_efface_le_journal() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    allumer(&mut alice).await;
    allumer(&mut bob).await;
    ecrire(&mut alice, JOUR, TEXTE_ALICE).await;
    ecrire(&mut bob, JOUR, "TEXTE-BOB").await;
    ecrire(&mut bob, "2026-12-16", "TEXTE-BOB 2").await;
    assert_eq!((lignes(&app, ALICE).await, lignes(&app, BOB).await), (1, 2));

    // Alice est l'administratrice (elle ne se supprime pas) : c'est Bob qui part.
    let done = bob
        .post(
            "/settings/donnees/supprimer",
            &[("password", crate::common::PASSWORD)],
        )
        .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    let comptes_de_bob: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE email = ?")
        .bind(BOB)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(comptes_de_bob, 0);
    let restant: i64 = sqlx::query_scalar("SELECT count(*) FROM journal_jours")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(restant, 1, "seule la ligne d'Alice reste");
    assert_eq!(lignes(&app, ALICE).await, 1);
}
