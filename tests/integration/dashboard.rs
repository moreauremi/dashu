//! Dashboard modulaire : disposition propre à chaque espace (ordre et taille
//! des widgets), enregistrement, refus, et widgets qui s'adaptent à leur taille.

use crate::common::{ALICE, BOB, TestApp, between};
use axum::http::StatusCode;

/// Widgets de la page, dans l'ordre : (type, classes de taille).
fn widgets(body: &str) -> Vec<(String, String)> {
    body.match_indices("class=\"card widget dw ")
        .map(|(at, _)| {
            let rest = &body[at..];
            let size = crate::common::between(rest, "class=\"card widget dw ", "\"").unwrap();
            let kind = crate::common::between(rest, "data-kind=\"", "\"").unwrap();
            (kind.to_string(), size.to_string())
        })
        .collect()
}

fn layout(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(k, s)| (k.to_string(), s.to_string()))
        .collect()
}

#[tokio::test]
async fn disposition_par_espace() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    // Compte neuf : notes, mois, fichiers (le jour est dans le rail ; « Note rapide » est un bouton).
    let page = alice.get("/").await;
    assert_eq!(page.status, StatusCode::OK);
    let default = layout(&[("notes", "w2 h2"), ("month", "w2 h2"), ("files", "w4 h1")]);
    assert_eq!(widgets(&page.body), default);
    // Le catalogue propose tous les widgets, en trois tailles.
    for kind in ["calendar", "courses", "tasks", "notes", "files", "settings"] {
        assert!(
            page.body.contains(&format!(
                "data-dash-pick data-kind=\"{kind}\" data-w=\"2\" data-h=\"2\""
            )),
            "{kind}"
        );
    }

    // Une disposition à soi : l'ordre et les tailles sont gardés, chaque
    // widget demande son contenu à sa taille.
    let saved = alice
        .post(
            "/dashboard/layout",
            &[("layout", "notes:1x1,settings:2x1,courses:4x2")],
        )
        .await;
    assert_eq!(saved.status, StatusCode::NO_CONTENT);
    let page = alice.get("/").await;
    assert_eq!(
        widgets(&page.body),
        layout(&[
            ("notes", "w1 h1"),
            ("settings", "w2 h1"),
            ("courses", "w4 h2")
        ])
    );
    assert!(
        page.body
            .contains("hx-get=\"/widgets/courses?w=4&amp;h=2\"")
    );
    // La grille seule (rechargée après un ajout) suit la même disposition.
    let grid = alice.get_fragment("/dashboard/grid").await;
    assert_eq!(grid.status, StatusCode::OK);
    assert_eq!(widgets(&grid.body), widgets(&page.body));

    // Un autre espace garde la sienne ; un autre compte aussi.
    alice.post("/space", &[("slug", "ecole")]).await;
    assert_eq!(widgets(&alice.get("/").await.body), default);
    let mut bob = app.logged_in(BOB).await;
    assert_eq!(widgets(&bob.get("/").await.body), default);

    // Tout retirer : le dashboard reste vide, avec de quoi ajouter.
    alice
        .post("/dashboard/layout", &[("layout", ""), ("empty", "1")])
        .await;
    let page = alice.get("/").await;
    assert!(widgets(&page.body).is_empty());
    assert!(page.body.contains("Aucun widget dans cet espace"));

    // Retour à la disposition par défaut.
    alice.post("/dashboard/layout", &[("layout", "")]).await;
    assert_eq!(widgets(&alice.get("/").await.body), default);
}

/// Le Calendrier ne descend pas sous 2 rangées : le rendu clampe une taille
/// plus petite déjà enregistrée, sans réécrire la base ; les boutons de taille
/// et le catalogue proposent 1x2 à la place de 1x1.
#[tokio::test]
async fn calendrier_taille_minimale() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let stored = "calendar:1x1,notes:1x1";
    let perso = app.space_id(ALICE, "perso").await;
    sqlx::query("UPDATE spaces SET dashboard = ? WHERE id = ?")
        .bind(stored)
        .bind(perso)
        .execute(&app.state.db)
        .await
        .unwrap();

    let page = alice.get("/").await;
    assert_eq!(
        widgets(&page.body),
        layout(&[("calendar", "w1 h2"), ("notes", "w1 h1")])
    );
    assert!(
        page.body
            .contains("hx-get=\"/widgets/calendar?w=1&amp;h=2\"")
    );
    assert!(page.body.contains("data-min-h=\"2\""));
    // S : 1x2 pour le Calendrier, 1x1 pour les autres.
    assert!(
        page.body
            .contains("data-dash-pick data-kind=\"calendar\" data-w=\"1\" data-h=\"2\"")
    );
    assert!(
        page.body
            .contains("data-dash-pick data-kind=\"notes\" data-w=\"1\" data-h=\"1\"")
    );
    let saved: Option<String> = sqlx::query_scalar("SELECT dashboard FROM spaces WHERE id = ?")
        .bind(perso)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(saved.as_deref(), Some(stored));

    // Enregistrer 1x1 depuis l'API ou le formulaire : rangé en 1x2.
    alice
        .post("/dashboard/layout", &[("layout", "calendar:3x1")])
        .await;
    assert_eq!(
        widgets(&alice.get("/").await.body),
        layout(&[("calendar", "w3 h2")])
    );
}

