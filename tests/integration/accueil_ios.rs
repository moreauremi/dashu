//! Accueil du téléphone (étape 3 de la refonte iOS). Les widgets restent ceux de
//! l'ordinateur : mêmes fragments, même ordre, même cochage avec son CSRF. Le
//! gabarit ajoute l'en-tête de verre et la date en titre, et le CSS (sous 861 px,
//! hors mode « Modifier ») fait des widgets des sections de listes groupées.
//! Le rendu lui-même se voit dans `tests/js/accueil-ios.mjs` (un vrai navigateur).

use crate::common::{ALICE, TestApp, between};

#[tokio::test]
async fn la_date_est_le_titre_du_telephone_et_du_bureau() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    let page = alice.get("/").await;
    // Deux titres : celui du téléphone et celui du bureau, que le CSS cache sous 861 px.
    assert_eq!(page.body.matches("<h1").count(), 2);
    let verre =
        between(&page.body, r#"<header class="mnav""#, "</header>").expect("en-tête de verre");
    let titre = between(
        &page.body,
        r#"<h1 class="dash-ios-date cap-first">"#,
        "</h1>",
    )
    .expect("titre du téléphone");
    assert_eq!(
        titre,
        dashu::time::weekday_day_month(dashu::time::paris_date(dashu::time::now()))
    );
    let h1 = between(&page.body, r#"<h1 class="cap-first">"#, "</h1>").expect("titre du bureau");
    let date = between(h1, r#"<span class="dash-date">"#, "</span>").expect("date");
    assert!(
        !date.trim().is_empty(),
        "la date reste dans le titre du bureau"
    );
    // « Modifier l'Accueil » (en bas de page) et « Terminé » du téléphone, et le « + » du bas portent les attributs que dashboard.js écoute,
    // comme les boutons du bureau.
    assert!(!verre.contains("data-dash-edit") && verre.contains("data-dash-done"));
    let (_, bas) = page.body.split_once("data-dash-grid").expect("grille");
    assert!(bas.contains(r#"dash-ios-edit" type="button" data-dash-edit>Modifier l'Accueil"#));
    assert!(page.body.contains("dash-ios-add") && page.body.contains("data-dash-add"));
}

/// Les widgets du téléphone sont ceux de la grille : même ordre, mêmes routes de
/// fragment (le rafraîchissement htmx), et le cochage d'une tâche passe par
/// `hx-post` avec le jeton CSRF de `#app`.
#[tokio::test]
async fn les_sections_viennent_des_memes_fragments_et_le_cochage_garde_son_csrf() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    let page = alice.get("/").await;
    let ordre: Vec<&str> = page
        .body
        .split(r#"class="card widget dw "#)
        .skip(1)
        .map(|w| between(w, r#"data-kind=""#, "\"").expect("type"))
        .collect();
    assert_eq!(ordre, ["notes", "month", "files"]);
    for kind in &ordre {
        assert!(
            page.body
                .contains(&format!(r#"hx-get="/widgets/{kind}?w="#)),
            "{kind}"
        );
    }
    assert!(page.body.contains(r#"hx-headers='{"X-CSRF-Token":""#));

    alice
        .post("/tasks", &[("title", "Rendre le dossier")])
        .await;
    let tasks = alice.get_fragment("/widgets/tasks?w=2&h=2").await.body;
    let id = between(&tasks, r#"hx-post="/tasks/"#, "/toggle").expect("case à cocher");
    assert!(tasks.contains(r#"role="checkbox" aria-checked="false""#));
    let coche = alice.post(&format!("/tasks/{id}/toggle"), &[]).await;
    assert!(coche.body.contains(r#"aria-checked="true""#));
}

/// Garde du CSS : tout ce qui est propre au téléphone tient dans un seul bloc
/// sous 861 px (le bureau ne bouge pas), et ce qui touche aux widgets exclut le
/// mode « Modifier » (qui garde la grille).
#[test]
fn le_css_de_l_accueil_du_telephone_ne_touche_ni_le_bureau_ni_le_mode_modifier() {
    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    let debut = css
        .find("/* ---------- Accueil sur téléphone")
        .expect("section de l'Accueil");
    let fin = css
        .find("/* ---------- Rail du jour")
        .expect("section du rail");
    // Sans les commentaires (ils peuvent citer des accolades).
    let mut texte = String::new();
    let mut reste = &css[debut..fin];
    while let Some(i) = reste.find("/*") {
        texte.push_str(&reste[..i]);
        reste = &reste[i + reste[i..].find("*/").expect("commentaire fermé") + 2..];
    }
    texte.push_str(reste);

    let (mut profondeur, mut prelude) = (0, String::new());
    let (mut racine, mut regles) = (Vec::new(), Vec::new());
    for c in texte.chars() {
        match c {
            '{' => {
                let p = prelude.trim().to_string();
                if profondeur == 0 {
                    racine.push(p);
                } else if profondeur == 1 {
                    regles.push(p);
                }
                prelude.clear();
                profondeur += 1;
            }
            '}' => {
                profondeur -= 1;
                prelude.clear();
            }
            ';' => prelude.clear(),
            _ => prelude.push(c),
        }
    }
    assert_eq!(profondeur, 0, "accolades équilibrées");
    assert_eq!(racine, ["@media (max-width: 860px)"]);
    assert!(regles.len() > 20);
    for regle in &regles {
        for sel in regle.split(',').map(str::trim) {
            assert!(sel.starts_with(".dash"), "hors de l'Accueil : {sel}");
            if sel.contains(".dw") {
                assert!(
                    sel.contains(":not(.editing)"),
                    "mode Modifier touché : {sel}"
                );
            }
        }
    }
}
