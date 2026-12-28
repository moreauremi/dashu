//! La page `/administration` (src/administration.rs) : pour le seul
//! administrateur de l'installation, des nombres et jamais une personne.

use axum::http::StatusCode;

use crate::common::{ALICE, BOB, TestApp};
use crate::notes_direct::{open, recv};
use crate::organisations::{A1, ADMIN_A, deux_ecoles};

const PAGE: &str = "/administration";
const IPHONE: &str = "Mozilla/5.0 (iPhone; MARQUE-UA) AppleWebKit/605 Version/18 Safari/604";
const MAC: &str = "Mozilla/5.0 (Macintosh; MARQUE-UA) AppleWebKit/537 Chrome/140 Safari/537";
const LINUX: &str = "Mozilla/5.0 (X11; Linux; MARQUE-UA) Gecko/20100101 Firefox/140";
const WINDOWS: &str = "Mozilla/5.0 (Windows NT 10.0; MARQUE-UA) Chrome/140 Safari/537";

async fn executer(app: &TestApp, sql: &str) {
    sqlx::raw_sql(sql).execute(&app.state.db).await.unwrap();
}

/// Une session du compte `compte`, vue il y a `age` secondes.
async fn session(app: &TestApp, compte: i64, user_agent: &str, age: i64, fin: &str) {
    executer(
        app,
        &format!(
            "INSERT INTO sessions (id, data, expiry_date)
             VALUES ('session-perdue-' || (SELECT count(*) FROM sessions), x'00', datetime('now', '{fin}'));
             INSERT INTO user_sessions (session_id, user_id, created_at, last_seen_at, user_agent)
             VALUES ('session-perdue-' || ((SELECT count(*) FROM sessions) - 1), {compte}, 0,
                     unixepoch() - {age}, '{user_agent}')"
        ),
    )
    .await;
}

fn ligne(nom: &str, nombre: &str) -> String {
    format!("<th scope=\"row\">{nom}</th><td>{nombre}</td>")
}

/// Huit comptes, en plus d'Alice et de Bob : dix en tout.
async fn huit_comptes(app: &TestApp) {
    executer(
        app,
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 8)
         INSERT INTO users (id, email, first_name, last_name, username, created_at)
         SELECT 900000 + i, 'zebulon' || i || '@secret.test', 'Zebulon', 'Tartempion',
                'zebulon' || i, 0 FROM n",
    )
    .await;
}

fn fait(nom: &str, nombre: &str) -> String {
    format!("<dt>{nom}</dt><dd><strong>{nombre}</strong></dd>")
}

#[tokio::test]
async fn seul_l_administrateur_de_l_installation_a_la_page() {
    let (app, _, _) = deux_ecoles().await;
    for email in [BOB, ADMIN_A, A1] {
        let mut client = app.logged_in(email).await;
        let r = client.get(PAGE).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{email}");
        assert!(!client.get("/settings").await.body.contains(PAGE));
    }
    // Sans connexion : comme les autres pages d'administration.
    let mut anonyme = app.client();
    let r = anonyme.get(PAGE).await;
    let voisine = anonyme.get("/settings/instance/annonces").await;
    assert_ne!(r.status, StatusCode::OK);
    assert_eq!(r.status, voisine.status);

    let mut alice = app.logged_in(ALICE).await;
    assert_eq!(alice.get(PAGE).await.status, StatusCode::OK);
    let reglages = alice.get("/settings/instance").await.body;
    assert!(reglages.contains("href=\"/administration\""));
}