#[tokio::test]
async fn disposition_refusee() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice
        .post("/dashboard/layout", &[("layout", "tasks:1x1")])
        .await;

    for bad in [
        "meteo:1x1",
        "tasks:1x1,tasks:2x2",
        "tasks:5x1",
        "tasks:0x1",
        "tasks",
    ] {
        let refused = alice.post("/dashboard/layout", &[("layout", bad)]).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{bad}");
    }
    let refused = alice
        .post_without_csrf("/dashboard/layout", &[("layout", "notes:1x1")])
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert_eq!(
        widgets(&alice.get("/").await.body),
        layout(&[("tasks", "w1 h1")])
    );
}

#[tokio::test]
async fn les_widgets_suivent_leur_taille() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    for n in 1..=8 {
        let created = alice.post("/notes", &[]).await;
        let id = crate::common::note_id(&created);
        alice
            .post(
                &format!("/notes/{id}"),
                &[("title", &format!("Note {n}")), ("body_md", "")],
            )
            .await;
    }
    let rows = |body: &str| body.matches("class=\"note-link-title\"").count();

    // Petit carré : une seule note ; grand : toutes celles qui tiennent.
    assert_eq!(
        rows(&alice.get_fragment("/widgets/notes?w=1&h=1").await.body),
        1
    );
    assert_eq!(
        rows(&alice.get_fragment("/widgets/notes?w=2&h=1").await.body),
        2
    );
    assert_eq!(
        rows(&alice.get_fragment("/widgets/notes?w=2&h=4").await.body),
        8
    );
    // Sans taille : comme avant le dashboard modulaire.
    assert_eq!(rows(&alice.get_fragment("/widgets/notes").await.body), 5);

    // Fichiers : les derniers de l'espace, et le total s'il y en a plus.
    for name in ["a.txt", "b.txt", "c.txt"] {
        alice.upload(name, b"contenu").await;
    }
    let files = alice.get_fragment("/widgets/files?w=2&h=1").await;
    assert_eq!(files.status, StatusCode::OK);
    assert!(files.body.contains("c.txt") && files.body.contains("b.txt"));
    assert!(!files.body.contains("a.txt"));
    // Une rangée large en montre quatre, sur deux colonnes.
    let large = alice.get_fragment("/widgets/files?w=4&h=1").await;
    assert!(large.body.contains("a.txt"));
    // Perso réunit tous les espaces : le compteur le dit.
    assert!(files.body.contains("3 fichiers, tous espaces confondus"));

    // Réglages rapides : le thème, les agendas, la place prise.
    let settings = alice.get_fragment("/widgets/settings?w=2&h=2").await;
    assert_eq!(settings.status, StatusCode::OK);
    assert!(
        settings
            .body
            .contains("value=\"system\" aria-pressed=\"true\"")
    );
    assert!(settings.body.contains("Ajouter un agenda"));
    assert!(settings.body.contains("3 fichiers · "));
    // En petit carré, seulement le thème.
    let small = alice.get_fragment("/widgets/settings?w=1&h=1").await;
    assert!(small.body.contains("action=\"/settings/theme\""));
    assert!(!small.body.contains("Ajouter un agenda"));
}

#[tokio::test]
async fn sans_fichiers_le_widget_disparait() {
    let app = TestApp::without_files().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/").await;
    assert!(!page.body.contains("data-kind=\"files\""));
    assert_eq!(
        widgets(&page.body),
        layout(&[("notes", "w2 h2"), ("month", "w2 h2")])
    );
    let widget = alice.get_fragment("/widgets/files").await;
    assert!(widget.body.contains("pas activés"));
}

/// Ajoute une source à l'espace de `slug` d'Alice, avec un cours aujourd'hui
/// à 10 h (heure de Paris).
async fn course_today(app: &TestApp, slug: &str, title: &str) {
    let now = dashu::time::now();
    let ten = dashu::time::day_start(dashu::time::paris_date(now)) + 10 * 3600;
    let source = sqlx::query(
        "INSERT INTO calendar_sources (user_id, space_id, name, ical_url, created_at)
         VALUES (?, ?, 'Pronote', 'http://127.0.0.1:1/a.ics', ?)",
    )
    .bind(app.user_id(ALICE).await)
    .bind(app.space_id(ALICE, slug).await)
    .bind(now)
    .execute(&app.state.db)
    .await
    .unwrap()
    .last_insert_rowid();
    sqlx::query(
        "INSERT INTO calendar_events (source_id, uid, title, location, starts_at, ends_at)
         VALUES (?, 'u', ?, 'B204', ?, ?)",
    )
    .bind(source)
    .bind(title)
    .bind(ten)
    .bind(ten + 3600)
    .execute(&app.state.db)
    .await
    .unwrap();
}

