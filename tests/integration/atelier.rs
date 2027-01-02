//! Habillage « Atelier », micro-interactions (frontend/js/atelier.js, app.css) :
//! les balises que le script et le CSS attendent dans les gabarits, et le
//! chargement du script.

use crate::common::{ALICE, TestApp, between};
use axum::http::StatusCode;

/// Le bouton d'ajout porte le + puis le ✓ : l'un se fond dans l'autre.
fn deux_icones(page: &str) {
    let button = between(page, "aria-label=\"Ajouter la ", "</button>").expect("bouton d'ajout");
    assert_eq!(button.matches("<svg").count(), 2, "{button}");
}

#[tokio::test]
async fn le_script_des_micro_interactions_est_charge() {
    let app = TestApp::new().await;
    let mut visitor = app.client();
    let page = visitor.get("/login").await;
    let src = between(&page.body, "src=\"/static/js/atelier.", "\"").expect("script atelier");
    let response = visitor.get(&format!("/static/js/atelier.{src}")).await;
    assert_eq!(response.status, StatusCode::OK);
    assert!(response.header("content-type").contains("javascript"));
    assert!(response.body.contains("window.dashuAtelier"));
    assert_eq!(response.header("content-encoding"), "");

    // Un navigateur le reçoit compressé, tel qu'il est dans le binaire : brotli
    // s'il le connaît, sinon gzip.
    let url = format!("/static/js/atelier.{src}");
    for (accepte, attendu) in [
        ("gzip, deflate, br", "br"),
        ("gzip, br;q=0", "gzip"),
        ("gzip", "gzip"),
    ] {
        let response = visitor
            .with_header("accept-encoding", accepte)
            .get(&url)
            .await;
        assert_eq!(response.status, StatusCode::OK);
        assert_eq!(response.header("content-encoding"), attendu, "{accepte}");
        assert_eq!(response.header("vary"), "accept-encoding");
    }
}

/// Brotli gardait de la mémoire par réponse en cours (150 Mo à 200 requêtes
/// simultanées) : un navigateur qui l'annonce reçoit du gzip.
#[tokio::test]
async fn les_pages_sont_compressees_en_gzip_meme_si_le_navigateur_annonce_brotli() {
    let app = TestApp::new().await;
    let mut visitor = app.client();
    let page = visitor
        .with_header("accept-encoding", "gzip, deflate, br")
        .get("/login")
        .await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.header("content-encoding"), "gzip");
}

/// Une police WOFF2 est déjà compressée : gzip n'y gagnerait presque rien et
/// coûterait du processeur à chaque requête.
#[tokio::test]
async fn les_polices_ne_sont_pas_recompressees() {
    let app = TestApp::new().await;
    let mut visitor = app.client();
    let page = visitor.get("/login").await;
    let src = between(&page.body, "href=\"/static/fonts/inter-latin.", "\"").expect("police");
    let police = visitor
        .with_header("accept-encoding", "gzip, deflate, br")
        .get(&format!("/static/fonts/inter-latin.{src}"))
        .await;
    assert_eq!(police.status, StatusCode::OK);
    assert_eq!(police.header("content-type"), "font/woff2");
    assert_eq!(police.header("content-encoding"), "");
}

#[tokio::test]
async fn les_taches_ont_leurs_balises() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    alice
        .post(
            "/tasks",
            &[("title", "Rendre le TP"), ("space_id", &ecole.to_string())],
        )
        .await;
    let id: i64 = sqlx::query_scalar("SELECT id FROM tasks")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    alice
        .post(&format!("/tasks/{id}/items"), &[("title", "Plan")])
        .await;

    // Widget du dashboard : le titre dans .task-text (le trait qui le barre).
    let widget = alice
        .with_header("x-espace", "ecole")
        .get_fragment("/widgets/tasks")
        .await;
    assert!(widget.body.contains(
        "<span class=\"task-title\"><span class=\"task-text\">Rendre le TP</span></span>"
    ));
    deux_icones(&widget.body);

    // Kanban : le titre de la carte, le bouton d'ajout, le lien « plus anciennes ».
    let board = alice.get("/e/ecole/tasks").await;
    assert!(
        board
            .body
            .contains("<span class=\"task-text\">Rendre le TP</span></a>")
    );
    deux_icones(&board.body);

    // Détail : le titre de la sous-tâche et le bouton d'ajout.
    let detail = alice.get(&format!("/tasks/{id}")).await;
    assert!(
        detail
            .body
            .contains("<span class=\"task-title\"><span class=\"task-text\">Plan</span></span>")
    );
    deux_icones(&detail.body);
}