#[tokio::test]
async fn les_nombres_sont_justes_et_ne_designent_personne() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.get("/").await;
    let perso = app.space_id(ALICE, "perso").await;
    let id = app.user_id(ALICE).await;
    huit_comptes(&app).await;
    let u = |n: i64| 900_000 + n;

    // iPhone : 5 sessions de 4 comptes, maintenant.
    for n in [1, 1, 2, 3, 4] {
        session(&app, u(n), IPHONE, 60, "+1 day").await;
    }
    // Mac : 4 sessions de 3 comptes ; Linux : un seul compte.
    for n in [1, 2, 3] {
        session(&app, u(n), MAC, 20 * 86_400, "+1 day").await;
    }
    session(&app, u(2), MAC, 3 * 86_400, "+1 day").await;
    session(&app, u(5), LINUX, 20 * 86_400, "+1 day").await;
    // Finie : ne compte pas.
    session(&app, u(6), WINDOWS, 60, "-1 day").await;
    // L'app : 3 comptes il y a une demi-heure, et un code jamais échangé.
    executer(
        &app,
        "INSERT INTO app_autorisations
             (user_id, nom, cree_le, vu_le, connecte_le, session_epoch, par_microsoft)
         SELECT id, 'iPhone de Zebulon', 0, iif(id = 900005, NULL, unixepoch() - 1800), 0, 0, 0
           FROM users WHERE id BETWEEN 900005 AND 900008;
         INSERT INTO activite_jour (user_id, jour)
         SELECT id, unixepoch() / 86400 - CASE id WHEN 900006 THEN 5 WHEN 900007 THEN 20
                                                  WHEN 900008 THEN 40 ELSE 0 END
           FROM users WHERE id > 900000",
    )
    .await;
    for (lu, erreur) in [
        ("1", "NULL"),
        ("1", "NULL"),
        ("1", "'ERREUR-BRUTE'"),
        ("NULL", "NULL"),
    ] {
        executer(
            &app,
            &format!(
                "INSERT INTO calendar_sources
                     (user_id, space_id, name, ical_url, last_fetched_at, last_error, created_at)
                 VALUES ({id}, {perso}, 'AGENDA-SECRET', 'https://secret.test/a.ics', {lu}, {erreur}, 0)"
            ),
        )
        .await;
    }

    let page = alice.get(PAGE).await.body;
    for attendu in [
        // Les 5 iPhone, les 3 de l'app et la session d'Alice : 9.
        fait("Sessions actives", "environ 10"),
        fait("Comptes actifs", "8"),
        fait("Notes ouvertes en direct", "0"),
        fait("Actifs aujourd'hui", "6"),
        fait("Actifs sur 7 jours", "7"),
        fait("Actifs sur 30 jours", "8"),
        fait("Comptes au total", "10"),
        // Alice et Bob : 2.
        fait("Créés sur 7 jours", "moins de 3"),
        fait("Agendas lus", "2"),
        fait("Agendas en échec", "1"),
        ligne("Maintenant", "environ 10"),
        // Une seule session.
        ligne("Ces 7 derniers jours", "moins de 3"),
        ligne("Avant", "environ 5"),
        ligne("Mac", "environ 5"),
        ligne("iPhone", "environ 5"),
        // Linux et la session d'Alice (2 comptes), et l'app qui les rejoint.
        ligne("Autres", "environ 5"),
        ligne("Safari", "environ 5"),
    ] {
        assert!(page.contains(&attendu), "{attendu}\n{page}");
    }
    assert!(
        page.contains("Sessions sur le web\u{a0}: environ 5. Dans l'app iPhone\u{a0}: environ 5.")
    );
    // La courbe : deux jours d'un seul compte, à la même hauteur que pour deux.
    assert_eq!(page.matches("width=\"8\" height=\"4\"/>").count(), 2);
    assert_eq!(page.matches("<td>moins de 3</td>").count(), 3);
    assert!(!page.contains("<td>1</td>") && !page.contains("<td>2</td>"));
    for (nom, pourquoi) in [
        ("Linux", "un seul compte"),
        ("Windows", "session finie"),
        ("Firefox", "un seul compte"),
        ("App iPhone", "rejoint « Autres »"),
        ("Chrome", "rejoint « Autres »"),
    ] {
        assert!(
            !page.contains(&format!("<th scope=\"row\">{nom}</th>")),
            "{nom} : {pourquoi}"
        );
    }
    let page = page.to_lowercase();
    for secret in [
        "zebulon",
        "tartempion",
        "secret.test",
        "agenda-secret",
        "marque-ua",
        "mozilla",
        "session-perdue",
        "erreur-brute",
        BOB,
    ] {
        assert!(!page.contains(secret), "{secret}");
    }
    for n in 1..=8 {
        assert!(!page.contains(&u(n).to_string()), "numéro d'un compte");
    }
}

/// Neuf comptes : rien de détaillé, même caché dans le HTML. Le dixième l'ouvre.
#[tokio::test]
async fn sous_dix_comptes_seul_le_total() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    huit_comptes(&app).await;
    for n in 1..=8 {
        session(&app, 900_000 + n, MAC, 60, "+1 day").await;
    }
    let ouvert = alice.get(PAGE).await.body;
    assert!(ouvert.contains("Dernière activité") && !ouvert.contains("Le détail s'affiche"));

    executer(&app, "DELETE FROM users WHERE id = 900008").await;
    let page = alice.get(PAGE).await.body;
    let page = page.split("<div class=\"settings admin\">").nth(1).unwrap();
    let page = page.split("</main>").next().unwrap();
    assert!(page.contains(&fait("Comptes au total", "9")));
    assert!(page.contains(&fait("Agendas lus", "0")));
    assert!(page.contains("Dernier démarrage"));
    assert!(page.contains(
        "Le détail s'affiche à partir de 10 comptes hors école, pour qu'on ne reconnaisse personne."
    ));
    for detail in [
        "essions actives",
        "omptes actifs",
        "otes ouvertes",
        "Actifs",
        "Créés",
        "activité",
        "Mac",
        "Chrome",
        "environ",
        "moins de 3",
        "<rect",
        "<table",
        "<!--",
    ] {
        assert!(!page.contains(detail), "{detail}\n{page}");
    }
}