#[tokio::test]
async fn widget_calendrier() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    // Sans agenda : de quoi en ajouter.
    let empty = alice.get_fragment("/widgets/calendar?w=2&h=3").await;
    assert_eq!(empty.status, StatusCode::OK);
    assert!(empty.body.contains("Ajouter un agenda"));

    // La grille de la page Agenda : la largeur choisit les jours montrés.
    course_today(&app, "ecole", "RESEAUX - MARTIN P.").await;
    let days = |body: &str| body.matches("class=\"cal-dayhead").count();
    let one = alice.get_fragment("/widgets/calendar?w=1&h=2").await;
    assert!(one.body.contains("class=\"cal cal-d1\""));
    assert_eq!(days(&one.body), 1);
    assert!(one.body.contains("cal-dayhead is-today"));
    let three = alice.get_fragment("/widgets/calendar?w=2&h=3").await;
    assert_eq!(days(&three.body), 3);
    let week = alice.get_fragment("/widgets/calendar?w=4&h=3").await;
    assert!(days(&week.body) == 5 || days(&week.body) == 7);

    // Depuis Perso, le cours d'École y est, marqué « École » ; depuis Entreprise, rien.
    assert!(three.body.contains("<strong>RESEAUX</strong>"));
    assert!(three.body.contains(">École</b>"));
    alice.post("/space", &[("slug", "entreprise")]).await;
    let entreprise = alice.get_fragment("/widgets/calendar?w=2&h=3").await;
    assert!(!entreprise.body.contains("RESEAUX"));
    assert!(entreprise.body.contains("Aucun agenda"));
}

/// Widget « Mois » : jours chargés, aujourd'hui marqué, Perso qui réunit les
/// espaces.
#[tokio::test]
async fn widget_mois() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    // Au catalogue (trois tailles), et dans la disposition par défaut.
    let page = alice.get("/").await;
    assert!(
        page.body
            .contains("data-dash-pick data-kind=\"month\" data-w=\"2\" data-h=\"2\"")
    );
    assert!(widgets(&page.body).iter().any(|(k, _)| k == "month"));

    // Sans événement : le mois, aujourd'hui marqué et lisible sans la couleur.
    let empty = alice.get_fragment("/e/perso/widgets/month?w=2&h=2").await;
    assert_eq!(empty.status, StatusCode::OK);
    assert!(empty.body.contains("aria-current=\"date\""));
    assert!(
        empty.body.contains("(aujourd&#39;hui), aucun événement"),
        "{}",
        empty.body
    );
    assert!(empty.body.contains("href=\"/calendar?view=day&#38;date="));

    // Un cours dans École, un dans Entreprise : Perso réunit les deux, École un seul.
    course_today(&app, "ecole", "RESEAUX - MARTIN P.").await;
    course_today(&app, "entreprise", "REUNION").await;
    let perso = alice.get_fragment("/e/perso/widgets/month?w=2&h=2").await;
    assert!(
        perso.body.contains("(aujourd&#39;hui), 2 événements"),
        "{}",
        perso.body
    );
    assert_eq!(perso.body.matches("<i></i>").count(), 2);
    let ecole = alice.get_fragment("/e/ecole/widgets/month?w=2&h=2").await;
    assert!(
        ecole.body.contains("(aujourd&#39;hui), 1 événement\""),
        "{}",
        ecole.body
    );

    // 1 × 1 : le jour et son nombre d'événements, sans grille.
    let small = alice.get_fragment("/e/perso/widgets/month?w=1&h=1").await;
    assert!(small.body.contains("2 événements"));
    assert!(!small.body.contains("month-grid"));
}

/// Module Agenda coupé : plus de widget « Mois » au catalogue, fragment en 404 ;
/// un autre compte garde le sien ; réactivé, il revient.
#[tokio::test]
async fn widget_mois_module_agenda_coupe() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    alice.post("/settings/modules/calendar", &[]).await;
    let page = alice.get("/").await;
    assert!(!page.body.contains("data-kind=\"month\""));
    assert_eq!(
        alice.get_fragment("/widgets/month?w=2&h=2").await.status,
        StatusCode::NOT_FOUND
    );
    assert!(
        bob.get("/")
            .await
            .body
            .contains("data-dash-pick data-kind=\"month\"")
    );
    assert_eq!(
        bob.get_fragment("/widgets/month?w=2&h=2").await.status,
        StatusCode::OK
    );
    alice
        .post("/settings/modules/calendar", &[("actif", "1")])
        .await;
    assert_eq!(
        alice.get_fragment("/widgets/month?w=2&h=2").await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn ecran_de_lancement_au_chargement_seulement() {
    // Au chargement complet (adresse tapée, app ouverte), la page commence
    // par l'écran de lancement : fond noir et logo en fondu.
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/").await;
    assert_eq!(page.status, StatusCode::OK);
    let splash = crate::common::between(&page.body, "<div class=\"splash\"", "</div>")
        .expect("écran de lancement");
    assert!(splash.contains("aria-hidden=\"true\""));
    for part in ["#aile\"", "#mot\""] {
        assert!(splash.contains(part), "{part}");
    }
    // Il passe avant le reste de la page, pour être affiché en premier.
    assert!(page.body.find("data-splash") < page.body.find("id=\"app\""));
    // Aussi sur les autres pages, quand on les ouvre directement.
    assert!(
        alice
            .get("/files?type=notes")
            .await
            .body
            .contains("data-splash")
    );

    // Pendant une navigation htmx (lien hx-boost, retour arrière) ou pour un
    // fragment, il ne revient pas.
    let page = alice.get_boosted("/").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("id=\"app\""));
    assert!(!page.body.contains("data-splash"));
    assert!(
        !alice
            .get_boosted("/files?type=notes")
            .await
            .body
            .contains("data-splash")
    );
}

