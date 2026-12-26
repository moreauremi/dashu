//! Réglages › Modules (plan « librairie de modules », étape 3) : chaque compte
//! coupe ou active les modules `Tous` pour tous ses espaces.

use crate::common::{ALICE, BOB, TestApp, between};
use axum::http::StatusCode;

/// Identifiants des outils de la barre latérale.
fn sidebar(body: &str) -> Vec<String> {
    let nav = between(body, r#"<div id="nav-tools""#, "</ul>").expect("outils de la barre");
    nav.split(r#"data-tool=""#)
        .skip(1)
        .filter_map(|item| item.split('"').next())
        .map(str::to_string)
        .collect()
}

async fn rows(app: &TestApp, email: &str) -> Vec<String> {
    let user = app.user_id(email).await;
    dashu::registry::granted(&app.state.db, user).await.unwrap()
}

#[tokio::test]
async fn couper_un_module_le_retire_partout_puis_le_reactive() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    let page = alice.get("/settings/modules").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains(r#"action="/settings/modules/notes""#));
    // À l'écran : des outils, et « Convertir » pour la page de conversion.
    assert!(page.body.contains(r#"id="s-modules-compte">Outils<"#));
    assert!(page.body.contains("<span>Convertir</span>"));
    assert!(!page.body.contains(">Modules<") && !page.body.contains(">Outils</span></a>"));
    // L'accueil n'a pas d'interrupteur ; les modules réservés non accordés non plus.
    for absent in ["dashboard", "1life", "memoire"] {
        assert!(!page.body.contains(&format!("/settings/modules/{absent}")));
    }

    let off = alice.post("/settings/modules/notes", &[]).await;
    assert_eq!(off.status, StatusCode::SEE_OTHER);
    assert_eq!(rows(&app, ALICE).await, ["notes"]);

    // Plus dans la barre latérale, ni dans le choix des outils d'un espace.
    let home = alice.get("/e/ecole/").await;
    assert!(!sidebar(&home.body).contains(&"notes".to_string()));
    let spaces = alice.get("/settings/espaces").await;
    assert!(!spaces.body.contains("/tools/notes"));
    assert!(spaces.body.contains("/tools/tasks"));
    // Ses routes répondent 404, dans tous les espaces.
    assert_eq!(
        alice.get("/e/ecole/notes").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        alice.get("/e/perso/notes").await.status,
        StatusCode::NOT_FOUND
    );
    let ecole = app.space_id(ALICE, "ecole").await;
    let masquer = alice
        .post(
            &format!("/settings/spaces/{ecole}/tools/notes"),
            &[("shown", "1")],
        )
        .await;
    assert_eq!(masquer.status, StatusCode::NOT_FOUND);
    // La page des modules montre l'interrupteur décoché.
    let page = alice.get("/settings/modules").await;
    let form = between(&page.body, r#"action="/settings/modules/notes""#, "</form>").unwrap();
    assert!(!form.contains("checked"));

    // Réactivé : tout revient, et la ligne disparaît.
    alice
        .post("/settings/modules/notes", &[("actif", "1")])
        .await;
    assert!(rows(&app, ALICE).await.is_empty());
    assert_eq!(
        alice.get("/e/ecole/notes").await.location(),
        "/e/ecole/files?type=notes"
    );
}

#[tokio::test]
async fn l_interrupteur_htmx_renvoie_la_carte_et_la_barre_laterale() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.get("/e/ecole/").await;
    alice.with_header("hx-request", "true");
    alice.with_header("x-espace", "ecole");
    let r = alice.post("/settings/modules/files", &[]).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains(r#"id="modules-compte""#));
    assert!(r.body.contains(r#"hx-swap-oob="true""#));
    assert!(!sidebar(&r.body).contains(&"files".to_string()));
}

#[tokio::test]
async fn un_compte_ne_touche_pas_aux_modules_d_un_autre() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    alice.post("/settings/modules/tasks", &[]).await;
    assert!(rows(&app, BOB).await.is_empty());
    assert_eq!(bob.get("/e/perso/tasks").await.status, StatusCode::OK);
    assert!(sidebar(&bob.get("/e/perso/").await.body).contains(&"tasks".to_string()));
    assert_eq!(
        alice.get("/e/perso/tasks").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn un_module_reserve_ne_s_accorde_pas_par_une_requete() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    for id in ["1life", "memoire", "dashboard", "inconnu"] {
        for form in [&[("actif", "1")][..], &[][..]] {
            let r = alice.post(&format!("/settings/modules/{id}"), form).await;
            assert_eq!(r.status, StatusCode::NOT_FOUND, "{id}");
        }
    }
    assert!(rows(&app, ALICE).await.is_empty());
    assert_eq!(alice.get("/1life").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn un_module_accorde_s_affiche_sans_interrupteur() {
    let app = TestApp::with_ai("http://127.0.0.1:1").await;
    dashu::registry::grant(&app.state.db, ALICE, "1life")
        .await
        .unwrap();
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/settings/modules").await;
    assert!(page.body.contains("Accordé par l'administrateur"));
    assert!(!page.body.contains("/settings/modules/1life"));
    // Toujours impossible de le retirer : la requête forgée est un 404.
    let r = alice.post("/settings/modules/1life", &[]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(rows(&app, ALICE).await, ["1life"]);
}

#[tokio::test]
async fn un_module_non_installe_n_est_pas_propose() {
    let app = TestApp::without_files().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/settings/modules").await;
    assert!(!page.body.contains("/settings/modules/files"));
    assert!(page.body.contains("/settings/modules/notes"));
    let r = alice.post("/settings/modules/files", &[]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert!(rows(&app, ALICE).await.is_empty());
}

#[tokio::test]
async fn sans_csrf_l_interrupteur_est_refuse() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let r = alice
        .post_without_csrf("/settings/modules/notes", &[])
        .await;
    assert_ne!(r.status, StatusCode::SEE_OTHER);
    assert!(rows(&app, ALICE).await.is_empty());
}

/// Lignes « Alternance » du menu : (adresse, allumée).
fn alternance(body: &str) -> Vec<(String, bool)> {
    let nav = between(body, r#"<div id="nav-tools""#, "</ul>").expect("outils de la barre");
    nav.split("<li>")
        .filter(|l| l.contains("<span>Alternance</span>"))
        .map(|l| {
            let href = between(l, r#"href=""#, "\"").unwrap().to_string();
            (href, l.contains("aria-current"))
        })
        .collect()
}

/// Un interrupteur de Réglages › Outils : `None` s'il n'est pas proposé.
async fn coche(client: &mut crate::common::Client, id: &str) -> Option<bool> {
    let page = client.get("/settings/modules").await;
    let action = format!(r#"action="/settings/modules/{id}""#);
    between(&page.body, &action, "</form>").map(|f| f.contains(" checked"))
}

const ONGLETS: &str = r#"aria-label="Alternance""#;

/// Un réglage enregistré avant la réunion (`tool_grants`) ne rouvre rien : la
/// ligne « Alternance » mène au seul outil allumé, l'autre reste en 404.
#[tokio::test]
async fn alternance_ne_rouvre_pas_un_onglet_coupe() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let user = app.user_id(ALICE).await;

    // Les deux éteints : rien dans le menu, un seul interrupteur, décoché.
    assert!(alternance(&alice.get("/e/perso/").await.body).is_empty());
    assert_eq!(coche(&mut alice, "alternance").await, Some(false));
    assert_eq!(coche(&mut alice, "journal").await, None);
    assert_eq!(coche(&mut alice, "candidatures").await, None);

    for (ouvert, ferme) in [("journal", "candidatures"), ("candidatures", "journal")] {
        sqlx::query("DELETE FROM tool_grants WHERE user_id = ?")
            .bind(user)
            .execute(&app.state.db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO tool_grants (user_id, tool, granted_at) VALUES (?, ?, 0)")
            .bind(user)
            .bind(ouvert)
            .execute(&app.state.db)
            .await
            .unwrap();
        let page = alice.get(&format!("/{ouvert}")).await;
        assert_eq!(page.status, StatusCode::OK);
        assert_eq!(alternance(&page.body), [(format!("/{ouvert}"), true)]);
        assert!(
            !page.body.contains(ONGLETS),
            "{ouvert} : seul, sans onglets"
        );
        assert!(
            !page.body.contains(&format!("href=\"/{ferme}\"")),
            "{ferme}"
        );
        assert_eq!(
            alice.get(&format!("/{ferme}")).await.status,
            StatusCode::NOT_FOUND,
            "{ferme}"
        );
        assert_eq!(coche(&mut alice, "alternance").await, Some(true));
        assert_eq!(coche(&mut alice, ouvert).await, Some(true));
        assert_eq!(coche(&mut alice, ferme).await, Some(false));
        // Aucune ligne écrite par la lecture des pages.
        assert_eq!(rows(&app, ALICE).await, [ouvert]);
    }
}

#[tokio::test]
async fn alternance_s_allume_et_s_eteint_d_un_geste() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let r = alice
        .post("/settings/modules/alternance", &[("actif", "1")])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert!(alice.follow(r).await.body.contains("Alternance activé"));

    // Une ligne, allumée sur les deux pages, et les deux onglets.
    for (ici, nom) in [("/journal", "Journal"), ("/candidatures", "Candidatures")] {
        let page = alice.get(ici).await;
        assert_eq!(alternance(&page.body), [("/journal".to_string(), true)]);
        let onglets = between(&page.body, ONGLETS, "</nav>").expect("onglets");
        assert!(onglets.contains(&format!(r#"href="{ici}" aria-current="true">{nom}<"#)));
        assert_eq!(onglets.matches("<a ").count(), 2);
        assert_eq!(onglets.matches("aria-current").count(), 1);
    }

    // Un onglet masqué dans un espace n'y est pas rouvert par l'autre.
    let perso = app.space_id(ALICE, "perso").await;
    alice
        .post(&format!("/settings/spaces/{perso}/tools/journal"), &[])
        .await;
    alice.get("/e/perso/").await;
    let page = alice.get("/candidatures").await;
    assert_eq!(
        alternance(&page.body),
        [("/candidatures".to_string(), true)]
    );
    assert!(!page.body.contains(ONGLETS));

    alice.post("/settings/modules/alternance", &[]).await;
    assert!(rows(&app, ALICE).await.is_empty());
    for adresse in ["/journal", "/candidatures"] {
        assert_eq!(alice.get(adresse).await.status, StatusCode::NOT_FOUND);
    }
}

// Tableaux d'office pour un compte d'école, dans un espace de classe seulement.

use crate::organisations::{A1, A2, A3, ADMIN_A, deux_ecoles};

fn montre_tableaux(tree: &serde_json::Value) -> bool {
    tree.to_string().contains(r#""Tableaux""#)
}

/// Les deux espaces de départ d'un compte d'école, créés à sa première connexion : Perso, puis le second.
async fn deux_espaces(app: &TestApp, email: &str) -> (String, String) {
    app.logged_in(email).await;
    let id = app.user_id(email).await;
    let slugs: Vec<String> =
        sqlx::query_scalar("SELECT slug FROM spaces WHERE user_id = ? ORDER BY position, id")
            .bind(id)
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert!(slugs.len() >= 2, "{slugs:?}");
    (slugs[0].clone(), slugs[1].clone())
}

/// Ce que voit un compte dans un espace : la barre latérale, la barre de commandes, et l'adresse (200 affiché,
/// 303 vers l'accueil si masqué, 404 si coupé).
async fn vu(client: &mut crate::common::Client, slug: &str) -> (bool, bool, u16) {
    let page = client.get(&format!("/e/{slug}/")).await;
    let barre = sidebar(&page.body).contains(&"tableaux".to_string());
    let commandes = montre_tableaux(&client.catalogue(&format!("/e/{slug}/")).await);
    let adresse = client
        .get(&format!("/e/{slug}/tableaux"))
        .await
        .status
        .as_u16();
    (barre, commandes, adresse)
}

#[tokio::test]
async fn un_compte_d_ecole_voit_tableaux_dans_un_espace_de_classe_seulement() {
    let (app, _, _) = deux_ecoles().await;
    let (perso, classe) = deux_espaces(&app, ADMIN_A).await;
    let mut prof = app.logged_in(ADMIN_A).await;
    // Sans réglage : ni dans Perso ni dans un espace qu'il est seul à voir.
    assert_eq!(vu(&mut prof, &perso).await, (false, false, 303));
    assert_eq!(vu(&mut prof, &classe).await, (false, false, 303));
    // Partagé avec un élève de l'école : une classe, pour le professeur et l'élève.
    // (l'élève se connecte d'abord : ses espaces de départ existent, le slug de la classe chez lui est libre)
    let mut eleve = app.logged_in(A1).await;
    let chez_l_eleve = app.share_space(ADMIN_A, &classe, A1).await;
    assert_eq!(vu(&mut prof, &classe).await, (true, true, 200));
    assert_eq!(vu(&mut eleve, &chez_l_eleve).await, (true, true, 200));
    assert_eq!(vu(&mut prof, &perso).await, (false, false, 303));
    // Le marqueur de coupure n'existe pas tant que personne n'a rien coupé.
    assert!(
        !rows(&app, ADMIN_A)
            .await
            .contains(&"tableaux:coupe".to_string())
    );

    // Masqué dans la classe, affiché dans Perso : le choix par espace l'emporte.
    let id_classe = app.space_id(ADMIN_A, &classe).await;
    let id_perso = app.space_id(ADMIN_A, &perso).await;
    prof.post(&format!("/settings/spaces/{id_classe}/tools/tableaux"), &[])
        .await;
    prof.post(
        &format!("/settings/spaces/{id_perso}/tools/tableaux"),
        &[("shown", "1")],
    )
    .await;
    assert!(!vu(&mut prof, &classe).await.0);
    assert!(vu(&mut prof, &perso).await.0);
    // Un autre élève de la classe, sans choix, garde le réglage d'office.
    assert!(vu(&mut eleve, &chez_l_eleve).await.0);
}

#[tokio::test]
async fn couper_tableaux_d_un_compte_d_ecole_reste_coupe_puis_se_rallume() {
    let (app, _, _) = deux_ecoles().await;
    let (_, classe) = deux_espaces(&app, ADMIN_A).await;
    app.share_space(ADMIN_A, &classe, A1).await;
    let mut prof = app.logged_in(ADMIN_A).await;
    assert!(vu(&mut prof, &classe).await.0);

    prof.post("/settings/modules/tableaux", &[]).await;
    assert_eq!(vu(&mut prof, &classe).await, (false, false, 404));
    // Rechargé (nouvelle connexion) : toujours coupé ; le marqueur ne sort d'aucune liste.
    let mut prof = app.logged_in(ADMIN_A).await;
    assert_eq!(vu(&mut prof, &classe).await, (false, false, 404));
    let id = app.user_id(ADMIN_A).await;
    let granted = dashu::registry::granted(&app.state.db, id).await.unwrap();
    assert!(granted.iter().all(|g| !g.starts_with("tableaux")));
    assert!(
        dashu::registry::cut(&app.state.db, id)
            .await
            .unwrap()
            .contains(&"tableaux")
    );
    for (_, comptes) in dashu::registry::grants(&app.state.db).await.unwrap() {
        assert!(!comptes.contains(&ADMIN_A.to_string()));
    }

    prof.post("/settings/modules/tableaux", &[("actif", "1")])
        .await;
    assert!(vu(&mut prof, &classe).await.0);
    let marqueurs: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM tool_grants WHERE tool = 'tableaux:coupe'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(marqueurs, 0);
}

#[tokio::test]
async fn tableaux_deja_allume_reste_affiche_partout_et_sans_ecole_rien_ne_change() {
    let (app, _, _) = deux_ecoles().await;
    // Allumé avant ce changement : une ligne, affiché dans Perso comme avant.
    let id = app.user_id(A2).await;
    sqlx::query("INSERT INTO tool_grants (user_id, tool, granted_at) VALUES (?, 'tableaux', 0)")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let (perso_a2, _) = deux_espaces(&app, A2).await;
    let mut a2 = app.logged_in(A2).await;
    assert!(vu(&mut a2, &perso_a2).await.0);

    // Sans école : éteint par défaut. Un compte qui quitte l'école retrouve ce
    // comportement, même avec le marqueur d'une coupure ancienne.
    let mut alice = app.logged_in(ALICE).await;
    assert_eq!(vu(&mut alice, "perso").await, (false, false, 404));
    let (perso_a3, _) = deux_espaces(&app, A3).await;
    let mut a3 = app.logged_in(A3).await;
    assert!(!vu(&mut a3, &perso_a3).await.0);
    a3.post("/settings/modules/tableaux", &[("actif", "1")])
        .await;
    a3.post("/settings/modules/tableaux", &[]).await;
    sqlx::query("UPDATE users SET organisation_id = NULL WHERE email = ?")
        .bind(A3)
        .execute(&app.state.db)
        .await
        .expect("quitter l'école");
    let mut ancien = app.logged_in(A3).await;
    assert_eq!(vu(&mut ancien, &perso_a3).await, (false, false, 404));
    assert!(
        rows(&app, A3)
            .await
            .iter()
            .all(|g| !g.starts_with("tableaux"))
    );
}