/// L'usage d'une école ne change aucun nombre de la page : il ne se retrouve
/// donc pas par soustraction. Ses comptes n'ouvrent pas non plus le détail.
#[tokio::test]
async fn l_usage_d_une_ecole_ne_change_aucun_nombre() {
    let (app, _, _) = deux_ecoles().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.get("/").await;
    huit_comptes(&app).await;
    let mut nombres = async || {
        let page = alice.get(PAGE).await.body;
        let page = page.split("<div class=\"settings admin\">").nth(1).unwrap();
        page.split("id=\"a-sante\"").next().unwrap().to_string()
    };
    let avant = nombres().await;
    assert!(avant.contains(&fait("Actifs sur 7 jours", "moins de 3")));
    assert!(avant.contains(&fait("Notes ouvertes en direct", "0")));

    // Une note ouverte en direct, des sessions, l'app et trente jours d'activité.
    let eleve = app.logged_in(A1).await;
    let espace = "(SELECT min(s.id) FROM spaces s JOIN users u ON u.id = s.user_id WHERE u.id = ";
    let a1 = app.user_id(A1).await;
    executer(
        &app,
        &format!(
            "INSERT INTO notes (id, user_id, space_id, title, body_md, encrypted, created_at, updated_at)
             VALUES (900100, {a1}, {espace}{a1}), 'Projet', 'Bonjour', 0, 0, 0);
             INSERT INTO app_autorisations
                 (user_id, nom, cree_le, vu_le, connecte_le, session_epoch, par_microsoft)
             SELECT id, 'iPhone', 0, unixepoch(), 0, 0, 0 FROM users WHERE organisation_id IS NOT NULL;
             WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < 29)
             INSERT OR IGNORE INTO activite_jour (user_id, jour)
             SELECT id, unixepoch() / 86400 - i FROM users, n WHERE organisation_id IS NOT NULL"
        ),
    )
    .await;
    for email in [ADMIN_A, A1] {
        session(&app, app.user_id(email).await, MAC, 60, "+1 day").await;
    }
    let adresse = app.serve().await;
    let mut canal = open(adresse, &eleve, 900_100, None).await.unwrap();
    recv(&mut canal).await;
    assert_eq!(app.state.live.open_rooms(), [900_100]);
    assert_eq!(nombres().await, avant);

    // Neuf comptes hors école, et ceux des écoles : pas de détail.
    executer(&app, "DELETE FROM users WHERE id = 900008").await;
    let sous_dix = nombres().await;
    assert!(sous_dix.contains("à partir de 10 comptes hors école"));
    assert!(!sous_dix.contains("Actifs"), "{sous_dix}");
}

#[tokio::test]
async fn sous_trois_comptes_connectes_aucun_detail_par_appareil() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    huit_comptes(&app).await;
    let bob = app.user_id(BOB).await;
    session(&app, bob, MAC, 60, "+1 day").await;
    let page = alice.get(PAGE).await.body;
    assert!(page.contains(&ligne("Maintenant", "moins de 3")));
    assert!(page.contains("Le détail par appareil s'affiche à partir de 3 comptes"));
    assert!(page.contains("Le partage entre le web et l'app iPhone s'affiche à partir"));
    for nom in ["Mac", "Chrome", "Autres"] {
        assert!(!page.contains(&format!("<th scope=\"row\">{nom}</th>")));
    }
}

#[tokio::test]
async fn la_confidentialite_dit_ce_que_la_page_montre() {
    let app = TestApp::new().await;
    let page = app.client().get("/confidentialite").await.body;
    assert!(!page.contains("aucune statistique de visite"));
    assert!(page.contains("aucun suivi des pages que tu ouvres"));
    assert!(page.contains("des nombres sur l'ensemble des comptes"));
    assert!(page.contains("moins de 10 comptes, je ne vois que leur nombre"));
}
