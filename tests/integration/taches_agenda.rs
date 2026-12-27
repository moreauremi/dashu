//! Les tâches datées dans l'Agenda : la bande « À faire » du Jour et de la
//! Semaine, la case qui y revient, et les jours marqués du Mois.

use crate::common::{ALICE, BOB, Client, TestApp, between};
use axum::http::StatusCode;
use dashu::time;

const SEMAINE: &str = "/calendar?view=week&date=2026-12-07";

/// Une tâche de ce compte, rangée dans l'espace `slug` de `proprietaire`.
async fn tache(
    app: &TestApp,
    (auteur, proprietaire, slug): (&str, &str, &str),
    titre: &str,
    jour: Option<&str>,
    heure: Option<&str>,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO tasks (user_id, space_id, title, due_date, due_time, created_at)
         VALUES (?, ?, ?, ?, ?, 0) RETURNING id",
    )
    .bind(app.user_id(auteur).await)
    .bind(app.space_id(proprietaire, slug).await)
    .bind(titre)
    .bind(jour)
    .bind(heure)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

async fn sql(app: &TestApp, requete: &str, id: i64) {
    sqlx::query(requete)
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
}

/// La bande de cette page, dans cet espace ; vide s'il n'y en a pas.
async fn bande(client: &mut Client, slug: &str, page: &str) -> String {
    let page = client.get(&format!("/e/{slug}{page}")).await;
    assert_eq!(page.status, StatusCode::OK);
    between(&page.body, "<div class=\"cal-row cal-rendre\">", "cal-grid")
        .unwrap_or_default()
        .to_string()
}

const ECOLE: (&str, &str, &str) = (ALICE, ALICE, "ecole");

#[tokio::test]
async fn les_taches_sont_a_leur_jour() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    // Rien à faire : pas de bande, et l'invitation à ajouter un agenda reste.
    let vide = alice.get(&format!("/e/ecole{SEMAINE}")).await;
    assert!(!vide.body.contains("cal-rendre"));
    assert!(vide.body.contains("Aucun agenda dans l"));

    let tp = tache(
        &app,
        ECOLE,
        "Rendre le TP",
        Some("2026-12-08"),
        Some("14:00"),
    )
    .await;
    tache(&app, ECOLE, "Fiche", Some("2026-12-08"), None).await;
    tache(&app, ECOLE, "Un jour", None, None).await;
    // Les bords de la semaine : le lundi et le dimanche en sont, la veille et le lendemain non.
    tache(&app, ECOLE, "Lundi", Some("2026-12-07"), None).await;
    tache(&app, ECOLE, "Dimanche", Some("2026-12-13"), Some("23:59")).await;
    tache(&app, ECOLE, "Avant", Some("2026-12-06"), None).await;
    tache(&app, ECOLE, "Après", Some("2026-12-14"), None).await;

    let semaine = bande(&mut alice, "ecole", SEMAINE).await;
    let mardi = between(
        &semaine,
        "aria-label=\"À faire, mardi 8 décembre\"",
        "</ul>",
    )
    .unwrap();
    assert!(mardi.contains(&format!("href=\"/tasks/{tp}\"")));
    assert!(mardi.contains("<b>14:00</b> <span class=\"task-text\">Rendre le TP</span>"));
    assert!(mardi.contains("aria-checked=\"false\" aria-label=\"Fait : Rendre le TP\""));
    assert!(
        mardi.contains("data-accent=\"blue\""),
        "couleur de l'espace"
    );
    // Avec une heure d'abord.
    assert!(mardi.find("Rendre le TP") < mardi.find("Fiche"));
    assert!(semaine.contains("À faire, lundi 7 décembre"));
    assert!(semaine.contains("À faire, dimanche 13 décembre"));
    for absent in ["Un jour", "Avant", "Après"] {
        assert!(!semaine.contains(absent), "{absent}");
    }

    // Le Jour ne montre que les siennes ; un jour sans tâche n'a pas de bande.
    let jour = bande(&mut alice, "ecole", "/calendar?view=day&date=2026-12-08").await;
    assert!(jour.contains("Rendre le TP") && jour.contains("Fiche"));
    assert!(!jour.contains("Lundi"));
    let libre = bande(&mut alice, "ecole", "/calendar?view=day&date=2026-12-09").await;
    assert_eq!(libre, "");

    // Un autre espace ne les a pas ; la vue d'ensemble les nomme.
    assert_eq!(bande(&mut alice, "entreprise", SEMAINE).await, "");
    let perso = bande(&mut alice, "perso", SEMAINE).await;
    assert!(perso.contains("<span class=\"cal-tache-e\">École</span>"));
    assert!(!semaine.contains("cal-tache-e"));

    // Un espace archivé, puis dans la corbeille : comme la page Tâches.
    let ecole = app.space_id(ALICE, "ecole").await;
    for colonne in ["archived_at", "deleted_at"] {
        sql(
            &app,
            &format!("UPDATE spaces SET {colonne} = 1 WHERE id = ?"),
            ecole,
        )
        .await;
        assert_eq!(bande(&mut alice, "perso", SEMAINE).await, "", "{colonne}");
        sql(
            &app,
            &format!("UPDATE spaces SET {colonne} = NULL WHERE id = ?"),
            ecole,
        )
        .await;
    }
}