/// Le catalogue des widgets garde sa marge : la règle générale
/// `ul[role="list"] { padding: 0 }` collait ses lignes aux bords.
#[tokio::test]
async fn le_catalogue_des_widgets_garde_sa_marge() {
    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    assert!(css.contains("ul.dash-options {"));
    assert!(!css.contains("\n.dash-options {"));
}

/// Sur téléphone, la barre latérale et l'île sont celles de l'ordinateur :
/// cachées, remplacées par la barre du bas, la page Plus et la pastille
/// d'espace. Au-dessus de 860 px, rien de tout cela n'apparaît.
#[tokio::test]
async fn sur_telephone_la_pastille_remplace_l_ile_et_la_barre_laterale() {
    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    let mobile = &css[css.find("@media (max-width: 860px)").unwrap()..];
    assert!(mobile.contains("  .island,\n  .sidebar {\n    display: none;"));
    // L'ancienne barre du haut et sa pastille n'existent plus : chaque page porte son en-tête de verre.
    assert!(!css.contains(".topbar") && !css.contains(".space-pill"));
    // Le tiroir, son voile et son glissé ont disparu.
    for gone in ["data-nav-open", "data-nav-drag", "--nav-p", ".scrim"] {
        assert!(!css.contains(gone), "{gone}");
    }
    // La pastille et la feuille n'existent pas hors de la coque du téléphone.
    let ordinateur = &css[..css.find("@media (max-width: 860px)").unwrap()];
    assert!(!ordinateur.contains(".space-pill"));
}

/// Une ligne de tâche passe à la ligne quand l'espace, le retard et les
/// boutons ne laissent pas sa place au texte : sans cela, le texte était
/// réduit à une lettre par ligne sur téléphone.
#[tokio::test]
async fn la_ligne_de_tache_passe_a_la_ligne_au_lieu_d_ecraser_le_texte() {
    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    let rule = |sel: &str| {
        let at = css.find(&format!("\n{sel} {{")).expect(sel);
        css[at..at + css[at..].find('}').unwrap()].to_string()
    };
    assert!(rule(".task").contains("flex-wrap: wrap"));
    assert!(rule(".task-title").contains("flex: 1 1 14em"));
}

/// Socle des widgets : la carte est un conteneur, l'en-tête et les lignes de
/// Notes et de Fichiers se resserrent selon sa largeur, et seuls les `li`
/// marqués `data-fit` peuvent être retirés par `fit()`.
#[tokio::test]
async fn les_widgets_se_resserrent_selon_la_largeur_de_leur_carte() {
    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    assert!(css.contains("container: dw / inline-size"));
    for seuil in [420, 300, 200] {
        assert!(css.contains(&format!("@container dw (max-width: {seuil}px)")));
    }
    assert!(css.contains("flex: 1 1 8ch"));

    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let created = alice.post("/notes", &[]).await;
    let id = crate::common::note_id(&created);
    alice
        .post(
            &format!("/notes/{id}"),
            &[("title", "Une note"), ("body_md", "")],
        )
        .await;
    alice.upload("a.txt", b"contenu").await;
    let notes = alice.get_fragment("/widgets/notes?w=2&h=2").await.body;
    assert!(notes.contains("data-fit role") && notes.contains("row-date"));
    // Le type du fichier et sa date sont deux éléments : le premier s'efface seul.
    let files = alice.get_fragment("/widgets/files?w=2&h=2").await.body;
    assert!(
        files.contains("data-fit role") && files.contains("row-kind") && files.contains("row-date")
    );
}

/// Étape 3 : une tâche tient sur une ligne (titre sur 2 lignes au plus, le
/// retard sous le titre), « en cours » passe sous le titre en étroit, et à une
/// rangée le widget Tâches ne montre ni compteur ni bouton d'espace.
#[tokio::test]
async fn les_widgets_courses_et_taches_se_resserrent() {
    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    for needle in [
        "-webkit-line-clamp: 2",
        ".dw.h1 #w-tasks .widget-count",
        ".dw.h1 #w-tasks .task-space",
        ".dw .task-main",
        ".dw .course .live",
    ] {
        assert!(css.contains(needle), "{needle}");
    }

    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.post("/tasks", &[("title", "Une tâche")]).await;
    let tasks = alice.get_fragment("/widgets/tasks?w=1&h=1").await.body;
    assert!(tasks.contains("task-main") && tasks.contains("Une tâche"));
    assert!(tasks.contains("task-add"));
}

/// Ordinateur : la date fait le titre, puis la semaine, son tracé et les chiffres de chaque jour ; sans rien de
/// prévu, une phrase seule.
#[tokio::test]
async fn l_entete_montre_la_date_puis_la_semaine() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    let page = alice.get("/").await.body;
    let tete = between(&page, "dash-head\">", "</header>").expect("en-tête");
    assert!(
        tete.replace("&#39;", "'").contains("Pas encore d'agenda")
            && !tete.contains("<svg class=\"courbe-dessin")
    );

    let aujourdhui = dashu::time::paris_date(dashu::time::now()).to_string();
    let ecole = app.space_id(ALICE, "ecole").await.to_string();
    let tache = [
        ("title", "TP"),
        ("space_id", ecole.as_str()),
        ("due_date", aujourdhui.as_str()),
    ];
    alice.post("/tasks/quick", &tache).await;
    let page = alice.get("/").await.body;
    let tete = between(&page, "dash-head\">", "</header>").expect("en-tête");
    assert!(tete.contains("Ta semaine · le plus chargé"));
    assert!(tete.contains("id=\"courbe-passe-ordi\"") && !tete.contains("style="));
    let jours = between(tete, "class=\"semaine-jours\"", "</nav>").expect("jours");
    assert_eq!(jours.matches("/calendar?view=day&amp;date=").count(), 7);
    assert_eq!(jours.matches("<span>libre</span>").count(), 6);
    assert!(
        jours.contains("class=\"is-today is-plein\"")
            && jours.contains("<span>1\u{a0}tâche</span>")
    );
}

