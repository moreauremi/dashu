//! Page « Plus » du téléphone (`src/plus.rs`) : l'onglet fixe qui remplace le
//! tiroir. Ses outils sont ceux de la barre latérale (mêmes modules masqués,
//! mêmes droits, mêmes outils réservés), moins ceux de la barre du bas ;
//! l'espace actif y est nommé, la déconnexion y porte le jeton CSRF.

use crate::common::{ALICE, BOB, TestApp, between};
use axum::http::StatusCode;

/// Identifiants des outils de la barre latérale, dans l'ordre de la page.
fn sidebar(body: &str) -> Vec<String> {
    let nav = between(body, r#"<div id="nav-tools""#, "</ul>").expect("outils de la barre");
    nav.split(r#"data-tool=""#)
        .skip(1)
        .filter_map(|item| item.split('"').next())
        .map(str::to_string)
        .collect()
}

/// Identifiants des outils de la page Plus (aucune liste : aucun).
fn plus(body: &str) -> Vec<String> {
    let list = between(body, "data-plus-tools>", "</div>").unwrap_or_default();
    list.split(r#"data-tool=""#)
        .skip(1)
        .filter_map(|item| item.split('"').next())
        .map(str::to_string)
        .collect()
}

#[tokio::test]
async fn les_outils_de_plus_sont_ceux_de_la_barre_laterale() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    // Rien dans la barre du bas que la recherche : Plus montre tous les outils.
    alice.post("/settings/tabs", &[("tab_search", "on")]).await;

    let page = alice.get("/e/ecole/plus").await;
    assert_eq!(page.status, StatusCode::OK);
    let home = alice.get("/e/ecole/").await;
    assert_eq!(plus(&page.body), sidebar(&home.body));
    assert_eq!(
        plus(&page.body),
        ["dashboard", "tasks", "files", "calendar"]
    );
    // Les adresses suivent l'espace.
    assert!(
        page.body
            .contains(r#"href="/e/ecole/files" data-tool="files""#)
    );
    // « Accueil » remplace « Dashboard » dans l'interface.
    assert!(page.body.contains(">Accueil</span>"));
    assert!(!page.body.contains("Dashboard"));
    // Réglages et Aide, sous les outils.
    assert!(page.body.contains(r#"href="/settings""#));
    assert!(page.body.contains(r#"href="/aide""#));
}

/// La barre du bas est réglable : ce qui y est quitte Plus, ce qui en sort y
/// revient. « Se déconnecter » ferme la page.
#[tokio::test]
async fn plus_ne_repete_pas_la_barre_du_bas() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    let main = |body: &str| {
        between(body, r#"<main id="main""#, "</main>")
            .unwrap()
            .to_string()
    };
    // D'office : Accueil, Fichiers, Agenda et Tâches sont en bas.
    let page = main(&alice.get("/plus").await.body);
    assert!(plus(&page).is_empty());
    assert!(page.contains("plus-search") && page.contains(r#"href="/settings""#));
    assert!(page.rfind(r#"action="/logout""#) > page.rfind("ios-row has-icon"));

    alice
        .post(
            "/settings/tabs",
            &[
                ("tab_dashboard", "on"),
                ("tab_search", "on"),
                ("tab_settings", "on"),
            ],
        )
        .await;
    let page = main(&alice.get("/plus").await.body);
    assert_eq!(plus(&page), ["tasks", "files", "calendar"]);
    assert!(!page.contains("plus-search") && !page.contains(r#"href="/settings""#));
}

#[tokio::test]
async fn un_outil_masque_ou_un_module_coupe_disparait_de_plus() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    // Rien dans la barre du bas que la recherche : Plus montre tous les outils.
    alice.post("/settings/tabs", &[("tab_search", "on")]).await;
    let ecole = app.space_id(ALICE, "ecole").await;

    // Masqué dans École seulement : Perso garde Fichiers.
    alice
        .post(&format!("/settings/spaces/{ecole}/tools/files"), &[])
        .await;
    assert!(!plus(&alice.get("/e/ecole/plus").await.body).contains(&"files".to_string()));
    assert!(plus(&alice.get("/e/perso/plus").await.body).contains(&"files".to_string()));

    // Module coupé : parti de tous les espaces, comme dans la barre latérale.
    alice.post("/settings/modules/notes", &[]).await;
    for espace in ["ecole", "perso"] {
        let page = alice.get(&format!("/e/{espace}/plus")).await;
        assert!(!plus(&page.body).contains(&"notes".to_string()), "{espace}");
        let home = alice.get(&format!("/e/{espace}/")).await;
        assert_eq!(plus(&page.body), sidebar(&home.body), "{espace}");
    }
}

#[tokio::test]
async fn un_outil_reserve_n_apparait_que_pour_un_compte_autorise() {
    let app = TestApp::new().await;
    let (ok, _, err) = app.run_binary(&["tools", "grant", ALICE, "1life"]);
    assert!(ok, "{err}");
    let mut alice = app.logged_in(ALICE).await;
    // Rien dans la barre du bas que la recherche : Plus montre tous les outils.
    alice.post("/settings/tabs", &[("tab_search", "on")]).await;
    let mut bob = app.logged_in(BOB).await;
    let entreprise = app.space_id(ALICE, "entreprise").await;

    // Autorisée, mais masquée par défaut dans l'espace.
    assert!(!plus(&alice.get("/e/entreprise/plus").await.body).contains(&"1life".to_string()));
    alice
        .post(
            &format!("/settings/spaces/{entreprise}/tools/1life"),
            &[("shown", "1")],
        )
        .await;
    let page = alice.get("/e/entreprise/plus").await;
    assert!(plus(&page.body).contains(&"1life".to_string()));
    assert_eq!(
        plus(&page.body),
        sidebar(&alice.get("/e/entreprise/").await.body)
    );
    // Pas de droit : rien, nulle part.
    assert!(!plus(&bob.get("/e/entreprise/plus").await.body).contains(&"1life".to_string()));
    // L'export le dit à ce compte seulement : ses fiches n'y sont pas.
    let fiches = "Les fiches 1Life n'y sont pas.";
    assert!(alice.get("/settings/donnees").await.body.contains(fiches));
    assert!(!bob.get("/settings/donnees").await.body.contains(fiches));
}

#[tokio::test]
async fn l_espace_actif_est_nomme_et_la_feuille_des_espaces_est_la() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    let page = alice.get("/e/ecole/plus").await;
    let actif = between(&page.body, "Espace actif</h2>", "</button>").unwrap();
    assert!(actif.contains(">École</span>"), "{actif}");
    assert!(actif.contains(r#"data-sheet-open="sheet-espaces""#));
    // La feuille : un formulaire par espace (le même que l'île), la coche sur
    // l'actif, « Gérer les espaces ».
    let feuille = between(&page.body, r#"<dialog id="sheet-espaces""#, "</dialog>").unwrap();
    assert_eq!(feuille.matches(r#"action="/space""#).count(), 3);
    assert!(feuille.contains(r#"name="next" value="/plus""#));
    let ecole = between(feuille, r#"value="ecole""#, "</form>").unwrap();
    assert!(ecole.contains(r#"aria-current="true""#), "{ecole}");
    let perso = between(feuille, r#"value="perso""#, "</form>").unwrap();
    assert!(!perso.contains("aria-current"), "{perso}");
    assert!(feuille.contains(r#"href="/settings/espaces""#));
    // Sur la page Plus la pastille du haut n'est pas là (l'espace est une
    // ligne de la liste) ; sur une page d'onglet elle l'est, et sur Réglages
    // ni la pastille ni la feuille.
    assert!(!page.body.contains("pastille"));
    let notes = alice.get("/e/ecole/files?type=notes").await;
    assert!(notes.body.contains(r#"class="gbtn glass pastille""#));
    assert!(notes.body.contains("Espace École : changer d"));
    let reglages = alice.get("/settings").await;
    assert!(!reglages.body.contains("pastille"));
    assert!(!reglages.body.contains("sheet-espaces"));
}

#[tokio::test]
async fn la_deconnexion_de_plus_porte_le_jeton_csrf() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    let page = alice.get("/plus").await;
    let form = between(&page.body, r#"action="/logout""#, "</form>").unwrap();
    assert!(
        page.body
            .contains(r#"method="post" action="/logout" hx-boost="false""#)
    );
    let jeton = between(form, r#"name="_csrf" value=""#, "\"")
        .unwrap()
        .to_string();
    assert!(!jeton.is_empty());
    // Le jeton du formulaire est celui de la session : un jeton faux est refusé,
    // le bon déconnecte.
    let refus = alice
        .post_without_csrf("/logout", &[("_csrf", "faux")])
        .await;
    assert_eq!(refus.status, StatusCode::FORBIDDEN);
    let reponse = alice
        .post_without_csrf("/logout", &[("_csrf", &jeton)])
        .await;
    assert_eq!(reponse.status, StatusCode::SEE_OTHER);
    assert_eq!(reponse.location(), "/login");
    assert_eq!(alice.get("/plus").await.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn l_onglet_plus_ferme_la_barre_et_s_allume_sur_sa_page() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    let notes = alice.get("/e/perso/files?type=notes").await;
    let barre = between(&notes.body, r#"class="tabbar glass""#, "</nav>").unwrap();
    // Fixe, toujours le dernier : après les raccourcis choisis.
    let dernier_raccourci = barre.rfind(r#"class="tab""#).unwrap();
    assert!(barre.find(r#"class="tab tab-plus" href="/plus""#).unwrap() > dernier_raccourci);
    assert!(!barre.contains(r#"href="/plus" aria-current"#));
    let plus = alice.get("/plus").await;
    assert!(
        plus.body
            .contains(r#"class="tab tab-plus" href="/plus" aria-current="page""#)
    );
    // Une page sans raccourci dans la barre (Outils, par défaut) s'ouvre depuis Plus : il s'allume aussi.
    let outils = alice.get("/tools").await;
    let barre = between(&outils.body, r#"class="tabbar glass""#, "</nav>").unwrap();
    assert!(barre.contains(r#"href="/plus" aria-current="page""#));
    assert_eq!(barre.matches("aria-current").count(), 1);
    // Un seul onglet est courant.
    assert_eq!(plus.body.matches(r#"aria-current="page""#).count(), 1);
}
