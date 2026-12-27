//! Le hublot (`templates/_hublot.html`) : un seul, au milieu d'une page
//! entièrement vide (Fichiers, Tâches, Agenda, Messages), jamais pour une
//! recherche ou un filtre sans résultat. Rien ici ne dépend de l'heure : on
//! compte les hublots, on ne lit pas leur ciel.

use crate::common::{ALICE, BOB, TestApp};

fn hublots(page: &str) -> usize {
    page.matches("class=\"hublot\"").count()
}

/// Une tâche d'Alice dans « École » ; `fait` : cochée à l'instant.
async fn tache(app: &TestApp, titre: &str, fait: bool) {
    let (user, ecole) = (app.user_id(ALICE).await, app.space_id(ALICE, "ecole").await);
    sqlx::query(
        "INSERT INTO tasks (user_id, space_id, title, done, done_at, created_at)
         VALUES (?, ?, ?, ?, ?, 0)",
    )
    .bind(user)
    .bind(ecole)
    .bind(titre)
    .bind(fait)
    .bind(fait.then(dashu::time::now))
    .execute(&app.state.db)
    .await
    .unwrap();
}

#[tokio::test]
async fn fichiers_vide_un_hublot_rempli_ou_recherche_aucun() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    // Compte neuf, puis un dossier d'espace vide : la page entière est vide.
    assert_eq!(hublots(&alice.get("/files").await.body), 1);
    assert_eq!(hublots(&alice.get("/e/ecole/files").await.body), 1);

    alice.upload("zebre.pdf", b"%PDF").await;
    assert_eq!(hublots(&alice.get("/e/perso/files").await.body), 0);
    // Une recherche sans résultat n'est pas une page vide.
    let rien = alice.get("/e/perso/files?q=introuvable").await.body;
    assert!(rien.contains("Rien ne correspond"));
    assert_eq!(hublots(&rien), 0);
}

#[tokio::test]
async fn taches_vole_sans_tache_pose_quand_tout_est_fait() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    let vide = alice.get("/e/ecole/tasks").await.body;
    assert_eq!((hublots(&vide), vide.contains("data-pose")), (1, false));

    tache(&app, "Rendre le DM", true).await;
    let fait = alice.get("/e/ecole/tasks").await.body;
    assert_eq!((hublots(&fait), fait.contains("data-pose")), (1, true));

    // Une tâche à faire ou en cours : plus de hublot.
    tache(&app, "Lire le chapitre 3", false).await;
    assert_eq!(hublots(&alice.get("/e/ecole/tasks").await.body), 0);
}

#[tokio::test]
async fn taches_un_filtre_sans_resultat_n_a_pas_de_hublot() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    tache(&app, "Sans date", false).await;
    let filtre = alice.get("/e/ecole/tasks?filtre=retard").await.body;
    assert!(filtre.contains("Rien à faire"));
    assert_eq!(hublots(&filtre), 0);
}

#[tokio::test]
async fn agenda_et_messages_vides() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let agenda = alice.get("/e/ecole/calendar").await.body;
    assert!(agenda.contains("Aucun agenda dans l"));
    assert_eq!(hublots(&agenda), 1);
    // Une tâche datée suffit à remplir l'Agenda.
    let (user, ecole) = (app.user_id(ALICE).await, app.space_id(ALICE, "ecole").await);
    sqlx::query(
        "INSERT INTO tasks (user_id, space_id, title, due_date, created_at) VALUES (?, ?, 'DM', '2026-12-08', 0)",
    )
    .bind(user)
    .bind(ecole)
    .execute(&app.state.db)
    .await
    .unwrap();
    let rempli = alice
        .get("/e/ecole/calendar?view=week&date=2026-12-07")
        .await
        .body;
    assert_eq!(hublots(&rempli), 0);
}

#[tokio::test]
async fn messages_sans_conversation() {
    // La messagerie s'ouvre entre deux comptes qui partagent un espace.
    let app = TestApp::new().await;
    for (email, prenom) in [(ALICE, "Alice"), (BOB, "Bob")] {
        app.logged_in(email).await;
        sqlx::query(
            "UPDATE users SET first_name = ?, last_name = 'Test', username = ? WHERE email = ?",
        )
        .bind(prenom)
        .bind(format!("{}.test", prenom.to_lowercase()))
        .bind(email)
        .execute(&app.state.db)
        .await
        .unwrap();
    }
    app.share_space(ALICE, "ecole", BOB).await;
    let app = app.avec_messagerie().await;
    let mut bob = app.logged_in(BOB).await;
    // La liste se remplit côté navigateur : le bloc « aucune conversation » porte le hublot.
    assert_eq!(hublots(&bob.get("/messages").await.body), 1);
}