/// États vides : un seul gabarit (icône, phrase courte), et les outils du mode
/// édition passent sur une deuxième ligne en étroit.
#[tokio::test]
async fn les_etats_vides_ont_tous_une_icone_et_les_outils_une_deuxieme_ligne() {
    let css = std::fs::read_to_string("static/css/app.css").unwrap();
    assert!(css.contains(".dash.editing .dw-tools {\n    flex: 1 1 100%;"));

    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    for widget in ["notes", "files", "tasks", "courses", "calendar"] {
        let body = alice
            .get_fragment(&format!("/widgets/{widget}?w=2&h=2"))
            .await
            .body;
        assert!(
            body.contains("<p class=\"empty-state\"><svg"),
            "{widget} : pas d'icône"
        );
    }
}

/// Une tâche d'Alice dans l'espace `space` : (date d'échéance, cochée, en cours).
async fn overview_task(app: &TestApp, space: i64, due: Option<&str>, done: bool, doing: bool) {
    let user = app.user_id(ALICE).await;
    let now = dashu::time::now();
    sqlx::query(
        "INSERT INTO tasks (user_id, space_id, title, due_date, done, doing, done_at, created_at)
         VALUES (?, ?, 'T', ?, ?, ?, ?, 0)",
    )
    .bind(user)
    .bind(space)
    .bind(due)
    .bind(done)
    .bind(doing)
    .bind(done.then_some(now))
    .execute(&app.state.db)
    .await
    .unwrap();
}

/// Les quatre compteurs du fragment, dans l'ordre de la page.
fn overview_counts(body: &str) -> Vec<String> {
    body.match_indices("class=\"stat-n\">")
        .map(|(at, _)| {
            crate::common::between(&body[at..], "class=\"stat-n\">", "<")
                .unwrap()
                .to_string()
        })
        .collect()
}

#[tokio::test]
async fn widget_taches_vue_d_ensemble() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let today = dashu::time::paris_date(dashu::time::now());
    let day = |back: u64| {
        (today - chrono::Days::new(back))
            .format("%Y-%m-%d")
            .to_string()
    };
    let (today_iso, late_iso) = (day(0), day(3));
    let perso = app.space_id(ALICE, "perso").await;
    let ecole = app.space_id(ALICE, "ecole").await;

    // Sans tâche : quatre zéros, des liens vers le Kanban.
    let empty = alice.get_fragment("/widgets/tasks-overview?w=1&h=1").await;
    assert_eq!(empty.status, StatusCode::OK);
    assert_eq!(overview_counts(&empty.body), ["0", "0", "0", "0"]);
    assert!(empty.body.contains("href=\"/tasks?filtre=retard\""));

    // École : 2 en retard, 1 pour aujourd'hui, 1 en cours, 1 faite ;
    // une tâche sans date et une faite il y a un mois ne comptent pas.
    overview_task(&app, ecole, Some(&late_iso), false, false).await;
    overview_task(&app, ecole, Some(&late_iso), false, true).await;
    overview_task(&app, ecole, Some(&today_iso), false, false).await;
    overview_task(&app, ecole, None, false, true).await;
    overview_task(&app, ecole, None, true, false).await;
    sqlx::query(
        "INSERT INTO tasks (user_id, space_id, title, done, done_at, created_at)
         VALUES (?, ?, 'Vieille', 1, ?, 0)",
    )
    .bind(app.user_id(ALICE).await)
    .bind(ecole)
    .bind(dashu::time::now() - 30 * 24 * 3600)
    .execute(&app.state.db)
    .await
    .unwrap();
    // Perso réunit les espaces : ici, la tâche de Perso s'ajoute.
    overview_task(&app, perso, Some(&late_iso), false, false).await;

    let counts = |body: &str| overview_counts(body);
    let all = alice.get_fragment("/widgets/tasks-overview").await;
    assert_eq!(counts(&all.body), ["3", "1", "2", "1"]);
    // Dans École seulement, celle de Perso n'y est plus.
    alice.post("/space", &[("slug", "ecole")]).await;
    let ecole_only = alice.get_fragment("/widgets/tasks-overview").await;
    assert_eq!(counts(&ecole_only.body), ["2", "1", "2", "1"]);
    alice.post("/space", &[("slug", "entreprise")]).await;
    let entreprise = alice.get_fragment("/widgets/tasks-overview").await;
    assert_eq!(counts(&entreprise.body), ["0", "0", "0", "0"]);

    // Un espace dans la corbeille ne compte plus nulle part.
    alice.post("/space", &[("slug", "perso")]).await;
    sqlx::query("UPDATE spaces SET deleted_at = 1 WHERE id = ?")
        .bind(ecole)
        .execute(&app.state.db)
        .await
        .unwrap();
    let trashed = alice.get_fragment("/widgets/tasks-overview").await;
    assert_eq!(counts(&trashed.body), ["1", "0", "0", "0"]);

    // Un autre compte ne voit pas les tâches d'Alice.
    let mut bob = app.logged_in(BOB).await;
    let theirs = bob.get_fragment("/widgets/tasks-overview").await;
    assert_eq!(counts(&theirs.body), ["0", "0", "0", "0"]);
}