#[tokio::test]
async fn cocher_puis_revenir_au_meme_endroit() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let id = tache(&app, ECOLE, "Rendre le TP", Some("2026-12-08"), None).await;
    let avant = bande(&mut alice, "ecole", SEMAINE).await;
    let champ = |nom: &str| {
        let debut = format!("name=\"{nom}\" value=\"");
        between(&avant, &debut, "\"").unwrap().replace("&#38;", "&")
    };
    let (jeton, statut, retour) = (champ("_csrf"), champ("status"), champ("next"));
    assert_eq!((statut.as_str(), retour.as_str()), ("done", SEMAINE));

    // Un autre compte ne la voit pas et ne la coche pas.
    assert_eq!(bande(&mut bob, "ecole", SEMAINE).await, "");
    let route = format!("/tasks/{id}/status");
    let refus = bob.post(&route, &[("status", "done")]).await;
    assert_eq!(refus.status, StatusCode::NOT_FOUND);

    // Sans JavaScript : le formulaire tel quel, avec son jeton en champ.
    let form = [
        ("_csrf", jeton.as_str()),
        ("status", statut.as_str()),
        ("next", retour.as_str()),
    ];
    let fait = alice.post_without_csrf(&route, &form).await;
    assert_eq!(fait.status, StatusCode::SEE_OTHER);
    assert_eq!(fait.location(), SEMAINE);
    // Avec htmx : l'espace de l'onglet reste dans l'adresse.
    let fait = alice
        .with_header("x-espace", "ecole")
        .post(&route, &form)
        .await;
    assert_eq!(fait.location(), format!("/e/ecole{SEMAINE}"));

    // Faite : barrée, toujours là, et la case propose l'inverse.
    let apres = bande(&mut alice, "ecole", SEMAINE).await;
    assert!(apres.contains("class=\"cal-tache is-done\""));
    assert!(apres.contains("aria-checked=\"true\" aria-label=\"Fait : Rendre le TP\""));
    assert!(apres.contains("name=\"status\" value=\"todo\""));
}

#[tokio::test]
async fn trois_par_jour_en_semaine_toutes_au_jour() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut ids = Vec::new();
    for n in 1..=5 {
        let id = tache(&app, ECOLE, &format!("Tâche {n}"), Some("2026-12-08"), None).await;
        ids.push(id);
    }
    let semaine = bande(&mut alice, "ecole", SEMAINE).await;
    assert_eq!(semaine.matches("class=\"cal-tache\"").count(), 3);
    let plus = between(&semaine, "class=\"cal-rendre-plus\" ", "</a>").unwrap();
    assert!(plus.contains("view=day") && plus.contains("date=2026-12-08"));
    assert!(plus.ends_with("aria-label=\"+ 2 autres à faire, mardi 8 décembre\">+ 2 autres"));
    let jour = bande(&mut alice, "ecole", "/calendar?view=day&date=2026-12-08").await;
    assert_eq!(jour.matches("class=\"cal-tache\"").count(), 5);
    assert!(!jour.contains("cal-rendre-plus"));

    // Cochée : elle garde sa place dans la page qui revient (htmx nomme son
    // formulaire), pour se décocher ; au chargement suivant, elle la laisse.
    let formulaire = format!("tache-{}", ids[0]);
    assert!(semaine.contains(&format!("<form id=\"{formulaire}\"")));
    alice
        .post(&format!("/tasks/{}/status", ids[0]), &[("status", "done")])
        .await;
    alice.with_header("hx-trigger", &formulaire);
    let retour = bande(&mut alice, "ecole", SEMAINE).await;
    assert!(retour.contains("Fait : Tâche 1") && !retour.contains("Tâche 4"));
    let ensuite = bande(&mut alice, "ecole", SEMAINE).await;
    assert!(!ensuite.contains("Tâche 1") && ensuite.contains("Tâche 4"));
}

#[tokio::test]
async fn une_tache_du_week_end_n_est_pas_perdue() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    tache(&app, ECOLE, "Mardi", Some("2026-12-08"), None).await;
    let page = format!("/e/ecole{SEMAINE}");
    assert!(alice.get(&page).await.body.contains("class=\"cal cal-d5\""));
    // En automatique, une tâche le dimanche montre le week-end, comme un événement.
    let id = tache(&app, ECOLE, "Dimanche", Some("2026-12-13"), None).await;
    assert!(alice.get(&page).await.body.contains("class=\"cal cal-d7\""));
    // Cochée, elle ne l'ouvre plus, mais pas sous la main de qui vient de la cocher.
    let route = format!("/tasks/{id}/status");
    alice.post(&route, &[("status", "done")]).await;
    alice.with_header("hx-trigger", &format!("tache-{id}"));
    assert!(alice.get(&page).await.body.contains("class=\"cal cal-d7\""));
    assert!(alice.get(&page).await.body.contains("class=\"cal cal-d5\""));
    alice.post(&route, &[("status", "todo")]).await;
    // Cinq jours toujours : la grille la signale.
    let moi = app.user_id(ALICE).await;
    sql(&app, "UPDATE users SET cal_week = '5' WHERE id = ?", moi).await;
    let cinq = alice.get(&page).await.body;
    assert!(cinq.contains("class=\"cal cal-d5\"") && cinq.contains("+ 1 ce week-end"));
}

