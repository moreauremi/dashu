//! Mémoire multi-locataire côté dashu (SPEC, « Étapes 4 à 7 », étape 5) : avec
//! `MEMOIRE_TOKEN_SERVICE`, chaque compte a l'outil Mémoire sur son propre
//! locataire ; l'administrateur garde `principal`. Le VRAI service tourne
//! (voir `memoire_bout_en_bout`), aucun faux.

use std::time::Duration;

use crate::common::*;
use crate::memoire_bout_en_bout::{Reel, demarrer};
use axum::http::StatusCode;
use serde_json::{Value, json};

pub(crate) const CAROL: &str = "carol@example.test";
/// Une note de `principal` : aucun autre compte ne doit jamais la voir.
const SECRET_DE_REMI: &str = "NOTE-PRIVEE-DE-REMI";

/// Dashu relié au vrai service, avec (ou sans) le jeton `service`. Alice
/// (administratrice) a l'outil ; Bob et Carol ne l'ont pas encore.
pub(crate) async fn dashu(reel: &Reel, service: bool) -> TestApp {
    reel.outil(
        "ecrire",
        json!({ "slug": "profil-remi", "type": "user", "description": "Qui est Rémi",
                "body": format!("# Profil\n\n{SECRET_DE_REMI}\n") }),
    )
    .await;
    let app = TestApp::with_memoire_service(
        &reel.base,
        &reel.lecture,
        service.then_some(reel.service.as_str()),
        Duration::from_secs(5),
    )
    .await;
    app.add_user(CAROL).await;
    dashu::registry::grant(&app.state.db, ALICE, "memoire")
        .await
        .unwrap();
    app
}

/// Affiche la Mémoire dans l'espace perso du compte.
pub(crate) async fn afficher(app: &TestApp, client: &mut Client, email: &str) {
    let espace = app.space_id(email, "perso").await;
    let r = client
        .post(
            &format!("/settings/spaces/{espace}/tools/memoire"),
            &[("shown", "1")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{email}");
}

/// Le compte active l'outil dans Réglages › Modules et l'affiche.
pub(crate) async fn activer(app: &TestApp, email: &str) -> Client {
    let mut client = app.logged_in(email).await;
    let r = client
        .post("/settings/modules/memoire", &[("actif", "1")])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{email} : {}", r.body);
    afficher(app, &mut client, email).await;
    client
}

pub(crate) async fn locataire_de(app: &TestApp, email: &str) -> Option<String> {
    sqlx::query_scalar(
        "SELECT locataire FROM memoire_locataires WHERE user_id = (SELECT id FROM users WHERE email = ?)",
    )
    .bind(email)
    .fetch_optional(&app.state.db)
    .await
    .unwrap()
}

/// Écrit une note chez un locataire, comme le fera le MCP de dashu : jeton
/// `service` et en-tête du locataire.
async fn ecrire_chez(reel: &Reel, locataire: &str, slug: &str, corps: &str) {
    let reponse: Value = reel
        .http
        .post(format!("{}/mcp", reel.base))
        .bearer_auth(&reel.service)
        .header("X-Memoire-Locataire", locataire)
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": "ecrire", "arguments": {
                "slug": slug, "type": "user", "description": "note du compte", "body": corps } } }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reponse["result"]["isError"], false, "{reponse}");
}

/// Attend que l'index du service ait pris la note (balayage de fond).
async fn lire(client: &mut Client, chemin: &str, attendu: &str) -> TestResponse {
    let mut page = client.get(chemin).await;
    for _ in 0..50 {
        if page.body.contains(attendu) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        page = client.get(chemin).await;
    }
    page
}

const RESERVEES: &[&str] = &[
    "/memoire/historique",
    "/memoire/runs",
    "/memoire/runs/2026-12-08/101500-explorateur",
    "/memoire/runs/2026-12-08/101500-explorateur/fichiers/001.png",
    "/memoire/quota",
];