#[tokio::test]
async fn widget_taches_vue_d_ensemble_suit_le_module_taches() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let proposed = |body: &str| body.contains("data-dash-option data-kind=\"tasks-overview\"");

    // Au catalogue seulement : la disposition par défaut ne change pas.
    let page = alice.get("/").await;
    assert!(proposed(&page.body));
    assert_eq!(widgets(&page.body).len(), 3);
    alice
        .post(
            "/dashboard/layout",
            &[("layout", "tasks-overview:1x1,notes:2x1")],
        )
        .await;
    let page = alice.get("/").await;
    assert_eq!(
        widgets(&page.body),
        layout(&[("tasks-overview", "w1 h1"), ("notes", "w2 h1")])
    );

    // Tâches coupé : ni catalogue, ni page, ni fragment ; la disposition reste.
    alice.post("/settings/modules/tasks", &[]).await;
    let page = alice.get("/").await;
    assert!(!proposed(&page.body));
    assert_eq!(widgets(&page.body), layout(&[("notes", "w2 h1")]));
    let gone = alice.get_fragment("/widgets/tasks-overview").await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);

    // Réactivé : il revient là où il était.
    alice
        .post("/settings/modules/tasks", &[("actif", "1")])
        .await;
    let page = alice.get("/").await;
    assert_eq!(widgets(&page.body)[0].0, "tasks-overview");
    assert_eq!(
        alice.get_fragment("/widgets/tasks-overview").await.status,
        StatusCode::OK
    );
}
// ---------------------------------------------------------------------
// Widget « Conversions »
// ---------------------------------------------------------------------

/// Une tâche de conversion du compte `user` dans l'espace `space`, mise à
/// jour à l'instant.
async fn job(app: &TestApp, user: i64, space: i64, name: &str, status: &str, progress: i64) {
    sqlx::query(
        "INSERT INTO jobs (user_id, space_id, kind, source_name, source_size, status, progress, error, created_at, updated_at)
         VALUES (?, ?, 'convert', ?, 10, ?, ?, CASE WHEN ? = 'failed' THEN 'Fichier illisible.' END, strftime('%s','now'), strftime('%s','now'))",
    )
    .bind(user)
    .bind(space)
    .bind(name)
    .bind(status)
    .bind(progress)
    .bind(status)
    .execute(&app.state.db)
    .await
    .expect("tâche");
}

fn picks_conversions(body: &str) -> bool {
    body.contains("data-dash-pick data-kind=\"conversions\"")
}

#[tokio::test]
async fn widget_conversions_contenu_et_espaces() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let user = app.user_id(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let entreprise = app.space_id(ALICE, "entreprise").await;
    job(&app, user, ecole, "cours.mov", "running", 47).await;
    job(&app, user, ecole, "rapport.docx", "done", 100).await;
    job(&app, user, entreprise, "devis.pdf", "failed", 0).await;

    // Catalogue seulement : la disposition par défaut ne change pas.
    let page = alice.get("/").await;
    assert!(picks_conversions(&page.body));
    assert!(!widgets(&page.body).iter().any(|(k, _)| k == "conversions"));

    // Perso réunit tous les espaces : en cours, prête, en échec.
    let perso = alice.get_fragment("/widgets/conversions?w=2&h=2").await;
    assert_eq!(perso.status, StatusCode::OK);
    for text in [
        "cours.mov",
        "47 %",
        "rapport.docx",
        "Prêt",
        "devis.pdf",
        "Fichier illisible.",
    ] {
        assert!(perso.body.contains(text), "{text} : {}", perso.body);
    }
    // Sortie absente : pas de taille inventée.
    assert!(!perso.body.contains("0 o"), "{}", perso.body);
    // Une tâche en cours : le fragment se redemande tout seul, à sa taille.
    let start = perso
        .body
        .find("hx-get=\"/widgets/conversions?w=2&amp;h=2&amp;v=")
        .expect("redemande avec l'empreinte")
        + "hx-get=\"".len();
    let redemande = perso.body[start..]
        .split('"')
        .next()
        .unwrap()
        .replace("&amp;", "&");
    // Rien n'a changé depuis : 204, le widget reste tel quel.
    let rien = alice.get_fragment(&redemande).await;
    assert_eq!(rien.status, StatusCode::NO_CONTENT);

    // Un espace précis ne montre que les siennes.
    let ecole_only = alice
        .get_fragment("/e/ecole/widgets/conversions?w=2&h=2")
        .await;
    assert!(ecole_only.body.contains("cours.mov") && !ecole_only.body.contains("devis.pdf"));

    // La taille borne le nombre de lignes.
    let one = alice
        .get_fragment("/e/perso/widgets/conversions?w=1&h=1")
        .await;
    assert_eq!(one.body.matches("<li").count(), 1);
    // Celle qui tourne passe devant les plus récentes.
    assert!(one.body.contains("cours.mov"));

    // Sans rien : l'état vide, et pas de redemande.
    let mut bob = app.logged_in(BOB).await;
    let vide = bob.get_fragment("/widgets/conversions?w=2&h=1").await;
    assert!(vide.body.contains("Aucune conversion"));
    assert!(!vide.body.contains("hx-trigger"));
}