#[tokio::test]
async fn les_liens_de_tete_de_carte_ont_leur_trait() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/e/ecole/").await;
    let links: Vec<_> = page.body.match_indices("class=\"card-link\"").collect();
    assert!(!links.is_empty());
    for (at, _) in links {
        let rest = &page.body[at..];
        let after = &rest[rest.find('>').unwrap() + 1..];
        assert!(after.starts_with("<span>"), "{}", &after[..40]);
    }
}

/// Les règles qui ne doivent plus exister, et celles dont le script dépend.
#[test]
fn le_css_des_micro_interactions() {
    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    // Le widget n'est plus masqué à chaque échange (il clignotait) ; le point
    // « en cours » ne boucle plus (la seule boucle est la silhouette).
    assert!(!css.contains(".widget-body.htmx-added"));
    assert!(!css.contains("live-ping"));
    // Ce que atelier.js pose : data-reveal, data-new, data-added, data-dissolve, data-still.
    for rule in [
        "[data-reveal] {",
        ":is(.task, .board-card, .file-row)[data-new] {",
        "[data-added]",
        "input[data-dissolve] {",
        ".app[data-still]",
        ".task-text {",
        ".roll-out {",
    ] {
        assert!(css.contains(rule), "règle absente : {rule}");
    }
    // Chaque effet est coupé par les deux réglages « réduire les animations ».
    assert!(css.contains("@media (prefers-reduced-motion: reduce)"));
    assert!(css.contains(".app[data-motion=\"reduced\"] *"));
}

/// Page Tâches : le détail a sa tête de carte, et le titre de page est grand
/// (40 px au moins) avec l'interlettrage serré qui va avec.
#[tokio::test]
async fn la_page_taches_suit_le_langage_atelier() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    alice
        .post(
            "/tasks",
            &[("title", "Rendre le TP"), ("space_id", &ecole.to_string())],
        )
        .await;
    let id: i64 = sqlx::query_scalar("SELECT id FROM tasks")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let detail = alice.get(&format!("/tasks/{id}")).await;
    assert!(
        detail
            .body
            .contains("<header class=\"card-head\"><h2 id=\"details-title\">Détails</h2></header>")
    );

    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    let title = between(&css, "\n.page-head h1 {", "}").expect("titre de page");
    assert!(title.contains("clamp(40px") && title.contains("letter-spacing: -0.055em"));
    let ordi =
        between(&css, "@media (min-width: 861px) {\n  .page-head h1,", "}").expect("ordinateur");
    assert!(ordi.contains("font-size: 32px") && ordi.contains("line-height: 38px"));
    // Inter partout : la chasse fixe reste au code, aux touches et au choix « Chasse fixe » des notes.
    assert!(css.contains("--font-mono: var(--font-ui);"));
    assert_eq!(css.matches("--font-mono: \"IBM Plex Mono\"").count(), 1);
    // Les colonnes sont numérotées comme les cartes du Dashboard.
    assert!(css.contains("counter-increment: col;"));
}