#[tokio::test]
async fn un_compte_non_administrateur_n_a_que_son_locataire() {
    let reel = demarrer().await;
    let app = dashu(&reel, true).await;
    // L'outil est activable par tous (Réglages › Modules).
    let mut bob = app.logged_in(BOB).await;
    let modules = bob.get("/settings/modules").await;
    assert!(modules.body.contains("/settings/modules/memoire"));
    // Rien n'est créé tant que Bob n'a pas ouvert l'outil.
    assert_eq!(locataire_de(&app, BOB).await, None);
    let mut bob = activer(&app, BOB).await;
    assert_eq!(locataire_de(&app, BOB).await, None);

    // Première ouverture : un locataire est tiré, créé, enregistré.
    let page = bob.get("/memoire").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let id = locataire_de(&app, BOB).await.expect("locataire enregistré");
    assert!(
        id.len() == 16
            && id
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    assert!(!page.body.contains("profil-remi") && !page.body.contains(SECRET_DE_REMI));
    // Les onglets de l'administrateur ne sont pas proposés.
    for onglet in ["/memoire/historique", "/memoire/quota"] {
        assert!(!page.body.contains(onglet), "{onglet}");
    }
    // Rouvrir ne tire rien de nouveau.
    bob.get("/memoire").await;
    assert_eq!(locataire_de(&app, BOB).await.as_deref(), Some(id.as_str()));

    // Ses notes, et seulement elles : liste, note, graphe, zip.
    ecrire_chez(
        &reel,
        &id,
        "mes-courses",
        "# Courses\n\nDu pain, MARQUE-DE-BOB.\n",
    )
    .await;
    let liste = lire(&mut bob, "/memoire", "mes-courses").await;
    assert!(liste.body.contains("mes-courses"), "{}", liste.body);
    assert!(!liste.body.contains("profil-remi"));
    let note = bob.get("/memoire/n/mes-courses").await;
    assert!(note.body.contains("MARQUE-DE-BOB"));
    let note_de_remi = bob.get("/memoire/n/profil-remi").await;
    assert_ne!(note_de_remi.status, StatusCode::OK);
    assert!(!note_de_remi.body.contains(SECRET_DE_REMI));
    let graphe = bob.get("/memoire/graphe.json").await;
    assert!(graphe.body.contains("mes-courses") && !graphe.body.contains("profil-remi"));
    let zip = bob.get("/memoire/vault.zip").await;
    assert_eq!(zip.status, StatusCode::OK);
    let brut = String::from_utf8_lossy(&zip.bytes);
    assert!(brut.contains("mes-courses") && !brut.contains("profil-remi"));
    assert!(!brut.contains(SECRET_DE_REMI));

    // Runs, Quota, Historique : 404 pour lui.
    for chemin in RESERVEES {
        assert_eq!(
            bob.get(chemin).await.status,
            StatusCode::NOT_FOUND,
            "{chemin}"
        );
    }

    // L'administratrice garde `principal`, avec ses onglets.
    let mut alice = app.logged_in(ALICE).await;
    afficher(&app, &mut alice, ALICE).await;
    let page = alice.get("/memoire").await;
    assert!(page.body.contains("profil-remi"), "{}", page.body);
    assert!(!page.body.contains("mes-courses"));
    assert!(page.body.contains("/memoire/quota"));
    assert_eq!(alice.get("/memoire/runs").await.status, StatusCode::OK);
    assert_eq!(locataire_de(&app, ALICE).await, None);

    // La bascule de compte Claude n'existe plus (16 déc. 2026) : 404 même pour elle.
    assert!(!page.body.contains("/memoire/bascule"));
    assert_eq!(
        alice.get("/memoire/bascule?vers=compte2").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        alice
            .post("/memoire/bascule", &[("vers", "compte2")])
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn deux_comptes_deux_locataires_sans_rien_en_commun() {
    let reel = demarrer().await;
    let app = dashu(&reel, true).await;
    let mut bob = activer(&app, BOB).await;
    let mut carol = activer(&app, CAROL).await;
    bob.get("/memoire").await;
    carol.get("/memoire").await;
    let (b, c) = (
        locataire_de(&app, BOB).await.unwrap(),
        locataire_de(&app, CAROL).await.unwrap(),
    );
    assert_ne!(b, c);
    // Même slug chez les deux.
    ecrire_chez(&reel, &b, "projet", "# Projet\n\nMARQUE-DE-BOB\n").await;
    ecrire_chez(&reel, &c, "projet", "# Projet\n\nMARQUE-DE-CAROL\n").await;
    let chez_bob = lire(&mut bob, "/memoire/n/projet", "MARQUE-DE-BOB").await;
    let chez_carol = lire(&mut carol, "/memoire/n/projet", "MARQUE-DE-CAROL").await;
    assert!(chez_bob.body.contains("MARQUE-DE-BOB") && !chez_bob.body.contains("MARQUE-DE-CAROL"));
    assert!(
        chez_carol.body.contains("MARQUE-DE-CAROL") && !chez_carol.body.contains("MARQUE-DE-BOB")
    );

    // Un paramètre ou un en-tête `locataire` forgé est ignoré : le locataire
    // vient de la table.
    for chemin in [
        format!("/memoire/n/projet?locataire={c}"),
        format!("/memoire/n/projet?locataire={c}&X-Memoire-Locataire={c}"),
        format!("/memoire?locataire={c}"),
        "/memoire/graphe.json?locataire=principal".to_string(),
        "/memoire?locataire=principal".to_string(),
    ] {
        let r = bob.get(&chemin).await;
        assert_eq!(r.status, StatusCode::OK, "{chemin}");
        assert!(!r.body.contains("MARQUE-DE-CAROL"), "{chemin}");
        assert!(
            !r.body.contains(SECRET_DE_REMI) && !r.body.contains("profil-remi"),
            "{chemin}"
        );
    }
    let zip = bob.get(&format!("/memoire/vault.zip?locataire={c}")).await;
    assert!(!String::from_utf8_lossy(&zip.bytes).contains("MARQUE-DE-CAROL"));
    // Le service refuse que le jeton `service` lise `principal`, même en le demandant.
    let r = reel
        .http
        .get(format!("{}/api/notes", reel.base))
        .bearer_auth(&reel.service)
        .header("X-Memoire-Locataire", "principal")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
}

#[tokio::test]
async fn sans_jeton_service_un_compte_non_admin_n_a_pas_principal() {
    let reel = demarrer().await;
    let app = dashu(&reel, false).await;
    // Pas autorisé : 404, et pas d'interrupteur dans Réglages › Modules.
    let mut bob = app.logged_in(BOB).await;
    assert_eq!(bob.get("/memoire").await.status, StatusCode::NOT_FOUND);
    let r = bob
        .post("/settings/modules/memoire", &[("actif", "1")])
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // Autorisé par l'administrateur (dashu tools grant) : toujours 404, il ne
    // voit jamais `principal`, et aucun locataire n'est créé.
    dashu::registry::grant(&app.state.db, BOB, "memoire")
        .await
        .unwrap();
    // Ni barre latérale ni réglages : la page répondrait 404.
    let (bob_id, espace) = (app.user_id(BOB).await, app.space_id(BOB, "perso").await);
    let vu = dashu::registry::load(&app.state, bob_id, espace)
        .await
        .unwrap();
    assert!(!vu.is_shown("memoire") && vu.tools.iter().all(|(t, _)| t.id != "memoire"));
    // L'administrateur, lui, garde la mémoire (`principal`) dans la barre latérale.
    let mut alice = app.logged_in(ALICE).await;
    afficher(&app, &mut alice, ALICE).await;
    let (alice_id, espace) = (app.user_id(ALICE).await, app.space_id(ALICE, "perso").await);
    let vu = dashu::registry::load(&app.state, alice_id, espace)
        .await
        .unwrap();
    assert!(vu.is_shown("memoire"));
    let page = bob.get("/memoire").await;
    assert_eq!(page.status, StatusCode::NOT_FOUND, "{}", page.body);
    assert_eq!(locataire_de(&app, BOB).await, None);
    assert_eq!(bob.get("/memoire/runs").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn un_compte_peut_couper_l_outil() {
    let reel = demarrer().await;
    let app = dashu(&reel, true).await;
    let mut bob = activer(&app, BOB).await;
    assert_eq!(bob.get("/memoire").await.status, StatusCode::OK);
    let r = bob.post("/settings/modules/memoire", &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(bob.get("/memoire").await.status, StatusCode::NOT_FOUND);
    // Un autre compte n'est pas touché ; le locataire de Bob reste.
    assert!(locataire_de(&app, BOB).await.is_some());
}

#[tokio::test]
async fn supprimer_ma_memoire() {
    let reel = demarrer().await;
    let app = dashu(&reel, true).await;
    let mut bob = activer(&app, BOB).await;
    let page = bob.get("/memoire").await;
    assert!(page.body.contains("Supprimer ma mémoire"));
    let id = locataire_de(&app, BOB).await.unwrap();
    ecrire_chez(&reel, &id, "mes-courses", "# Courses\n\nMARQUE-DE-BOB\n").await;
    lire(&mut bob, "/memoire", "mes-courses").await;
    let dossier = reel.dir.join("comptes").join(&id);
    assert!(dossier.is_dir());

    // Sans jeton CSRF : refusé, rien n'est supprimé.
    let r = bob.post_without_csrf("/memoire/supprimer", &[]).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert!(dossier.is_dir());
    assert_eq!(locataire_de(&app, BOB).await.as_deref(), Some(id.as_str()));

    // Avec : le locataire et sa ligne disparaissent.
    let r = bob.post("/memoire/supprimer", &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert!(!dossier.exists());
    assert_eq!(locataire_de(&app, BOB).await, None);

    // La mémoire repart vide, sur un autre identifiant.
    let page = bob.get("/memoire").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.body.contains("mes-courses") && !page.body.contains("MARQUE-DE-BOB"));
    let neuf = locataire_de(&app, BOB).await.unwrap();
    assert_ne!(neuf, id);
    assert!(reel.dir.join("comptes").join(&neuf).is_dir());

    // Un compte qui n'a jamais ouvert l'outil : rien à supprimer, pas d'erreur.
    let mut carol = activer(&app, CAROL).await;
    assert_eq!(
        carol.post("/memoire/supprimer", &[]).await.status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(locataire_de(&app, CAROL).await, None);

    // L'administratrice : ni bouton, ni route ; `principal` reste.
    let mut alice = app.logged_in(ALICE).await;
    afficher(&app, &mut alice, ALICE).await;
    assert!(
        !alice
            .get("/memoire")
            .await
            .body
            .contains("Supprimer ma mémoire")
    );
    assert_eq!(
        alice.post("/memoire/supprimer", &[]).await.status,
        StatusCode::NOT_FOUND
    );
    assert!(alice.get("/memoire").await.body.contains("profil-remi"));
}

/// Suppression du compte (avis RGPD du 16 décembre 2026) : sa mémoire part
/// d'abord, dossier compris (sinon il resterait orphelin).
#[tokio::test]
async fn supprimer_son_compte_supprime_sa_memoire() {
    let reel = demarrer().await;
    let app = dashu(&reel, true).await;
    let mut bob = activer(&app, BOB).await;
    bob.get("/memoire").await;
    let id = locataire_de(&app, BOB).await.unwrap();
    let dossier = reel.dir.join("comptes").join(&id);
    assert!(dossier.is_dir());

    let r = bob
        .post("/settings/donnees/supprimer", &[("password", PASSWORD)])
        .await;
    assert_eq!(r.location(), "/login?compte=supprime", "{}", r.body);
    assert!(!dossier.exists());
    let restant: i64 = sqlx::query_scalar("SELECT count(*) FROM memoire_locataires")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(restant, 0);
}

#[tokio::test]
async fn supprimer_ma_memoire_service_injoignable_garde_tout() {
    let reel = demarrer().await;
    let app = dashu(&reel, true).await;
    let mut bob = activer(&app, BOB).await;
    bob.get("/memoire").await;
    let id = locataire_de(&app, BOB).await.unwrap();
    // Le service ne répond plus : la ligne reste, l'appel peut recommencer.
    let app_mort = TestApp::with_memoire_service(
        "http://127.0.0.1:1",
        &reel.lecture,
        Some(reel.service.as_str()),
        Duration::from_secs(1),
    )
    .await;
    let base = app_mort.state.memoire.clone().unwrap();
    app_mort.add_user(BOB).await;
    let user = sqlx::query_scalar::<_, i64>("SELECT id FROM users WHERE email = ?")
        .bind(BOB)
        .fetch_one(&app_mort.state.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO memoire_locataires (user_id, locataire, cree_le) VALUES (?, ?, 0)")
        .bind(user)
        .bind(&id)
        .execute(&app_mort.state.db)
        .await
        .unwrap();
    let r = dashu::memoire::locataire::supprimer_du_compte(&app_mort.state, &base, user).await;
    assert!(r.is_err());
    assert_eq!(
        locataire_de(&app_mort, BOB).await.as_deref(),
        Some(id.as_str())
    );
    assert!(reel.dir.join("comptes").join(&id).is_dir());
}

#[tokio::test]
async fn l_export_d_un_compte_contient_son_vault_et_rien_de_principal() {
    let reel = demarrer().await;
    let app = dashu(&reel, true).await;
    let mut bob = activer(&app, BOB).await;
    bob.get("/memoire").await;
    let id = locataire_de(&app, BOB).await.unwrap();
    ecrire_chez(&reel, &id, "mes-courses", "# Courses\n\nMARQUE-DE-BOB\n").await;
    lire(&mut bob, "/memoire", "mes-courses").await;
    let r = bob.get("/settings/donnees/export.zip").await;
    assert_eq!(r.status, StatusCode::OK);
    let brut = String::from_utf8_lossy(&r.bytes);
    assert!(brut.contains("vault/"), "pas de memoire.zip");
    assert!(brut.contains("mes-courses") && brut.contains("MARQUE-DE-BOB"));
    assert!(!brut.contains("profil-remi") && !brut.contains(SECRET_DE_REMI));

    // Un compte sans locataire : pas de memoire.zip. L'administratrice non plus.
    let mut carol = activer(&app, CAROL).await;
    let r = carol.get("/settings/donnees/export.zip").await;
    assert!(!String::from_utf8_lossy(&r.bytes).contains("vault/"));
    let mut alice = app.logged_in(ALICE).await;
    let r = alice.get("/settings/donnees/export.zip").await;
    assert!(!String::from_utf8_lossy(&r.bytes).contains("vault/"));
}