#[tokio::test]
async fn widget_conversions_module_coupe() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice
        .post(
            "/dashboard/layout",
            &[("layout", "conversions:2x1,notes:2x1")],
        )
        .await;
    assert!(
        widgets(&alice.get("/").await.body)
            .iter()
            .any(|(k, _)| k == "conversions")
    );

    alice.post("/settings/modules/tools", &[]).await;
    let page = alice.get("/").await;
    assert!(!picks_conversions(&page.body));
    assert!(!widgets(&page.body).iter().any(|(k, _)| k == "conversions"));
    assert_eq!(
        alice.get_fragment("/widgets/conversions").await.status,
        StatusCode::NOT_FOUND
    );

    // La disposition enregistrée est gardée : le widget revient avec le module.
    alice
        .post("/settings/modules/tools", &[("actif", "1")])
        .await;
    assert!(
        widgets(&alice.get("/").await.body)
            .iter()
            .any(|(k, _)| k == "conversions")
    );
    assert_eq!(
        alice.get_fragment("/widgets/conversions").await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn widget_conversions_absent_sans_service() {
    let app = TestApp::without_files().await;
    let mut alice = app.logged_in(ALICE).await;
    assert!(!picks_conversions(&alice.get("/").await.body));
    assert_eq!(
        alice.get_fragment("/widgets/conversions").await.status,
        StatusCode::NOT_FOUND
    );
}

/// Un lien de partage de `file` créé par `user`, valable `secs` secondes.
async fn share_link(app: &TestApp, user: i64, file: i64, secs: i64, revoked: bool) {
    let now = dashu::time::now();
    sqlx::query(
        "INSERT INTO share_links (user_id, file_id, token_hash, expires_at, revoked_at, created_at)
         VALUES (?, ?, ?, ?, ?, 0)",
    )
    .bind(user)
    .bind(file)
    .bind(format!("hash-{file}-{secs}-{revoked}"))
    .bind(now + secs)
    .bind(revoked.then_some(now))
    .execute(&app.state.db)
    .await
    .unwrap();
}

async fn file_id(app: &TestApp, name: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM files WHERE name = ?")
        .bind(name)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn widget_partages_actifs() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let uid = app.user_id(ALICE).await;

    // Sans lien : l'état vide, avec un lien vers les fichiers.
    let empty = alice.get_fragment("/widgets/shares?w=2&h=1").await;
    assert_eq!(empty.status, StatusCode::OK);
    assert!(empty.body.contains("Aucun lien de partage actif") && empty.body.contains("/files\""));

    for name in ["tard.txt", "tot.txt", "expire.txt", "revoque.txt"] {
        alice.upload(name, b"x").await;
    }
    share_link(&app, uid, file_id(&app, "tard.txt").await, 3 * 86400, false).await;
    share_link(&app, uid, file_id(&app, "tot.txt").await, 2 * 3600, false).await;
    share_link(&app, uid, file_id(&app, "expire.txt").await, -60, false).await;
    share_link(&app, uid, file_id(&app, "revoque.txt").await, 3600, true).await;

    // Valables seulement, la plus proche échéance d'abord, avec l'échéance.
    let page = alice.get_fragment("/widgets/shares?w=2&h=2").await;
    let (tot, tard) = (
        page.body.find("tot.txt").unwrap(),
        page.body.find("tard.txt").unwrap(),
    );
    assert!(tot < tard);
    assert!(page.body.contains("dans 2 h") && page.body.contains("dans 3 jours"));
    assert!(!page.body.contains("expire.txt") && !page.body.contains("revoque.txt"));
    // 2×1 : deux lignes sur quatre, le compteur dit le reste.
    share_link(&app, uid, file_id(&app, "tard.txt").await, 5 * 86400, false).await;
    share_link(&app, uid, file_id(&app, "tot.txt").await, 6 * 86400, false).await;
    let small = alice.get_fragment("/widgets/shares?w=1&h=1").await;
    assert_eq!(small.body.matches("class=\"note-link-title\"").count(), 1);
    assert!(small.body.contains("4 liens actifs"));

    // Dans un espace : seuls les fichiers de cet espace ; le lien d'un
    // fichier de Perso n'est pas dans École.
    alice.post("/space", &[("slug", "ecole")]).await;
    let ecole = alice.get_fragment("/widgets/shares?w=2&h=2").await;
    assert!(
        ecole
            .body
            .contains("Aucun lien de partage actif dans cet espace")
    );

    // Un autre compte ne voit pas ceux d'Alice.
    let mut bob = app.logged_in(BOB).await;
    let theirs = bob.get_fragment("/widgets/shares?w=2&h=2").await;
    assert!(!theirs.body.contains("tot.txt") && theirs.body.contains("Aucun lien"));
}

#[tokio::test]
async fn widget_partages_actifs_suit_les_modules_et_les_fichiers() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let proposed = |body: &str| body.contains("data-dash-option data-kind=\"shares\"");

    // Au catalogue seulement : la disposition par défaut ne change pas.
    let page = alice.get("/").await;
    assert!(proposed(&page.body));
    assert_eq!(widgets(&page.body).len(), 3);
    alice
        .post("/dashboard/layout", &[("layout", "shares:2x1,notes:2x1")])
        .await;
    assert_eq!(
        widgets(&alice.get("/").await.body),
        layout(&[("shares", "w2 h1"), ("notes", "w2 h1")])
    );

    // Fichiers coupé : ni catalogue, ni page, fragment en 404 ; il revient.
    alice.post("/settings/modules/files", &[]).await;
    let page = alice.get("/").await;
    assert!(!proposed(&page.body));
    assert_eq!(widgets(&page.body), layout(&[("notes", "w2 h1")]));
    assert_eq!(
        alice.get_fragment("/widgets/shares").await.status,
        StatusCode::NOT_FOUND
    );
    alice
        .post("/settings/modules/files", &[("actif", "1")])
        .await;
    assert_eq!(widgets(&alice.get("/").await.body)[0].0, "shares");

    // Fichiers non activés sur le serveur : absent partout.
    let app = TestApp::without_files().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/").await;
    assert!(!proposed(&page.body));
    alice
        .post("/dashboard/layout", &[("layout", "shares:2x1,notes:2x1")])
        .await;
    assert_eq!(
        widgets(&alice.get("/").await.body),
        layout(&[("notes", "w2 h1")])
    );
}