/// Notes : ligne de 44 px à flèche (Mémoire), liens
/// du texte en pointillé, titre de l'éditeur en grand.
#[test]
fn les_notes_suivent_le_langage_atelier() {
    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    let row = between(&css, "\n.note-row {", "}").expect("ligne de note");
    assert!(row.contains("min-height: var(--cible, 44px)"));
    assert!(css.contains(".note-row:hover::after {"));
    let link = between(&css, "\n.prose a {", "}").expect("lien du texte");
    assert!(link.contains("1px dotted"));
    let title = between(
        &css,
        "\n  .app textarea.note-title {\n    display: block;",
        "}",
    )
    .expect("titre");
    assert!(title.contains("font-size: 34px") && title.contains("letter-spacing: -0.022em"));
    let title = between(
        &css,
        "input.note-title[type=\"text\"],\n.app textarea.note-title {",
        "}",
    );
    assert!(
        title
            .expect("titre commun")
            .contains("text-overflow: ellipsis")
    );
}

/// Page Fichiers : lignes de 44 px, actions au survol seulement, titre d'un
/// fichier plafonné à 40 px, corbeille en carte à tête (« Éléments »).
#[tokio::test]
async fn les_fichiers_suivent_le_langage_atelier() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    let trash = alice.get("/files?dossier=corbeille").await;
    assert!(trash.body.contains("class=\"card trash-card\""));
    // Vide : pas de tête « Éléments 0 » au-dessus de l'état vide.
    assert!(trash.body.contains("La corbeille est vide") && !trash.body.contains("trash-title"));
    let note = crate::common::hx_location(&alice.command("/add note Essai", "/").await);
    let supprimer = format!("{}/delete", note["path"].as_str().unwrap());
    alice.post(&supprimer, &[]).await;
    let trash = alice.get("/files?dossier=corbeille").await;
    assert!(trash.body.contains(
        "<header class=\"card-head\"><h2 id=\"trash-title\">Éléments</h2><span class=\"chip-count\">1</span></header>"
    ));

    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    let row = between(&css, "\n.file-row {", "}").expect("ligne de fichier");
    assert!(row.contains("min-height: var(--cible, 44px)"));
    let actions = between(&css, "\n.file-actions {", "\n.crumbs").expect("actions");
    assert!(actions.contains("@media (hover: hover)"));
    let title = between(&css, "\n.file-view-title h1 {", "}").expect("titre du fichier");
    assert!(title.contains("clamp(28px, 4vw, 40px)"));
}

/// Tous les gabarits de `templates/`.
fn gabarits() -> Vec<std::path::PathBuf> {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "html") {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(std::path::Path::new("templates"), &mut files);
    files
}

/// Validé avant que htmx soit prêt, un formulaire `hx-post` partirait en GET,
/// la saisie dans l'adresse. `formulaires.js` les retient tous, s'il est chargé
/// avant le premier : sans `defer`, dans l'en-tête de chaque page entière.
#[test]
fn aucun_formulaire_sans_la_garde_d_avant_htmx() {
    const GARDE: &str = r#"<script src="{{ crate::assets::url("js/formulaires.js") }}"></script>"#;
    let base = std::fs::read_to_string("templates/base.html").unwrap();
    let garde = base.find(GARDE).expect("la garde, sans defer");
    assert!(garde < base.find("js/htmx.js").unwrap() && garde < base.find("<body>").unwrap());
    for file in gabarits() {
        // Les courriels n'ont pas de script ; l'éditeur de l'app iPhone n'envoie rien par son formulaire.
        if file.starts_with("templates/courrier") || file.starts_with("templates/appli") {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            text.contains("{% extends")
                || !text.contains("<html")
                || !text.contains("<form")
                || text.contains(GARDE),
            "{} : une page entière avec un formulaire charge formulaires.js, ou étend base.html",
            file.display()
        );
    }
}

