//! « Aujourd'hui », l'Accueil du téléphone (src/dashboard/jour.rs) : le cours en
//! tête et sa note, la journée, « À faire », et la place laissée aux widgets
//! réglés.

use crate::common::{ALICE, BOB, Client, TestApp, between, note_id};
use crate::moment::empreinte;
use axum::http::{Method, StatusCode};
use dashu::time;

/// Un cours dans l'agenda iCal d'Alice, `debut` et `fin` en secondes depuis maintenant.
/// Un cours en cours reste dans la journée de Paris : sans cela, vers minuit, il tombe sur deux jours.
async fn cours(app: &TestApp, slug: &str, titre: &str, debut: i64, fin: i64) -> i64 {
    let now = time::now();
    let minuit = time::day_start(time::paris_date(now));
    let (debut, fin) = if debut <= 0 && fin > 0 {
        (
            debut.max(minuit - now),
            fin.min(time::day_start(time::paris_date(now) + chrono::Days::new(1)) - now),
        )
    } else {
        (debut, fin)
    };
    let source = sqlx::query(
        "INSERT INTO calendar_sources (user_id, space_id, name, ical_url, created_at)
         VALUES (?, ?, 'École', 'http://127.0.0.1:1/a.ics', ?)",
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
    .bind(titre)
    .bind(now + debut)
    .bind(now + fin)
    .execute(&app.state.db)
    .await
    .unwrap();
    now + debut
}

async fn notes(app: &TestApp) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM notes")
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn jour(client: &mut Client) -> String {
    let r = client.get_fragment("/widgets/aujourdhui").await;
    assert_eq!(r.status, StatusCode::OK);
    // askama écrit les apostrophes des valeurs « &#39; ».
    r.body.replace("&#39;", "'")
}

async fn tache(app: &TestApp, titre: &str, jours: Option<i64>) {
    let due = jours.map(|n| {
        (time::paris_date(time::now()) + chrono::Duration::days(n))
            .format("%Y-%m-%d")
            .to_string()
    });
    sqlx::query(
        "INSERT INTO tasks (user_id, space_id, title, due_date, created_at) VALUES (?, ?, ?, ?, 0)",
    )
    .bind(app.user_id(ALICE).await)
    .bind(app.space_id(ALICE, "ecole").await)
    .bind(titre)
    .bind(due)
    .execute(&app.state.db)
    .await
    .unwrap();
}

/// L'ordre des widgets d'une grille.
fn ordre(corps: &str) -> Vec<String> {
    corps
        .split(r#"class="card widget dw "#)
        .skip(1)
        .map(|w| {
            between(w, r#"data-kind=""#, "\"")
                .expect("type")
                .to_string()
        })
        .collect()
}

#[tokio::test]
async fn le_telephone_et_l_ordinateur_ont_chacun_leur_disposition() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let jour_visible = r#"<div id="jour" class="jour">"#;
    let sa_grille = r#"hx-get="/dashboard/grid?ecran=tel""#;
    alice.get("/e/ecole/").await;
    alice
        .post("/dashboard/layout", &[("layout", "notes:2x1,tasks:2x2")])
        .await;

    // Un ordinateur réglé ne change rien au téléphone, qui part de sa copie.
    let page = alice.get("/e/ecole/").await.body;
    assert!(page.contains(jour_visible) && !page.contains(sa_grille));
    assert_eq!(ordre(&page), ["notes", "tasks"]);
    let copie = alice.get_fragment("/dashboard/grid?ecran=tel").await.body;
    assert!(copie.contains(r#"data-ecran="tel""#));
    assert_eq!(ordre(&copie), ["notes", "tasks"]);

    // Régler le téléphone ne touche pas l'ordinateur, ni l'inverse.
    let regle = [("layout", "tasks:2x2"), ("ecran", "tel")];
    let r = alice.post("/dashboard/layout", &regle).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let page = alice.get("/e/ecole/").await.body;
    assert!(!page.contains(jour_visible) && page.contains(sa_grille));
    assert_eq!(ordre(&page), ["notes", "tasks"]);
    alice
        .post("/dashboard/layout", &[("layout", "files:2x1")])
        .await;
    let tel = alice.get_fragment("/dashboard/grid?ecran=tel").await.body;
    assert_eq!(ordre(&tel), ["tasks"]);
    // Propre à l'espace.
    assert!(alice.get("/e/perso/").await.body.contains(jour_visible));

    // Tout retiré reste vide ; « Revenir à Aujourd'hui » vide le réglage.
    alice.get("/e/ecole/").await;
    let vide = [("layout", ""), ("empty", "1"), ("ecran", "tel")];
    alice.post("/dashboard/layout", &vide).await;
    assert!(alice.get("/e/ecole/").await.body.contains(sa_grille));
    let retour = [("layout", ""), ("ecran", "tel")];
    alice.post("/dashboard/layout", &retour).await;
    let page = alice.get("/e/ecole/").await.body;
    assert!(page.contains(jour_visible));
    assert_eq!(ordre(&page), ["files"]);
}

#[tokio::test]
async fn chacun_son_accueil_dans_un_espace_partage() {
    use dashu::dashboard::layout::{self, Ecran};
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let slug = app.share_space(ALICE, "ecole", BOB).await;
    let chez_bob = format!("/e/{slug}/");
    let tel = "/dashboard/grid?ecran=tel";
    let jour_visible = r#"<div id="jour" class="jour">"#;

    // Alice règle ses deux écrans. Bob n'a rien réglé : la disposition de
    // l'espace sur ordinateur, « Aujourd'hui » sur téléphone.
    alice.get("/e/ecole/").await;
    for (disposition, ecran) in [("notes:2x1,tasks:2x2", "ordi"), ("files:2x1", "tel")] {
        let form = [("layout", disposition), ("ecran", ecran)];
        alice.post("/dashboard/layout", &form).await;
    }
    let page = bob.get(&chez_bob).await.body;
    assert_eq!(ordre(&page), ["notes", "tasks"]);
    assert!(page.contains(jour_visible));
    assert_eq!(ordre(&bob.get_fragment(tel).await.body), ["notes", "tasks"]);

    // Bob règle les siens : ceux d'Alice ne bougent pas, ni l'inverse.
    for (disposition, ecran) in [("tasks:1x1", "ordi"), ("notes:1x1", "tel")] {
        let form = [("layout", disposition), ("ecran", ecran)];
        let r = bob.post("/dashboard/layout", &form).await;
        assert_eq!(r.status, StatusCode::NO_CONTENT);
    }
    let page = bob.get(&chez_bob).await.body;
    assert_eq!(ordre(&page), ["tasks"]);
    assert!(!page.contains(jour_visible));
    assert_eq!(ordre(&bob.get_fragment(tel).await.body), ["notes"]);
    assert_eq!(
        ordre(&alice.get("/e/ecole/").await.body),
        ["notes", "tasks"]
    );
    assert_eq!(ordre(&alice.get_fragment(tel).await.body), ["files"]);
    alice
        .post("/dashboard/layout", &[("layout", "files:1x1")])
        .await;
    assert_eq!(ordre(&bob.get(&chez_bob).await.body), ["tasks"]);

    // « Disposition par défaut » : celle de Survol, pas celle d'Alice.
    bob.post("/dashboard/layout", &[("layout", "")]).await;
    assert_eq!(
        ordre(&bob.get(&chez_bob).await.body),
        ["notes", "month", "files"]
    );
    let retour = [("layout", ""), ("ecran", "tel")];
    bob.post("/dashboard/layout", &retour).await;
    assert!(bob.get(&chez_bob).await.body.contains(jour_visible));

    // Parti puis revenu : rien n'est resté.
    let (ecole, bob_id) = (app.space_id(ALICE, "ecole").await, app.user_id(BOB).await);
    sqlx::query("DELETE FROM space_members WHERE space_id = ? AND user_id = ?")
        .bind(ecole)
        .bind(bob_id)
        .execute(&app.state.db)
        .await
        .unwrap();
    app.share_space(ALICE, "ecole", BOB).await;
    assert_eq!(ordre(&bob.get(&chez_bob).await.body), ["files"]);

    // Un espace où il n'est pas : rien n'est écrit.
    let perso = app.space_id(ALICE, "perso").await;
    let widgets = layout::parse("notes:2x1").unwrap();
    for ecran in [Ecran::Ordi, Ecran::Tel] {
        layout::save(&app.state.db, bob_id, perso, ecran, Some(&widgets))
            .await
            .unwrap();
    }
    let lu: (Option<String>, Option<String>) =
        sqlx::query_as("SELECT dashboard, dashboard_tel FROM spaces WHERE id = ?")
            .bind(perso)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    // La grille de l'espace d'Alice, posée à sa création : celle de Bob n'y touche pas.
    assert_eq!(
        lu,
        (Some("notes:2x2,month:2x2,files:4x1".to_string()), None)
    );
}

#[tokio::test]
async fn la_note_du_cours_se_cree_une_seule_fois_dans_l_espace_du_cours() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let debut = cours(&app, "ecole", "RESEAUX - MARTIN P.", -60, 60).await;

    // Depuis Perso, qui réunit les espaces : le cours en cours est en tête.
    alice.get("/e/perso/").await;
    let page = jour(&mut alice).await;
    assert!(page.contains("jour-tete is-now") && page.contains("En cours · jusqu'à"));
    assert!(page.contains("Prendre des notes") && page.contains("B204"));

    let ecole = app.space_id(ALICE, "ecole").await;
    let (espace, debut_s) = (ecole.to_string(), debut.to_string());
    let titre = empreinte("RESEAUX - MARTIN P.");
    let form = [
        ("espace", espace.as_str()),
        ("debut", debut_s.as_str()),
        ("empreinte", titre.as_str()),
    ];
    // Deux touchers en même temps, depuis deux onglets du même compte.
    let mut double = app.logged_in(ALICE).await;
    let (un, deux) = tokio::join!(
        alice.post("/widgets/aujourdhui/note", &form),
        double.post("/widgets/aujourdhui/note", &form)
    );
    assert_eq!(un.status, StatusCode::SEE_OTHER);
    assert_eq!(notes(&app).await, 1);
    let id = note_id(&un);
    assert_eq!(note_id(&deux), id);
    let jour_du_cours = time::paris_date(debut);
    let (titre, _) = app.note_text(id).await;
    assert_eq!(
        titre,
        format!(
            "RESEAUX – {}",
            time::date_long(jour_du_cours).split_once(' ').unwrap().1
        )
    );
    let espace_de_la_note: i64 = sqlx::query_scalar("SELECT space_id FROM notes")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(espace_de_la_note, ecole);

    // La page mène maintenant à la note.
    alice.get("/e/perso/").await;
    let page = jour(&mut alice).await;
    assert!(
        page.contains(&format!(r#"href="/notes/{id}?ecrire=1""#))
            && page.contains("Ouvrir ma note")
    );
}

#[tokio::test]
async fn une_note_de_cours_demande_un_vrai_cours_du_compte() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let debut = cours(&app, "ecole", "RESEAUX", -60, 60).await.to_string();
    let espace = app.space_id(ALICE, "ecole").await.to_string();
    let (autre_titre, titre) = (empreinte("Autre chose"), empreinte("RESEAUX"));
    let form = |empreinte| {
        [
            ("espace", espace.as_str()),
            ("debut", debut.as_str()),
            ("empreinte", empreinte),
        ]
    };

    let invente = alice
        .post("/widgets/aujourdhui/note", &form(&autre_titre))
        .await;
    assert_eq!(invente.status, StatusCode::NOT_FOUND);
    let mut bob = app.logged_in(BOB).await;
    let autre = bob.post("/widgets/aujourdhui/note", &form(&titre)).await;
    assert_eq!(autre.status, StatusCode::NOT_FOUND);
    let sans_jeton = alice
        .post_without_csrf("/widgets/aujourdhui/note", &form(&titre))
        .await;
    assert_eq!(sans_jeton.status, StatusCode::FORBIDDEN);
    assert_eq!(notes(&app).await, 0);
}

#[tokio::test]
async fn sans_cours_l_etat_dit_quoi_faire() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    // Compte neuf : « Pour commencer », au-dessus, le propose déjà. Une seule fois à l'écran.
    let accueil = alice.get("/e/perso/").await.body;
    assert!(accueil.contains("Pour commencer") && accueil.contains("Ajoute ton agenda"));
    let vide = jour(&mut alice).await;
    assert!(!vide.contains("Ajoute ton agenda"));
    assert!(vide.contains("Rien à faire cette semaine."));

    // « Pour commencer » fermé : « Aujourd'hui » le dit à son tour.
    alice.post("/visite", &[]).await;
    let vide = jour(&mut alice).await;
    assert!(vide.contains("Ajoute ton agenda") && vide.contains("/calendar/ajouter"));

    // Vacances : le prochain cours, avec son jour.
    let debut = cours(&app, "ecole", "RESEAUX", 10 * 86_400, 10 * 86_400 + 3600).await;
    let vacances = jour(&mut alice).await;
    assert!(vacances.contains("Rien de prévu aujourd'hui"));
    assert!(vacances.contains(&format!("{} · ", time::date_short(time::paris_date(debut)))));
}

#[tokio::test]
async fn la_liste_ne_redit_pas_la_carte_et_replie_ce_qui_est_fini() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.get("/e/ecole/").await;
    cours(&app, "ecole", "RESEAUX", -60, 60).await;
    // Seul, déjà dans la carte : aucune liste.
    let page = jour(&mut alice).await;
    assert!(!page.contains("jour-ligne") && !page.contains("jour-finis"));

    // Un autre en même temps, et un qui vient de finir (commencé hier : aucune heure à éviter).
    let minuit = time::day_start(time::paris_date(time::now())) - time::now();
    cours(&app, "ecole", "CEJM", -120, 60).await;
    cours(&app, "ecole", "MATHS", minuit - 3600, 0).await;
    let page = jour(&mut alice).await;
    let fois = |page: &str, nom: &str| page.matches(&format!("{nom}</")).count();
    for nom in ["RESEAUX", "CEJM", "MATHS"] {
        assert_eq!(fois(&page, nom), 1, "{nom}");
    }
    let (carte, suite) = page.split_once("Ta journée").expect("la suite");
    let (suite, finis) = suite.split_once("<details").expect("les cours finis");
    assert_eq!(fois(carte, "RESEAUX") + fois(suite, "RESEAUX"), 1);
    assert!(suite.contains("en cours · B204"));
    assert!(finis.contains("1 cours terminé<") && fois(finis, "MATHS") == 1);
    assert!(finis.starts_with(r#" class="jour-finis">"#), "replié");

    // Rien d'autre aujourd'hui : le premier cours d'après, sous son jour.
    sqlx::query("DELETE FROM calendar_events WHERE title = 'CEJM'")
        .execute(&app.state.db)
        .await
        .unwrap();
    let debut = cours(&app, "ecole", "ANGLAIS", 9 * 86_400, 9 * 86_400 + 60).await;
    let page = jour(&mut alice).await;
    assert!(page.contains(&time::date_short(time::paris_date(debut))));
    assert_eq!(fois(&page, "ANGLAIS"), 1);
    assert!(page.contains("1 cours terminé aujourd'hui<") && !page.contains("Ta journée"));
}

#[tokio::test]
async fn a_rendre_est_trie_sans_les_taches_sans_date() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    for (titre, jours) in [
        ("Exposé", Some(4)),
        ("QCM", Some(1)),
        ("TP SQL", Some(0)),
        ("Fiche E5", Some(-1)),
        ("Sans date", None),
        ("Plus tard", Some(20)),
    ] {
        tache(&app, titre, jours).await;
    }
    alice.get("/e/ecole/").await;
    let page = jour(&mut alice).await;
    let rang = |texte: &str| page.find(&format!(r#"task-text">{texte}<"#));
    let ordre: Vec<_> = ["Fiche E5", "TP SQL", "QCM", "Exposé"].map(rang).into();
    assert!(ordre.iter().all(Option::is_some) && ordre.is_sorted());
    assert!(rang("Sans date").is_none() && rang("Plus tard").is_none());
    assert!(page.contains("en retard · hier") && page.contains("demain"));

    // Cocher rend la section ; en retard et aujourd'hui faits : l'aile le dit.
    let mut section = page;
    for _ in 0..2 {
        assert!(!section.contains("C'est tout pour aujourd'hui."));
        let id = between(&section, r#"hx-post="/tasks/"#, "/toggle?vue=jour").expect("case");
        section = alice
            .post(&format!("/tasks/{id}/toggle?vue=jour"), &[])
            .await
            .body;
        assert!(section.contains(r#"id="jour-taches""#));
    }
    assert!(section.contains("C'est tout pour aujourd'hui."));
}

#[tokio::test]
async fn la_connexion_s_ouvre_sur_le_ciel_de_l_heure() {
    let app = TestApp::new().await;
    let page = app.client().get("/login").await;
    assert!(page.body.contains(r#"class="erreur-ciel" data-ciel=""#));
}

#[tokio::test]
async fn la_courbe_de_la_semaine_dit_les_chiffres_de_chaque_jour() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.get("/e/ecole/").await;
    // Sans agenda ni tâche : pas de courbe plate au-dessus de « Ajoute ton agenda ».
    assert!(!jour(&mut alice).await.contains(r#"class="courbe""#));
    let semaine = "/e/ecole/calendar?view=week";
    assert!(!alice.get(semaine).await.body.contains("cal-courbe"));

    tache(&app, "TP SQL", Some(0)).await;
    tache(&app, "QCM", Some(0)).await;
    let page = jour(&mut alice).await;
    let courbe = between(&page, r#"class="courbe""#, "</section>").expect("courbe");
    assert_eq!(courbe.matches("/calendar?view=day&amp;date=").count(), 7);
    let aujourdhui = time::paris_date(time::now());
    let date = time::date_long(aujourdhui);
    assert!(courbe.contains(&format!(
        "{}, aujourd'hui\u{a0}: 2\u{a0}tâches à faire",
        &date[1..]
    )));
    assert!(courbe.contains("courbe-aile") && !courbe.contains("style="));

    // Dans l'Agenda : le Jour seulement, le jour choisi marqué et chiffré.
    let iso = aujourdhui.format("%Y-%m-%d");
    let agenda = alice
        .get(&format!("/e/ecole/calendar?view=day&date={iso}"))
        .await
        .body;
    let courbe = between(&agenda, r#"class="courbe""#, "</nav>").expect("courbe de l'Agenda");
    assert!(courbe.contains("2\u{a0}tâches</b>") && courbe.contains("Le plus chargé"));
    assert_eq!(courbe.matches(r#"aria-current="date""#).count(), 1);
    for vue in ["week", "month"] {
        let page = alice.get(&format!("/e/ecole/calendar?view={vue}")).await;
        assert!(!page.body.contains(r#"class="courbe""#), "{vue}");
    }

    // Ordinateur : la courbe sur les colonnes de la Semaine, avec un agenda ou une tâche datée.
    assert!(alice.get(semaine).await.body.contains("cal-courbe"));
    cours(&app, "ecole", "Oral blanc", 0, 3600).await;
    let page = alice.get(semaine).await.body;
    let colonnes = page.matches("class=\"cal-dayhead").count();
    assert!(page.contains(&format!("class=\"cal-courbe cal-courbe-{colonnes}\"")));
    assert!(page.contains(&format!("viewBox=\"0 25 {}00 75\"", colonnes)));
    assert!(page.contains("Ta semaine · le plus chargé"));
}

// ---------------------------------------------------------------- Le rail (ordinateur)

/// Le rail de cette page, chargé comme le fait htmx : `None` si elle n'en a pas.
async fn rail(client: &mut Client, page: &str) -> Option<String> {
    let page = client.get(page).await;
    assert_eq!(page.status, StatusCode::OK);
    let src = between(&page.body, r#"<div id="rail-corps" hx-get=""#, "\"")?
        .replace("&#38;", "&")
        .replace("&amp;", "&");
    let r = client.get_fragment(&src).await;
    assert_eq!(r.status, StatusCode::OK, "{src}");
    assert!(!r.body.contains("style="), "CSP : pas de style en ligne");
    Some(r.body.replace("&#39;", "'"))
}

/// La page d'un moment a déjà ses boutons : le rail ne les répète pas, sauf si son cours est un autre.
#[tokio::test]
async fn a_cote_d_un_moment_le_rail_ne_repete_pas_ses_boutons() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    cours(&app, "ecole", "RESEAUX", -60, 60).await;
    let debut = cours(&app, "ecole", "CEJM", 86_400 * 8, 86_400 * 8 + 60).await;
    let accueil = rail(&mut alice, "/e/ecole/").await.unwrap();
    assert!(accueil.contains("Prendre des notes") && accueil.contains(">Voir le cours</a>"));
    let ici = between(&accueil, r#"<h3 id="rail-now-t""#, "</h3>").unwrap();
    let ici = between(ici, r#"href=""#, "\"")
        .unwrap()
        .replace("&#38;", "&");

    let page = alice.get(&ici).await.body;
    assert_eq!(page.matches(">Prendre des notes</button>").count(), 1);
    let r = rail(&mut alice, &ici).await.unwrap();
    assert!(r.contains("rail-now is-now") && !r.contains("Prendre des notes"));
    assert!(!r.contains(">Voir le cours</a>"));

    // La page d'un autre moment : le rail garde le bouton du cours en cours.
    let espace = app.space_id(ALICE, "ecole").await;
    let autre = format!(
        "/moment?espace={espace}&debut={debut}&empreinte={}",
        &dashu::auth::tokens::hash("CEJM")[..12]
    );
    let r = rail(&mut alice, &autre).await.unwrap();
    assert!(r.contains("Prendre des notes") && r.contains(">Voir le cours</a>"));
}

/// Une note titrée de ce compte, dans cet espace.
async fn note(app: &TestApp, email: &str, slug: &str, titre: &str) -> i64 {
    let jeton = crate::common::token(app, email, "rail").await;
    let corps = serde_json::json!({ "title": titre, "body_md": "Un texte", "space": slug });
    let (statut, note) = app
        .api(Method::POST, "/api/v1/notes", Some(corps), Some(&jeton))
        .await;
    assert_eq!(statut, StatusCode::CREATED, "{note}");
    note["id"].as_i64().unwrap()
}

/// « CEJM – 24 décembre 2026 », à `jours` d'aujourd'hui.
fn titre_de_cours(matiere: &str, jours: i64) -> String {
    let date = time::paris_date(time::now()) + chrono::Duration::days(jours);
    let (_, date) = time::date_long(date)
        .split_once(' ')
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .unwrap();
    format!("{matiere} – {date}")
}

#[tokio::test]
async fn le_rail_suit_la_page_et_manque_aux_autres() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    // Compte neuf : « Pour commencer » suffit.
    assert!(rail(&mut alice, "/e/ecole/").await.is_none());

    cours(&app, "ecole", "RESEAUX - MARTIN P.", -600, 600).await;
    tache(&app, "Fiche E5", Some(-1)).await;
    let accueil = rail(&mut alice, "/e/ecole/").await.expect("rail");
    assert!(accueil.contains("En cours · jusqu'à") && accueil.contains("Prendre des notes"));
    assert!(accueil.contains("data-rail-fil") && accueil.contains(r#"class="rail-bref is-now""#));
    assert!(
        accueil.contains("en retard · hier") && accueil.contains(r#"id="rail-n-dit" hidden>1 "#)
    );
    for page in ["/e/ecole/files?type=notes", "/e/ecole/files"] {
        assert!(rail(&mut alice, page).await.unwrap().contains("Fiche E5"));
    }

    // Tâches sans « À faire », Agenda par jour et sans « Ta journée ».
    cours(&app, "ecole", "CEJM", 86_400 * 9, 86_400 * 9 + 60).await;
    let taches = rail(&mut alice, "/e/ecole/tasks").await.unwrap();
    assert!(!taches.contains("À faire") && !taches.contains("Fiche E5"));
    assert!(taches.contains("CEJM"));
    let agenda = rail(&mut alice, "/e/ecole/calendar").await.unwrap();
    assert!(agenda.contains("À faire cette semaine") && agenda.contains("En retard"));
    assert!(!agenda.contains("CEJM") && !agenda.contains("rail-suite"));
    let page = alice.get("/e/ecole/calendar").await.body;
    assert!(page.contains("data-rail-large"));

    for sans in [
        "/settings",
        "/e/ecole/tools",
        "/plus",
        "/e/ecole/notes/new",
        "/aide",
    ] {
        let page = alice.get(sans).await;
        let page = if page.status == StatusCode::OK {
            page
        } else {
            alice.follow(page).await
        };
        // « Note rapide » mène à la note créée, qui a le sien.
        if sans.ends_with("/new") {
            continue;
        }
        assert!(!page.body.contains(r#"id="rail""#), "{sans}");
    }
    let page = alice.get("/login").await;
    assert!(!page.body.contains(r#"id="rail""#));
}

#[tokio::test]
async fn une_grille_reglee_replie_le_rail_sauf_choix_du_compte() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    tache(&app, "Fiche E5", Some(0)).await;
    let etat = |page: &str| between(page, r#"data-rail=""#, "\"").map(str::to_string);
    let page = alice.get("/e/ecole/").await.body;
    assert_eq!(etat(&page).as_deref(), Some("ouvert"));
    assert_eq!(ordre(&page), ["notes", "month", "files"]);

    // Réglée : elle ne bouge pas, et le rail arrive replié sur l'Accueil seulement.
    let regle = "calendar:2x3,courses:2x1,tasks:2x2,notes:2x1,files:2x1";
    alice.post("/dashboard/layout", &[("layout", regle)]).await;
    let page = alice.get("/e/ecole/").await.body;
    assert_eq!(etat(&page).as_deref(), Some("replie"));
    assert_eq!(
        ordre(&page),
        ["calendar", "courses", "tasks", "notes", "files"]
    );
    let note = format!(
        "/e/ecole/notes/{}",
        note(&app, ALICE, "ecole", "Fiches").await
    );
    assert_eq!(
        etat(&alice.get(&note).await.body).as_deref(),
        Some("ouvert")
    );

    // Le choix du compte vaut partout, avec le jeton CSRF seulement.
    let sans_jeton = alice
        .post_without_csrf("/settings/rail", &[("replie", "0")])
        .await;
    assert_eq!(sans_jeton.status, StatusCode::FORBIDDEN);
    let r = alice.post("/settings/rail", &[("replie", "0")]).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(
        etat(&alice.get("/e/ecole/").await.body).as_deref(),
        Some("ouvert")
    );
    alice.post("/settings/rail", &[("replie", "1")]).await;
    assert_eq!(
        etat(&alice.get(&note).await.body).as_deref(),
        Some("replie")
    );
    let r = alice
        .post("/settings/rail", &[("replie", "peut-être")])
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn dans_la_note_d_un_cours_le_rail_parle_de_ce_cours() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    cours(&app, "ecole", "RESEAUX - MARTIN P.", -600, 600).await;
    cours(
        &app,
        "ecole",
        "RESEAUX - MARTIN P.",
        86_400 * 9,
        86_400 * 9 + 60,
    )
    .await;
    cours(&app, "ecole", "CEJM", 86_400 * 8, 86_400 * 8 + 60).await;
    tache(&app, "Fiche E5", Some(-1)).await;
    tache(&app, "Exposé", Some(3)).await;
    let en_cours = note(&app, ALICE, "ecole", &titre_de_cours("RESEAUX", 0)).await;
    let avant = note(&app, ALICE, "ecole", &titre_de_cours("RESEAUX", -7)).await;
    let cejm = note(&app, ALICE, "ecole", &titre_de_cours("CEJM", -2)).await;
    let libre = note(&app, ALICE, "ecole", "RESEAUX : mes fiches").await;

    let r = rail(&mut alice, &format!("/e/ecole/notes/{en_cours}"))
        .await
        .unwrap();
    assert!(r.contains("Tu écris la note de ce cours.") && !r.contains("Prendre des notes"));
    assert!(r.contains("Séances d'avant de ce cours"));
    assert!(r.contains(&format!(r#"href="/notes/{avant}""#)));
    assert!(!r.contains(&format!(r#"href="/notes/{cejm}""#)));
    let prochain = between(&r, "Prochain cours", "</section>").expect("prochain cours");
    let dans_9_jours = time::paris_date(time::now() + 86_400 * 9);
    assert!(prochain.contains(&time::weekday_day_month(dans_9_jours)));
    assert!(prochain.contains("B204"));
    // En retard et aujourd'hui seulement ; le reste est compté.
    assert!(r.contains("Fiche E5") && !r.contains("Exposé"));
    assert!(r.contains("Voir l'autre tâche"));

    // La note d'un autre cours : « Maintenant » en une ligne.
    let r = rail(&mut alice, &format!("/e/ecole/notes/{cejm}"))
        .await
        .unwrap();
    assert!(r.contains("rail-min is-now") && r.contains("Ma note"));
    assert!(!r.contains("Autres séances") && r.contains("Prochain cours"));

    // Renommée, ou sans cours : le rail complet.
    let r = rail(&mut alice, &format!("/e/ecole/notes/{libre}"))
        .await
        .unwrap();
    assert!(r.contains("Ouvrir ma note") && r.contains("Exposé"));
    assert!(!r.contains("Prochain cours"));
}

#[tokio::test]
async fn la_note_d_un_autre_compte_ne_dit_rien_au_rail() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    app.logged_in(BOB).await;
    // Long : l'avancée du cours est la même d'une réponse à l'autre.
    cours(&app, "ecole", "RESEAUX", -40_000, 40_000).await;
    let de_bob = note(&app, BOB, "ecole", &titre_de_cours("CHIMIE", -2)).await;
    alice.get("/e/ecole/").await;
    let mut lire = async |note: String| {
        let r = alice
            .get_fragment(&format!("/widgets/aujourdhui?page=note&note={note}"))
            .await;
        (r.status, r.body.replace(&format!("note={note}"), "note=N"))
    };
    let interdite = lire(de_bob.to_string()).await;
    assert_eq!(interdite.0, StatusCode::OK);
    assert!(!interdite.1.contains("CHIMIE") && !interdite.1.contains("Prochain cours"));
    // La même réponse qu'une note qui n'existe pas.
    assert_eq!(interdite, lire("987654321".into()).await);

    // Paramètres refusés ; sans `page`, l'Accueil du téléphone comme avant.
    for faux in ["page=inconnue", "page=note&note=abc"] {
        let r = alice
            .get_fragment(&format!("/widgets/aujourdhui?{faux}"))
            .await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{faux}");
    }
    let tel = jour(&mut alice).await;
    assert!(tel.contains(r#"<div id="jour-corps">"#) && !tel.contains("rail"));
}

#[tokio::test]
async fn cocher_dans_le_rail_met_a_jour_la_section_et_le_nombre() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    for (titre, jours) in [("Fiche E5", -1), ("TP SQL", 0), ("QCM", 1), ("Oral", 2)] {
        tache(&app, titre, Some(jours)).await;
    }
    let r = rail(&mut alice, "/e/ecole/").await.unwrap();
    assert!(r.contains("QCM") && !r.contains("Oral") && r.contains("Voir l'autre tâche"));
    assert!(r.contains(r#"class="rail-bref is-late" aria-hidden="true""#));
    let vue = "/toggle?vue=rail\"";
    for reste in [1, 0] {
        let r = rail(&mut alice, "/e/ecole/").await.unwrap();
        let adresse = between(&r, r#"hx-post=""#, "\"").unwrap().to_string();
        assert!(r.contains(vue));
        let r = alice.post(&adresse, &[]).await;
        assert_eq!(r.status, StatusCode::OK);
        assert!(r.body.starts_with(r#"<section id="rail-taches""#));
        assert!(r.body.contains(r#"id="rail-n" hx-swap-oob="true""#));
        assert_eq!(r.body.contains("1 tâche à faire"), reste == 1, "{}", r.body);
        assert_eq!(r.body.contains("C'est tout pour aujourd'hui."), reste == 0);
    }
}

#[tokio::test]
async fn un_cours_aujourd_hui_passe_avant_pour_commencer() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    // Dans le document : l'ordre de l'œil est aussi celui du lecteur d'écran.
    let ordre = |page: &str| {
        (
            page.find(r#"id="jour""#).expect("le bloc de la journée"),
            page.find("Pour commencer").expect("Pour commencer"),
        )
    };
    // Compte vide : « Pour commencer » reste en premier.
    let (jour, depart) = ordre(&alice.get("/e/perso/").await.body);
    assert!(depart < jour);
    // Un cours aujourd'hui : la journée passe devant.
    cours(&app, "ecole", "RESEAUX", -60, 3600).await;
    let (jour, depart) = ordre(&alice.get("/e/perso/").await.body);
    assert!(jour < depart);
}

#[tokio::test]
async fn sans_emploi_du_temps_la_semaine_ne_se_dit_pas_libre() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/e/ecole/").await.body.replace("&#39;", "'");
    assert!(page.contains("Pas encore d'agenda") && !page.contains("Semaine libre"));
    // Un agenda, mais rien cette semaine : la semaine est vraiment libre.
    cours(&app, "ecole", "RESEAUX", 10 * 86_400, 10 * 86_400 + 3600).await;
    let page = alice.get("/e/ecole/").await.body.replace("&#39;", "'");
    assert!(page.contains("Semaine libre, rien de prévu") && !page.contains("Pas encore d'emploi"));
}

/// Les noms de « Dernières notes », dans l'ordre ; vide sans le bloc.
fn dernieres(page: &str) -> Vec<&str> {
    let bloc = page.split_once("id=\"jour-notes-t\"").map_or("", |b| b.1);
    let noms = bloc.split("<strong>").skip(1);
    noms.filter_map(|n| n.split("</strong>").next()).collect()
}

async fn espace(client: &mut Client, slug: &str) -> String {
    let r = client
        .get_fragment(&format!("/e/{slug}/widgets/aujourdhui"))
        .await;
    assert_eq!(r.status, StatusCode::OK);
    r.body
}

#[tokio::test]
async fn les_dernieres_notes_trois_au_plus_et_jamais_celles_mises_de_cote() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    assert!(
        !espace(&mut alice, "perso")
            .await
            .contains("Dernières notes")
    );

    let mut ids = Vec::new();
    for (i, (slug, titre)) in [
        ("perso", "Courses"),
        ("ecole", "Réseaux"),
        ("ecole", "Droit"),
        ("entreprise", "Réunion"),
    ]
    .into_iter()
    .enumerate()
    {
        let id = note(&app, ALICE, slug, titre).await;
        sqlx::query("UPDATE notes SET updated_at = ? WHERE id = ?")
            .bind(1000 + i as i64)
            .bind(id)
            .execute(&app.state.db)
            .await
            .unwrap();
        ids.push(id);
    }
    // Perso : de tous les espaces, la plus récente d'abord.
    let page = espace(&mut alice, "perso").await;
    assert_eq!(dernieres(&page), ["Réunion", "Droit", "Réseaux"]);
    assert!(page.contains("<span>Toutes mes notes</span>") && page.contains("/files?type=notes"));
    // Un autre espace : les siennes seulement.
    let page = espace(&mut alice, "ecole").await;
    assert_eq!(dernieres(&page), ["Droit", "Réseaux"]);

    // Supprimée, puis d'un espace archivé : elles ne paraissent plus.
    alice.post(&format!("/notes/{}/delete", ids[2]), &[]).await;
    let page = espace(&mut alice, "perso").await;
    assert_eq!(dernieres(&page), ["Réunion", "Réseaux", "Courses"]);
    sqlx::query("UPDATE spaces SET archived_at = 1 WHERE id = ?")
        .bind(app.space_id(ALICE, "entreprise").await)
        .execute(&app.state.db)
        .await
        .unwrap();
    let page = espace(&mut alice, "perso").await;
    assert_eq!(dernieres(&page), ["Réseaux", "Courses"]);
    // Le module coupé : plus de bloc.
    alice.post("/settings/modules/notes", &[]).await;
    assert!(
        !espace(&mut alice, "perso")
            .await
            .contains("Dernières notes")
    );
}

#[tokio::test]
async fn les_dernieres_notes_d_un_groupe_disent_leur_auteur_et_partent_avec_lui() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    note(&app, ALICE, "perso", "Journal intime").await;
    note(&app, ALICE, "ecole", "Plan de l'oral").await;
    // Pas membre : rien d'Alice.
    assert!(dernieres(&espace(&mut bob, "perso").await).is_empty());

    let groupe = app.share_space(ALICE, "ecole", BOB).await;
    sqlx::query("UPDATE users SET first_name = 'Alice' WHERE email = ?")
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    note(&app, BOB, &groupe, "Mes questions").await;
    let page = espace(&mut bob, &groupe).await.replace("&#39;", "'");
    assert_eq!(dernieres(&page), ["Mes questions", "Plan de l'oral"]);
    // L'auteur de la note d'une autre personne, jamais son adresse.
    assert_eq!(page.matches("<span>Alice · ").count(), 1);
    assert!(!page.contains(ALICE));
    // Perso la montre aussi, avec le nom de l'espace.
    let page = espace(&mut bob, "perso").await;
    assert!(dernieres(&page).len() == 2 && page.contains("class=\"space-of\""));

    // Le groupe quitté : plus aucune de ses notes.
    let id = app.space_id(ALICE, "ecole").await;
    bob.post(&format!("/settings/spaces/{id}/leave"), &[]).await;
    assert!(dernieres(&espace(&mut bob, "perso").await).is_empty());
}

/// Un groupe sans agenda, alors que le compte en a un : ni « Ajoute ton agenda »
/// ni « Pour commencer », mais où est sa journée. L'ouvrir ne donne aucun droit.
#[tokio::test]
async fn hors_de_perso_la_journee_dit_ou_elle_est() {
    let app = TestApp::new().await;
    app.logged_in(BOB).await;
    // Alice d'abord : ses espaces naissent à sa connexion, et le groupe prend un autre nom que son École.
    let mut alice = app.logged_in(ALICE).await;
    let groupe = app.share_space(BOB, "ecole", ALICE).await;
    assert_eq!(groupe, "ecole-2");
    let adresse = format!("/e/{groupe}/");
    const ICI: &str = "Ta journée est dans Perso.";

    // Aucun agenda nulle part : le groupe propose d'en ajouter un, sans la liste du compte.
    assert!(!alice.get(&adresse).await.body.contains("Pour commencer"));
    let page = espace(&mut alice, &groupe).await;
    assert!(page.contains("Ajoute ton agenda") && !page.contains(ICI));

    cours(&app, "ecole", "RESEAUX", 86_400, 90_000).await;
    let page = espace(&mut alice, &groupe).await;
    assert!(page.contains(ICI) && page.contains(r#"href="/e/perso/">Ouvrir Perso</a>"#));
    assert!(!page.contains("Ajoute ton agenda") && !page.contains("RESEAUX"));
    let sur_ordinateur = rail(&mut alice, &adresse).await.expect("rail");
    assert!(sur_ordinateur.contains(ICI) && !sur_ordinateur.contains("Ajoute ton agenda"));
    // Là où est l'agenda, et dans Perso, la journée est là.
    for slug in ["ecole", "perso"] {
        let page = espace(&mut alice, slug).await;
        assert!(page.contains("RESEAUX") && !page.contains(ICI), "{slug}");
    }

    // Une simple page : ni les membres ni le partage de l'agenda ne bougent.
    let droits = async || -> (i64, i64) {
        sqlx::query_as(
            "SELECT (SELECT count(*) FROM space_members), (SELECT count(*) FROM calendar_sources WHERE partagee = 1)",
        )
        .fetch_one(&app.state.db)
        .await
        .unwrap()
    };
    let avant = droits().await;
    assert_eq!(alice.get("/e/perso/").await.status, StatusCode::OK);
    assert_eq!(droits().await, avant);
    // Bob, l'autre membre, n'a toujours aucun agenda.
    let mut bob = app.logged_in(BOB).await;
    let page = espace(&mut bob, "ecole").await;
    assert!(!page.contains("RESEAUX") && !page.contains(ICI));
}