#[tokio::test]
async fn widget_note_rapide() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    // Les espaces de Bob n'existent qu'après sa première connexion.
    let _bob = app.logged_in(BOB).await;
    let count = |title: &'static str| {
        let app = &app;
        async move {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM notes WHERE title = ?")
                .bind(title)
                .fetch_one(&app.state.db)
                .await
                .unwrap()
        }
    };

    // Le champ porte son libellé ; Perso propose le choix de l'espace.
    let form = alice.get_fragment("/widgets/quick-note?w=2&h=1").await;
    assert_eq!(form.status, StatusCode::OK);
    assert!(
        form.body
            .contains("aria-label=\"Titre de la nouvelle note\"")
    );
    assert!(form.body.contains("data-set-space"));

    // Création dans l'espace choisi : confirmation avec le lien de la note.
    let made = alice
        .post(
            "/widgets/quick-note",
            &[
                ("title", "  Idée du soir "),
                ("space_id", &ecole.to_string()),
            ],
        )
        .await;
    assert_eq!(made.status, StatusCode::OK);
    let id = app.note_by_title("Idée du soir").await;
    assert!(made.body.contains(&format!("href=\"/notes/{id}\"")));
    assert!(made.body.contains("Note rangée dans École."));
    let space: i64 = sqlx::query_scalar("SELECT space_id FROM notes WHERE id = ?")
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(space, ecole);

    // Titre vide : rien n'est créé. Espace d'un autre compte : 404.
    let notes = |t: &'static str| count(t);
    alice.post("/widgets/quick-note", &[("title", "   ")]).await;
    assert_eq!(notes("").await, 0);
    let bob_space = app.space_id(BOB, "perso").await;
    let foreign = alice
        .post(
            "/widgets/quick-note",
            &[("title", "Piratée"), ("space_id", &bob_space.to_string())],
        )
        .await;
    assert_eq!(foreign.status, StatusCode::NOT_FOUND);
    assert_eq!(count("Piratée").await, 0);

    // Dans un espace précis : pas de choix d'espace, la note y va.
    alice.post("/space", &[("slug", "ecole")]).await;
    let one = alice.get_fragment("/widgets/quick-note?w=2&h=1").await;
    assert!(!one.body.contains("data-set-space"));
    alice.post("/widgets/quick-note", &[("title", "Ici")]).await;
    let here: i64 = sqlx::query_scalar("SELECT space_id FROM notes WHERE id = ?")
        .bind(app.note_by_title("Ici").await)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(here, ecole);
}

#[tokio::test]
async fn widget_note_rapide_suit_le_module_notes() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let proposed = |body: &str| body.contains("data-dash-option data-kind=\"quick-note\"");

    let page = alice.get("/").await;
    // Proposé, mais absent de la grille d'un compte neuf.
    assert!(proposed(&page.body));
    assert_eq!(widgets(&page.body).len(), 3);
    alice
        .post(
            "/dashboard/layout",
            &[("layout", "quick-note:2x1,tasks:2x1")],
        )
        .await;
    assert_eq!(
        widgets(&alice.get("/").await.body),
        layout(&[("quick-note", "w2 h1"), ("tasks", "w2 h1")])
    );

    // Notes coupé : ni catalogue, ni page, ni fragment, ni écriture.
    alice.post("/settings/modules/notes", &[]).await;
    let page = alice.get("/").await;
    assert!(!proposed(&page.body));
    assert_eq!(widgets(&page.body), layout(&[("tasks", "w2 h1")]));
    assert_eq!(
        alice.get_fragment("/widgets/quick-note").await.status,
        StatusCode::NOT_FOUND
    );
    let refused = alice.post("/widgets/quick-note", &[("title", "Non")]).await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND);

    alice
        .post("/settings/modules/notes", &[("actif", "1")])
        .await;
    assert_eq!(widgets(&alice.get("/").await.body)[0].0, "quick-note");
}