/// Espace partagé : comme dans Tâches, et seulement tant qu'on en est membre.
#[tokio::test]
async fn espace_partage() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let slug = app.share_space(ALICE, "ecole", BOB).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let id = tache(&app, ECOLE, "Exposé", Some("2026-12-08"), None).await;
    tache(
        &app,
        (BOB, ALICE, "ecole"),
        "Diapos",
        Some("2026-12-08"),
        None,
    )
    .await;

    // Chacun voit les tâches de l'autre, dans l'espace et dans la vue d'ensemble.
    for (client, espace) in [(&mut alice, "ecole"), (&mut bob, slug.as_str())] {
        for vue in [espace, "perso"] {
            let b = bande(client, vue, SEMAINE).await;
            assert!(b.contains("Exposé") && b.contains("Diapos"), "{vue}");
        }
    }
    // Bob coche celle d'Alice ; elle la voit faite.
    bob.post(&format!("/tasks/{id}/status"), &[("status", "done")])
        .await;
    assert!(
        bande(&mut alice, "ecole", SEMAINE)
            .await
            .contains("is-done")
    );

    // Espace dans la corbeille : plus rien, chez l'un comme chez l'autre.
    sql(&app, "UPDATE spaces SET deleted_at = 1 WHERE id = ?", ecole).await;
    assert_eq!(bande(&mut alice, "perso", SEMAINE).await, "");
    assert_eq!(bande(&mut bob, "perso", SEMAINE).await, "");
    sql(
        &app,
        "UPDATE spaces SET deleted_at = NULL WHERE id = ?",
        ecole,
    )
    .await;
    assert!(bande(&mut bob, "perso", SEMAINE).await.contains("Exposé"));

    // Parti ou retiré : plus rien chez lui, même la sienne ; Alice garde les deux.
    sql(&app, "DELETE FROM space_members WHERE space_id = ?", ecole).await;
    assert_eq!(bande(&mut bob, "perso", SEMAINE).await, "");
    assert!(bande(&mut alice, "ecole", SEMAINE).await.contains("Diapos"));
}

/// Les deux Mois (widget de l'Accueil, Agenda du téléphone) marquent un jour
/// qui n'a qu'une tâche ; module Tâches coupé : ni marque, ni bande.
#[tokio::test]
async fn mois_et_module_coupe() {
    const MOIS: &str = "/e/ecole/widgets/month?w=2&h=2";
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let jour = time::paris_date(time::now()).format("%Y-%m-%d").to_string();
    let id = tache(&app, ECOLE, "Rendre le TP", Some(&jour), None).await;
    let agenda = format!("/calendar?view=month&date={jour}");
    let page = format!("/calendar?view=day&date={jour}");

    let widget = alice.get_fragment(MOIS).await.body;
    assert!(widget.contains("(aujourd&#39;hui), 1 tâche\""), "{widget}");
    assert_eq!(widget.matches("<i></i>").count(), 1);
    let petit = alice.get_fragment("/e/ecole/widgets/month?w=1&h=1").await;
    assert!(petit.body.contains(">1 tâche<"));
    let mois = alice.get(&format!("/e/ecole{agenda}")).await.body;
    assert_eq!(mois.matches("· tâches à faire\"").count(), 1);
    assert_eq!(mois.matches("<i class=\"mb ").count(), 1);
    // Le Mois de l'ordinateur, dans la même page : la tâche dans la case d'aujourd'hui.
    let case = between(&mois, "<li class=\"mj is-today", "</ul>").expect("aujourd'hui");
    assert!(
        case.contains("aria-current=\"date\"")
            && case.contains("title=\"À faire\u{a0}: Rendre le TP\"")
    );
    assert!(
        mois.contains("aria-label=\"Mois suivant\"")
            && mois.contains("aria-current=\"true\">Mois</a>")
    );

    // Module coupé.
    alice.post("/settings/modules/tasks", &[]).await;
    assert_eq!(bande(&mut alice, "ecole", &page).await, "");
    let widget = alice.get_fragment(MOIS).await.body;
    assert!(widget.contains("(aujourd&#39;hui), aucun événement"));
    alice
        .post("/settings/modules/tasks", &[("actif", "1")])
        .await;
    assert!(
        bande(&mut alice, "ecole", &page)
            .await
            .contains("Rendre le TP")
    );

    // Faite : le jour n'est plus chargé, la bande la garde.
    alice
        .post(&format!("/tasks/{id}/status"), &[("status", "done")])
        .await;
    let widget = alice.get_fragment(MOIS).await.body;
    assert!(widget.contains("(aujourd&#39;hui), aucun événement"));
    assert!(bande(&mut alice, "ecole", &page).await.contains("is-done"));
}