/// Parcourt `templates/` : chaque `.card-link` porte son texte dans un
/// `<span>` (le trait qui se trace au survol), icône éventuelle devant.
#[test]
fn tous_les_liens_de_tete_de_carte_ont_leur_span() {
    let mut seen = 0;
    for file in gabarits() {
        let text = std::fs::read_to_string(&file).unwrap();
        for (at, _) in text.match_indices("class=\"card-link") {
            let rest = &text[at..];
            let line = &rest[..rest.find('\n').unwrap_or(rest.len())];
            let end = line.find("</a>").expect("lien fermé sur la ligne");
            assert!(
                line[..end].contains("<span>"),
                "{} : {line}",
                file.display()
            );
            seen += 1;
        }
    }
    assert!(seen >= 8, "{seen} liens vus");
}

/// Page d'erreur : le code en surtitre avant le titre, sans cadre ;
/// connexion et partage gardent leur carte de 12 px.
#[tokio::test]
async fn la_page_d_erreur_suit_le_langage_atelier() {
    let app = TestApp::new().await;
    let mut visitor = app.client();
    let page = visitor.get("/page-qui-nexiste-pas").await;
    assert_eq!(page.status, StatusCode::NOT_FOUND);
    let code = page.body.find("class=\"error-code\"").expect("code");
    let title = page.body.find("<h1>Page introuvable</h1>").expect("titre");
    assert!(code < title);
    assert!(page.body.contains(r#"class="erreur-ciel" data-ciel=""#));
    // Rien à réessayer sur une adresse qui n'existe pas.
    assert!(!page.body.contains("Réessayer"));

    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    let error = between(&css, "\n.error-card {", "}").expect("carte d'erreur");
    assert!(error.contains("border: 0") && error.contains("background: none"));
    assert!(css.contains(".error-code::before {"));
    let card = between(&css, "\n.auth-card {", "}").expect("carte de connexion");
    assert!(card.contains("border-radius: var(--radius-lg)"));
    // Première installation : chaque partie a son intitulé en mono sous un filet.
    let step = between(&css, "\n.setup-step {", "}").expect("partie de l'installation");
    assert!(step.contains("var(--font-mono)") && step.contains("border-top"));
}

/// Agenda : le titre « Semaine du … » est plafonné à 40 px, sans interlettrage serré.
#[tokio::test]
async fn l_agenda_adapte_son_titre_long() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/e/perso/calendar").await;
    assert!(page.body.contains("<header class=\"page-head cal-head\">"));
    assert!(page.body.contains("<h1>Semaine du "));

    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    let hours = between(&css, "\n.cal-hours span {", "}").expect("heures");
    assert!(hours.contains("var(--font-mono)"));
}

/// Outils : le téléchargeur est une carte à tête, la liste des fichiers en
/// attente reprend les lignes de 44 px de Fichiers.
#[test]
fn les_outils_suivent_le_langage_atelier() {
    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    let title = between(&css, "\n.link-title {", "}").expect("tête du téléchargeur");
    assert!(title.contains("var(--font-mono)") && title.contains("var(--surface-2)"));
    let row = between(&css, "\n.tool-row {", "}").expect("ligne d'outil");
    assert!(row.contains("min-height: var(--cible, 44px)"));
    let list = between(&css, "\n.tool-list {", "}").expect("liste d'outils");
    assert!(list.contains("border-radius: var(--radius-lg)"));
    assert!(css.contains(".tool-row:hover .icon-btn,"));
}

/// 1Life : sur la page d'un module, le lien de retour et le titre sont dans
/// le même bloc (le titre ne part plus à droite) ; « Bientôt » en mono.
#[tokio::test]
async fn onelife_suit_le_langage_atelier() {
    let app = TestApp::new().await;
    dashu::registry::grant(&app.state.db, ALICE, "1life")
        .await
        .unwrap();
    let mut alice = app.logged_in(ALICE).await;
    let entreprise = app.space_id(ALICE, "entreprise").await;
    alice
        .post(
            &format!("/settings/spaces/{entreprise}/tools/1life"),
            &[("shown", "1")],
        )
        .await;
    let module = alice.get("/e/entreprise/1life/cr").await;
    let head = between(&module.body, "<header class=\"page-head\">", "</header>").expect("tête");
    assert!(head.trim_start().starts_with("<div>"), "{head}");
    assert!(head.contains("<h1>Compte rendu</h1>"));

    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    let soon = between(&css, "\n.badge-soon {", "}").expect("badge");
    assert!(soon.contains("var(--font-mono)"));
}

/// Le guide de style montre les composants Atelier : titre de page avec son
/// surtitre, lignes de 44 px, lien de retour, métadonnées en mono.
#[tokio::test]
async fn le_guide_de_style_montre_les_composants_atelier() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/styleguide").await;
    assert_eq!(page.status, StatusCode::OK);
    // Une fois par thème.
    for marker in [
        "class=\"space-kicker\"",
        "class=\"file-list\"",
        "class=\"file-row\"",
        "class=\"back-link\"",
        "class=\"file-meta\"",
        "class=\"empty-state\"",
    ] {
        assert_eq!(page.body.matches(marker).count() % 2, 0, "{marker}");
        assert!(page.body.contains(marker), "{marker}");
    }
}

/// Rien ne reste de la surcouche de l'essai, ni des règles et jetons morts retirés en phase 3.
#[test]
fn pas_de_surcouche_ni_de_regle_orpheline() {
    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    for dead in [
        ":has([data-dash])",
        "atelier.css",
        ".skeleton-5",
        ".client-link",
        "--line-active",
        "--code-text",
        "Rethink",
        "JetBrains",
    ] {
        assert!(!css.contains(dead), "reste : {dead}");
    }
    // Pas d'interlettrage serré sous 40 px : jusqu'à 727 px, le titre de page reste à 40 px.
    let phone = between(&css, "@media (max-width: 727px) {", "\n}").expect("règle téléphone");
    assert!(phone.contains(".page-head h1") && phone.contains("letter-spacing: normal"));
}

#[tokio::test]
async fn le_css_servi_est_serre_et_garde_ses_urls_a_empreinte() {
    let app = TestApp::new().await;
    let mut visitor = app.client();
    let page = visitor.get("/login").await;
    let href = between(&page.body, "href=\"/static/css/app.", "\"").expect("feuille de style");
    let css = visitor.get(&format!("/static/css/app.{href}")).await.body;

    let source = std::fs::read_to_string("static/css/app.css").unwrap();
    assert!(
        css.len() < source.len() * 3 / 4,
        "CSS non minifié : {} contre {}",
        css.len(),
        source.len()
    );
    assert!(!css.contains("/*"), "commentaire resté");
    // Les polices portent leur empreinte : le chemin du source a été réécrit.
    assert!(!css.contains("/static/fonts/inter-latin.woff2"));
    let font = between(&css, "url(/static/fonts/inter-latin.", ")").expect("police Inter");
    assert_eq!(
        visitor
            .get(&format!("/static/fonts/inter-latin.{font}"))
            .await
            .status,
        StatusCode::OK
    );
    // Les espaces qui comptent restent (calc, sélecteur descendant), la grille est là.
    assert!(css.contains("calc(") && !css.contains("calc(1px+"));
    assert!(css.contains(".tgh1{grid-template-rows:repeat(12,var(--slot))}"));
}

#[tokio::test]
async fn tasks_js_ne_charge_que_sur_la_page_taches() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    assert!(
        alice
            .get("/e/perso/tasks")
            .await
            .body
            .contains("/static/js/tasks.")
    );
    assert!(!alice.get("/").await.body.contains("/static/js/tasks."));
}

/// app.js place le défilement de l'agenda avec `offsetLeft` : `.cal-scroll`
/// doit être l'offsetParent, sinon « jeu. » glisse sous la colonne des heures.
#[test]
fn le_defilement_de_l_agenda_est_positionne() {
    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    let scroll = between(&css, "\n.cal-scroll {", "}").expect("défilement de l'agenda");
    assert!(scroll.contains("position: relative"));
}
