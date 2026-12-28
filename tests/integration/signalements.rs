//! Signaler, bloquer, suspendre (src/signalements.rs, migration 0064 ; SPEC,
//! « Signaler et bloquer »).

use crate::app_connexion::telephone;
use crate::common::{ALICE, BOB, Client, PASSWORD, TestApp, between, note_id, token};
use crate::organisations::{A1, A2, A3, ADMIN_A, B1, deux_ecoles};
use axum::http::{Method, StatusCode};
use serde_json::json;

const SUIVI: &str = "/settings/signalements";
const ADMIN: &str = "/settings/instance/signalements";

async fn compter(app: &TestApp, table: &str) -> i64 {
    sqlx::query_scalar(&format!("SELECT count(*) FROM {table}"))
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn nommer(app: &TestApp, email: &str, prenom: &str, username: &str) {
    sqlx::query(
        "UPDATE users SET first_name = ?, last_name = 'Test', username = ? WHERE email = ?",
    )
    .bind(prenom)
    .bind(username)
    .bind(email)
    .execute(&app.state.db)
    .await
    .unwrap();
}

/// Deux écoles, l'annuaire de A ouvert, chacun nommé.
async fn ecoles() -> TestApp {
    let (app, a, _) = deux_ecoles().await;
    let app = app.avec_signalement();
    nommer(&app, ADMIN_A, "Hélène", "helene.dir").await;
    nommer(&app, A1, "Aline", "aline.un").await;
    nommer(&app, A2, "Bruno", "bruno.deux").await;
    nommer(&app, A3, "Emile", "emile.trois").await;
    nommer(&app, B1, "Zoe", "zoe.bee").await;
    dashu::annuaire::regler(&app.state.db, a, true)
        .await
        .unwrap();
    app
}

/// Une note de `client` dans son espace `slug`.
async fn note(client: &mut Client, slug: &str, titre: &str, texte: &str) -> i64 {
    let id = note_id(&client.post(&format!("/e/{slug}/notes"), &[]).await);
    let saved = client
        .post(
            &format!("/notes/{id}"),
            &[("title", titre), ("body_md", texte)],
        )
        .await;
    assert!(saved.status.is_success(), "note : {}", saved.status);
    id
}

async fn signaler(client: &mut Client, quoi: &str, form: &[(&str, &str)]) -> StatusCode {
    client.post(&format!("/signaler/{quoi}"), form).await.status
}

async fn decider(app: &TestApp, admin: &mut Client, action: &str, raison: &str) {
    let id: i64 = sqlx::query_scalar("SELECT max(id) FROM signalements")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let reponse = admin
        .post(
            &format!("{ADMIN}/{id}"),
            &[("action", action), ("raison", raison)],
        )
        .await;
    assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{action}");
}

/// Une note de Bob dans son espace « ecole », qu'Alice (administratrice) a
/// rejoint.
async fn bob_partage_avec_alice(app: &TestApp) -> (Client, Client, i64) {
    let mut bob = app.logged_in(BOB).await;
    let alice = app.logged_in(ALICE).await;
    let id = note(
        &mut bob,
        "ecole",
        "Potins",
        "Tu es **vraiment** nul. Secret bancaire.",
    )
    .await;
    app.share_space(BOB, "ecole", ALICE).await;
    (alice, bob, id)
}

#[tokio::test]
async fn une_note_signalee_ne_livre_que_son_titre_et_le_passage() {
    let app = TestApp::new().await.avec_signalement();
    let (mut alice, _, id) = bob_partage_avec_alice(&app).await;
    assert!(
        alice
            .get(&format!("/signaler/note/{id}"))
            .await
            .body
            .contains("Potins")
    );
    let form = [
        ("motif", "harcelement"),
        ("passage", "tu es vraiment nul"),
        ("texte", "Je me sens visée"),
    ];
    assert_eq!(
        signaler(&mut alice, &format!("note/{id}"), &form).await,
        StatusCode::SEE_OTHER
    );
    // Un second envoi rend le même accusé et ne crée rien.
    signaler(&mut alice, &format!("note/{id}"), &form).await;
    assert_eq!(compter(&app, "signalements").await, 1);
    assert!(alice.get(SUIVI).await.body.contains("Potins"));

    let page = alice.get(ADMIN).await.body;
    for vu in [
        "Potins",
        "tu es vraiment nul",
        "Je me sens visée",
        "Passage retrouvé",
    ] {
        assert!(page.contains(vu), "{vu}");
    }
    assert!(!page.contains("bancaire"), "le reste de la note est montré");

    // Rien de tout cela en clair dans la base.
    let (libelle, passage, texte): (String, String, String) =
        sqlx::query_as("SELECT libelle, passage, texte FROM signalements")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let range = format!("{libelle}{passage}{texte}");
    for mot in ["Potins", "vraiment", "visée"] {
        assert!(!range.contains(mot), "en clair : {mot}");
    }
}

#[tokio::test]
async fn un_passage_invente_est_marque() {
    let app = TestApp::new().await.avec_signalement();
    let (mut alice, _, id) = bob_partage_avec_alice(&app).await;
    let form = [("motif", "haine"), ("passage", "phrase jamais écrite")];
    signaler(&mut alice, &format!("note/{id}"), &form).await;
    assert!(
        alice
            .get(ADMIN)
            .await
            .body
            .contains("n'était pas dans la note")
    );
}

#[tokio::test]
async fn ce_qui_est_prive_ou_invisible_ne_se_signale_pas() {
    let app = ecoles().await;
    let mut a1 = app.logged_in(A1).await;
    let mut a2 = app.logged_in(A2).await;
    let mut b1 = app.logged_in(B1).await;
    let privee = note(&mut a1, "ecole", "Journal", "intime").await;
    let espace = app.space_id(A1, "ecole").await;
    let id_a1 = app.user_id(A1).await;
    let motif = [("motif", "illegal")];
    // Sa propre note privée, celle d'un camarade, celle d'une autre école.
    for client in [&mut a1, &mut a2, &mut b1] {
        for quoi in [format!("note/{privee}"), format!("espace/{espace}")] {
            assert_eq!(
                signaler(client, &quoi, &motif).await,
                StatusCode::NOT_FOUND,
                "{quoi}"
            );
        }
    }
    // Une personne d'une autre école : ni signaler, ni bloquer. Soi-même non plus.
    for client in [&mut a1, &mut b1] {
        let quoi = format!("profil/{id_a1}");
        assert_eq!(signaler(client, &quoi, &motif).await, StatusCode::NOT_FOUND);
        assert_eq!(
            client.post(&format!("/bloquer/{id_a1}"), &[]).await.status,
            StatusCode::NOT_FOUND
        );
    }
    assert_eq!(compter(&app, "signalements").await, 0);
    assert_eq!(compter(&app, "blocages").await, 0);
    // Partagée, la note se signale ; un motif inconnu est refusé.
    app.share_space(A1, "ecole", A2).await;
    signaler(&mut a2, &format!("note/{privee}"), &[("motif", "x")]).await;
    assert_eq!(compter(&app, "signalements").await, 0);
    signaler(&mut a2, &format!("note/{privee}"), &motif).await;
    assert_eq!(compter(&app, "signalements").await, 1);
}

#[tokio::test]
async fn l_ecole_ne_voit_que_ce_qui_lui_est_transmis_sans_nom() {
    let app = ecoles().await;
    let mut a1 = app.logged_in(A1).await;
    let mut direction = app.logged_in(ADMIN_A).await;
    let (a2, a3, dir) = (
        app.user_id(A2).await,
        app.user_id(A3).await,
        app.user_id(ADMIN_A).await,
    );
    // Non transmis : l'école ne sait rien.
    signaler(&mut a1, &format!("profil/{a3}"), &[("motif", "haine")]).await;
    let page = direction.get("/ecole").await.body;
    assert!(page.contains("Aucun signalement transmis"));
    // Transmis à la demande de l'auteur : le motif, aucun nom, aucun texte.
    signaler(
        &mut a1,
        &format!("profil/{a2}"),
        &[
            ("motif", "harcelement"),
            ("texte", "détail privé"),
            ("ecole", "1"),
        ],
    )
    .await;
    // Contre la direction : jamais montré à la direction.
    signaler(
        &mut a1,
        &format!("profil/{dir}"),
        &[("motif", "usurpation"), ("ecole", "1")],
    )
    .await;
    assert_eq!(compter(&app, "signalements").await, 3);
    let page = direction.get("/ecole").await.body;
    assert!(page.contains("Harcèlement ou menaces"));
    for tu in ["haineux", "Usurpation", "Aline", "Bruno", "détail privé"] {
        assert!(!page.contains(tu), "montré à l'école : {tu}");
    }
    // La direction n'a pas accès à la page de l'administrateur de Survol.
    assert_eq!(direction.get(ADMIN).await.status, StatusCode::NOT_FOUND);
    let refus = direction
        .post(
            &format!("{ADMIN}/1"),
            &[("action", "classer"), ("raison", "x")],
        )
        .await;
    assert_eq!(refus.status, StatusCode::NOT_FOUND);
    // L'école B n'a rien.
    let b: i64 = sqlx::query_scalar("SELECT organisation_id FROM users WHERE email = ?")
        .bind(B1)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let transmis = dashu::signalements::transmis(&app.state.db, b, 0)
        .await
        .unwrap();
    assert!(transmis.is_empty());
}

#[tokio::test]
async fn l_ecole_ne_voit_que_le_motif_d_un_agenda_signale() {
    let app = ecoles().await;
    let mut a1 = app.logged_in(A1).await;
    app.logged_in(A2).await;
    app.share_space(A2, "ecole", A1).await;
    let agenda: i64 = sqlx::query_scalar(
        "INSERT INTO calendar_sources (user_id, space_id, name, ical_url, created_at, partagee)
         VALUES (?, ?, 'Sorties', 'https://campus.example.test/a.ics', 0, 1) RETURNING id",
    )
    .bind(app.user_id(A2).await)
    .bind(app.space_id(A2, "ecole").await)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    app.seal_plain_links().await;
    let form = [("motif", "sexuel"), ("ecole", "1")];
    let r = signaler(&mut a1, &format!("agenda/{agenda}"), &form).await;
    assert_eq!(r, StatusCode::SEE_OTHER);
    let page = app.logged_in(ADMIN_A).await.get("/ecole").await.body;
    assert!(page.contains("Contenu sexuel"));
    for tu in ["Sorties", "campus.example", "Bruno", "Aline"] {
        assert!(!page.contains(tu), "montré à l'école : {tu}");
    }
}

#[tokio::test]
async fn l_auteur_n_est_jamais_revele_a_la_personne_visee() {
    let app = ecoles().await;
    let mut a1 = app.logged_in(A1).await;
    let mut a2 = app.logged_in(A2).await;
    let mut admin = app.logged_in(ALICE).await;
    let id = note(&mut a2, "ecole", "Exposé", "texte").await;
    app.share_space(A2, "ecole", A1).await;
    signaler(
        &mut a1,
        &format!("note/{id}"),
        &[("motif", "vie_privee"), ("texte", "c'est ma photo")],
    )
    .await;
    // Signalé mais pas décidé : la personne visée ne voit rien.
    assert!(
        !a2.get(SUIVI)
            .await
            .body
            .contains("Décisions sur ton compte")
    );
    decider(&app, &mut admin, "retirer", "Photo sans accord").await;
    let page = a2.get(SUIVI).await.body;
    assert!(page.contains("Partage retiré") && page.contains("Photo sans accord"));
    for tu in [
        "Aline",
        "aline.un",
        "c'est ma photo",
        "c&#39;est ma photo",
        "Vie privée",
    ] {
        assert!(!page.contains(tu), "révélé : {tu}");
    }
    // La note est sortie de l'espace, dans le Perso de son auteur.
    assert_eq!(
        a1.get(&format!("/notes/{id}")).await.status,
        StatusCode::NOT_FOUND
    );
    let perso = app.space_id(A2, "perso").await;
    let place: i64 = sqlx::query_scalar("SELECT space_id FROM notes WHERE id = ?")
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(place, perso);
    // L'auteur du signalement apprend qu'une mesure est prise, pas laquelle.
    let page = a1.get(SUIVI).await.body;
    assert!(page.contains("une mesure a été prise") && !page.contains("Photo sans accord"));
}

#[tokio::test]
async fn un_blocage_vaut_dans_les_deux_sens() {
    let app = ecoles().await;
    let mut a1 = app.logged_in(A1).await;
    let mut a2 = app.logged_in(A2).await;
    let (id1, id2) = (app.user_id(A1).await, app.user_id(A2).await);
    app.share_space(A1, "ecole", A2).await;
    app.share_space(A2, "perso", A1).await;
    app.logged_in(A3).await;
    app.share_space(A3, "ecole", A1).await;
    app.share_space(A3, "ecole", A2).await;
    // Une invitation en attente, d'A2 à A1.
    sqlx::query("INSERT INTO space_invitations (space_id, user_id, invited_by, created_at) VALUES (?, ?, ?, 0)")
        .bind(app.space_id(A2, "ecole").await)
        .bind(id1)
        .bind(id2)
        .execute(&app.state.db)
        .await
        .unwrap();
    let page = a1.get(&format!("/bloquer/{id2}")).await.body;
    assert!(page.contains("sort de tes espaces") && page.contains("Tu sors de ses espaces"));
    assert!(page.contains("espaces d'autres personnes"));
    let fait = a1.post(&format!("/bloquer/{id2}"), &[]).await;
    assert_eq!(fait.status, StatusCode::SEE_OTHER);
    assert!(a1.get(SUIVI).await.body.contains("Bruno"));

    assert_eq!(compter(&app, "space_invitations").await, 0);
    // Il ne reste que l'espace d'A3, où rien ne change.
    let restes: Vec<i64> = sqlx::query_scalar("SELECT DISTINCT space_id FROM space_members")
        .fetch_all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(restes, [app.space_id(A3, "ecole").await]);
    assert_eq!(compter(&app, "space_members").await, 2);

    for (client, autre, nom, arobase) in [
        (&mut a1, id2, "Bruno Test", "@bruno.deux"),
        (&mut a2, id1, "Aline Test", "@aline.un"),
    ] {
        let liste = client.get_fragment("/mon-ecole/liste").await.body;
        assert!(
            liste.contains("Emile Test") && !liste.contains(nom),
            "{nom}"
        );
        assert_eq!(
            client
                .get(&format!("/mon-ecole/photo/{autre}"))
                .await
                .status,
            StatusCode::NOT_FOUND
        );
        let email = if autre == id1 { A1 } else { A2 };
        let mien = app
            .space_id(if autre == id1 { A2 } else { A1 }, "ecole")
            .await;
        let trouve = client
            .get_fragment(&format!(
                "/settings/spaces/{mien}/chercher?membre={}",
                &arobase[1..]
            ))
            .await;
        assert!(!trouve.body.contains(arobase), "{arobase} trouvé");
        // Invitation par nom ou par adresse : aucune n'est créée.
        for membre in [arobase, email] {
            let url = format!("/settings/spaces/{mien}/invitations");
            let reponse = client
                .post(&url, &[("membre", membre), ("nom", "BTS SIO 2")])
                .await;
            assert_eq!(reponse.status, StatusCode::SEE_OTHER);
        }
    }
    assert_eq!(compter(&app, "space_invitations").await, 0);

    // Seul celui qui a bloqué débloque ; ensuite l'invitation repasse.
    assert_eq!(
        a2.post(&format!("/debloquer/{id1}"), &[]).await.status,
        StatusCode::NOT_FOUND
    );
    a1.post(&format!("/debloquer/{id2}"), &[]).await;
    let mien = app.space_id(A1, "ecole").await;
    a1.post(
        &format!("/settings/spaces/{mien}/invitations"),
        &[("membre", "@bruno.deux"), ("nom", "BTS SIO 2")],
    )
    .await;
    assert_eq!(compter(&app, "space_invitations").await, 1);
}

#[tokio::test]
async fn un_compte_suspendu_est_coupe_partout_puis_retrouve_tout() {
    let app = TestApp::new().await.avec_signalement();
    let (mut alice, mut bob, id) = bob_partage_avec_alice(&app).await;
    let jeton = token(&app, BOB, "essai").await;
    let fichier = bob.upload("photo.png", b"contenu").await;
    assert!(fichier.status.is_success());
    let fichier: i64 = sqlx::query_scalar("SELECT max(id) FROM files")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let partage = bob
        .post(&format!("/files/{fichier}/share"), &[("duree", "1j")])
        .await;
    let at = partage.body.find("/s/").expect("lien affiché");
    let lien = partage.body[at..at + 67].to_string();
    let mut inconnu = app.client();
    assert_eq!(inconnu.get(&lien).await.status, StatusCode::OK);

    signaler(&mut alice, &format!("note/{id}"), &[("motif", "haine")]).await;
    decider(&app, &mut alice, "suspendre", "Propos haineux répétés").await;

    // La session ouverte, l'API, le lien public.
    let page = bob.get("/").await;
    assert_eq!(
        (page.status, page.location()),
        (StatusCode::SEE_OTHER, "/login")
    );
    let (statut, _) = app
        .api(Method::GET, "/api/v1/notes", None, Some(&jeton))
        .await;
    assert_eq!(statut, StatusCode::UNAUTHORIZED);
    assert_ne!(inconnu.get(&lien).await.status, StatusCode::OK);
    let refus = app.client().login(BOB, "mauvais mot de passe").await;
    assert_eq!(refus.status, StatusCode::UNAUTHORIZED);
    // Une nouvelle connexion ne mène qu'à la raison, à l'export et au départ.
    let mut suspendu = app.logged_in(BOB).await;
    let page = suspendu.get("/suspendu").await;
    assert!(page.body.contains("Propos haineux répétés"));
    for chemin in [
        "/",
        "/e/ecole/notes",
        "/settings",
        "/settings/donnees",
        "/settings/compte",
        SUIVI,
        &format!("/notes/{id}"),
        &format!("/notes/{id}/live"),
        &format!("/files/{fichier}/raw"),
    ] {
        let page = suspendu.get(chemin).await;
        assert_eq!(page.location(), "/suspendu", "{chemin}");
        assert!(!page.body.contains("Potins"), "{chemin}");
    }
    let fragment = suspendu.get_fragment("/widgets/shares").await;
    assert_eq!(fragment.header("hx-redirect"), "/suspendu");
    // Comme dans un navigateur : le jeton vient de la page de suppression, la
    // seule page de l'application qu'ouvre un compte suspendu avec l'export.
    // Sans jeton, ces POST seraient refusés (403) avant d'atteindre `Ctx`.
    let page = suspendu.get("/settings/donnees/supprimer").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    for (chemin, form) in [
        ("/notes".to_string(), vec![]),
        (
            format!("/notes/{id}"),
            vec![("title", "Changé"), ("body_md", "x")],
        ),
        (
            "/settings/tokens".into(),
            vec![("name", "x"), ("duree", "90")],
        ),
        (
            "/settings/profile".into(),
            vec![("first_name", "X"), ("last_name", "Y")],
        ),
    ] {
        let reponse = suspendu.post(&chemin, &form).await;
        assert_eq!(
            reponse.location(),
            "/suspendu",
            "{chemin} : {} {}",
            reponse.status,
            reponse.body.chars().take(300).collect::<String>()
        );
    }
    assert_eq!(app.note_text(id).await.0, "Potins");
    let archive = suspendu.get("/settings/donnees/export.zip").await;
    assert_eq!(archive.status, StatusCode::OK);
    assert!(!archive.bytes.is_empty());

    let id_bob = app.user_id(BOB).await;
    alice
        .post(
            &format!("/settings/instance/comptes/{id_bob}/reactiver"),
            &[],
        )
        .await;
    // L'ancienne session reste morte ; une connexion neuve retrouve la note.
    assert_eq!(bob.get("/").await.location(), "/login");
    let mut bob = app.logged_in(BOB).await;
    assert!(
        bob.get("/e/ecole/files?type=notes")
            .await
            .body
            .contains("Potins")
    );
    assert_eq!(inconnu.get(&lien).await.status, StatusCode::OK);
}

#[tokio::test]
async fn seul_l_administrateur_decide_et_avec_une_raison() {
    let app = ecoles().await;
    let mut a1 = app.logged_in(A1).await;
    let mut admin = app.logged_in(ALICE).await;
    let a2 = app.user_id(A2).await;
    signaler(&mut a1, &format!("profil/{a2}"), &[("motif", "danger")]).await;
    assert_eq!(a1.get(ADMIN).await.status, StatusCode::NOT_FOUND);
    let refus = a1
        .post(&format!("/settings/instance/comptes/{a2}/reactiver"), &[])
        .await;
    assert_eq!(refus.status, StatusCode::NOT_FOUND);
    // Une décision sans raison n'est pas prise, ni un retrait sans contenu.
    decider(&app, &mut admin, "suspendre", " ").await;
    decider(&app, &mut admin, "retirer", "essai").await;
    assert_eq!(compter(&app, "signalement_decisions").await, 0);
    decider(&app, &mut admin, "classer", "Rien à signaler").await;
    assert!(a1.get(SUIVI).await.body.contains("aucune mesure"));
}

#[tokio::test]
async fn dix_signalements_par_jour_puis_effacement_a_douze_mois() {
    let app = TestApp::new().await.avec_signalement();
    let mut bob = app.logged_in(BOB).await;
    let mut alice = app.logged_in(ALICE).await;
    app.share_space(BOB, "ecole", ALICE).await;
    let mut derniere = 0;
    for n in 0..11 {
        derniere = note(&mut bob, "ecole", &format!("Note {n}"), "texte").await;
        signaler(
            &mut alice,
            &format!("note/{derniere}"),
            &[("motif", "illegal")],
        )
        .await;
    }
    assert_eq!(compter(&app, "signalements").await, 10);
    let refus = alice.get(&format!("/signaler/note/{derniere}")).await;
    assert!(refus.body.contains("10 signalements en 24 heures"));

    decider(&app, &mut alice, "classer", "vu").await;
    let now = dashu::time::now();
    let purger = |at| dashu::signalements::purger(&app.state.db, at);
    assert_eq!(purger(now + 364 * 86_400).await.unwrap(), 0);
    // Le seul traité part, avec son journal ; les ouverts restent.
    assert_eq!(purger(now + 366 * 86_400).await.unwrap(), 1);
    assert_eq!(compter(&app, "signalements").await, 9);
    assert_eq!(compter(&app, "signalement_decisions").await, 0);
}

#[tokio::test]
async fn l_api_signale_et_bloque_comme_le_site() {
    let app = TestApp::new().await.avec_signalement();
    let (_, _, id) = bob_partage_avec_alice(&app).await;
    let jeton = token(&app, ALICE, "app").await;
    let id_bob = app.user_id(BOB).await;
    let corps = |id: i64| json!({"type": "note", "id": id, "reason": "haine", "excerpt": "nul"});
    let appel = |m: Method, p: String, c| {
        let (app, jeton) = (&app, &jeton);
        async move { app.api(m, &p, c, Some(jeton)).await }
    };
    let reports = "/api/v1/reports".to_string();
    let (statut, _) = appel(Method::POST, reports.clone(), Some(corps(id))).await;
    assert_eq!(statut, StatusCode::CREATED);
    let (statut, _) = appel(Method::POST, reports.clone(), Some(corps(id + 999))).await;
    assert_eq!(statut, StatusCode::NOT_FOUND);
    let (_, liste) = appel(Method::GET, reports, None).await;
    assert_eq!(liste[0]["target"], "Potins");
    assert_eq!(liste[0]["status"], "Reçu, en cours d'examen");

    let bloc = format!("/api/v1/blocks/{id_bob}");
    let (_, avant) = appel(Method::GET, bloc.clone(), None).await;
    assert_eq!(avant["spaces"]["theirs"].as_array().unwrap().len(), 1);
    let (statut, _) = appel(Method::PUT, bloc.clone(), None).await;
    assert_eq!(statut, StatusCode::NO_CONTENT);
    assert_eq!(compter(&app, "space_members").await, 0);
    let (_, liste) = appel(Method::GET, "/api/v1/blocks".into(), None).await;
    assert_eq!(liste[0]["id"], id_bob);
    let (statut, _) = appel(Method::DELETE, bloc.clone(), None).await;
    assert_eq!(statut, StatusCode::NO_CONTENT);
    let (statut, _) = appel(Method::PUT, bloc, None).await;
    assert_eq!(
        statut,
        StatusCode::NOT_FOUND,
        "plus visible : plus blocable"
    );
}

/// Rien de ce qu'un administrateur ouvre ne contient `traces`.
async fn rien_chez_l_administrateur(
    app: &TestApp,
    admin: &mut Client,
    jeton: &str,
    traces: &[&str],
) {
    let mut vus = vec![
        admin.get(ADMIN).await.body,
        admin.get(SUIVI).await.body,
        admin.get("/settings/instance").await.body,
        app.api(Method::GET, "/api/v1/reports", None, Some(jeton))
            .await
            .1
            .to_string(),
    ];
    let archive = admin.get("/settings/donnees/export.zip").await;
    assert_eq!(archive.status, StatusCode::OK);
    if let Some(fichiers) = crate::export::read_zip(&archive.bytes) {
        for (nom, contenu) in fichiers {
            vus.push(nom);
            vus.push(String::from_utf8_lossy(&contenu).into_owned());
        }
    }
    for vu in vus {
        for trace in traces {
            assert!(!vu.contains(trace), "l'administrateur lit « {trace} »");
        }
    }
}

#[tokio::test]
async fn un_signalement_contre_un_administrateur_va_au_seul_referent() {
    let app = ecoles().await;
    // Le compte d'élève que tient l'administrateur de Survol.
    dashu::signalements::regler_compte_admin(&app.state.db, A3, true)
        .await
        .unwrap();
    let mut a1 = app.logged_in(A1).await;
    let mut a3 = app.logged_in(A3).await;
    let mut admin = app.logged_in(ALICE).await;
    let mut direction = app.logged_in(ADMIN_A).await;
    let quoi = format!("profil/{}", app.user_id(A3).await);
    let page = a1.get(&format!("/signaler/{quoi}")).await.body;
    assert!(page.contains("Ton école lira ce signalement"));

    // Sans accord, rien ne part.
    let form = [("motif", "harcelement"), ("texte", "il me menace")];
    signaler(&mut a1, &quoi, &form).await;
    assert_eq!(compter(&app, "signalements").await, 0);
    let mut form = form.to_vec();
    form.push(("accord", "1"));
    signaler(&mut a1, &quoi, &form).await;
    assert_eq!(compter(&app, "signalements").await, 1);

    // Le référent lit le motif et le texte, pas le nom de l'auteur.
    let page = direction.get("/ecole").await.body;
    assert!(page.contains("Harcèlement ou menaces") && page.contains("il me menace"));
    assert!(!page.contains("Aline") && !page.contains("aline.un"));
    assert!(a1.get(SUIVI).await.body.contains("Remis au référent"));

    let jeton = token(&app, ALICE, "admin").await;
    // L'administrateur, avec l'un ou l'autre compte, ne voit rien et ne peut rien.
    let traces = [
        "Aline",
        "aline.un",
        "il me menace",
        "Emile",
        "Harcèlement ou",
    ];
    rien_chez_l_administrateur(&app, &mut admin, &jeton, &traces).await;
    assert_eq!(
        dashu::signalements::ouverts(&app.state.db).await.unwrap(),
        0
    );
    assert!(!a3.get(SUIVI).await.body.contains("Aline"));
    let id: i64 = sqlx::query_scalar("SELECT id FROM signalements")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    for action in ["classer", "retirer", "suspendre", "ecole"] {
        let reponse = admin
            .post(
                &format!("{ADMIN}/{id}"),
                &[("action", action), ("raison", "x")],
            )
            .await;
        assert_eq!(reponse.status, StatusCode::NOT_FOUND, "{action}");
    }
    assert_eq!(compter(&app, "signalement_decisions").await, 0);

    // Retirer la marque ne rouvre pas ce qui a été remis au référent.
    dashu::signalements::regler_compte_admin(&app.state.db, A3, false)
        .await
        .unwrap();
    rien_chez_l_administrateur(&app, &mut admin, &jeton, &traces).await;
    // Remis, donc clos : effacé à 12 mois.
    let plus_tard = dashu::time::now() + 366 * 86_400;
    let effaces = dashu::signalements::purger(&app.state.db, plus_tard).await;
    assert_eq!(effaces.unwrap(), 1);
}

#[tokio::test]
async fn sans_ecole_un_signalement_contre_l_administrateur_renvoie_dehors() {
    let app = TestApp::new().await.avec_signalement();
    let mut bob = app.logged_in(BOB).await;
    app.logged_in(ALICE).await;
    app.share_space(ALICE, "ecole", BOB).await;
    let jeton = token(&app, BOB, "app").await;
    let id_alice = app.user_id(ALICE).await;
    let quoi = format!("profil/{id_alice}");
    let page = bob.get(&format!("/signaler/{quoi}")).await.body;
    assert!(page.contains("internet-signalement.gouv.fr"));
    assert!(!page.contains("Envoyer le signalement"));
    signaler(&mut bob, &quoi, &[("motif", "haine"), ("accord", "1")]).await;
    let corps = json!({"type": "person", "id": id_alice, "reason": "haine", "school_reads": true});
    let (statut, refus) = app
        .api(Method::POST, "/api/v1/reports", Some(corps), Some(&jeton))
        .await;
    assert_eq!(statut, StatusCode::BAD_REQUEST);
    assert!(refus["error"].as_str().unwrap().contains("3018"));
    assert_eq!(compter(&app, "signalements").await, 0);
}

#[tokio::test]
async fn un_compte_suspendu_se_supprime_sans_effacer_le_signalement() {
    let app = TestApp::new().await.avec_signalement();
    let (mut alice, _, id) = bob_partage_avec_alice(&app).await;
    signaler(&mut alice, &format!("note/{id}"), &[("motif", "haine")]).await;
    sqlx::query(
        "INSERT INTO push_subscriptions (user_id, endpoint, p256dh, auth, created_at)
         SELECT id, 'https://web.push.apple.com/bob', '', '', 0 FROM users WHERE email = ?",
    )
    .bind(BOB)
    .execute(&app.state.db)
    .await
    .unwrap();
    decider(&app, &mut alice, "suspendre", "Propos haineux").await;
    assert_eq!(compter(&app, "push_subscriptions").await, 0);
    // Un second signalement, encore ouvert, vise Bob.
    let form = [("motif", "harcelement"), ("texte", "et par message")];
    signaler(&mut alice, &format!("note/{id}"), &form).await;
    let ouverts = || dashu::signalements::ouverts(&app.state.db);
    assert_eq!(ouverts().await.unwrap(), 1);

    let mut bob = app.logged_in(BOB).await;
    let page = bob.get("/settings/donnees/supprimer").await;
    assert_eq!(page.status, StatusCode::OK);
    // Le formulaire de la page porte son jeton (`_csrf`), sans htmx.
    let jeton = between(&page.body, "name=\"_csrf\" value=\"", "\"").expect("jeton du formulaire");
    let envoi = bob
        .post_without_csrf(
            "/settings/donnees/supprimer",
            &[("_csrf", jeton), ("password", PASSWORD)],
        )
        .await;
    assert_eq!(envoi.status, StatusCode::SEE_OTHER, "{}", envoi.body);
    let reste: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE email = ?")
        .bind(BOB)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(reste, 0, "le compte est supprimé");
    assert_eq!(ouverts().await.unwrap(), 1);
    assert_eq!(compter(&app, "signalement_decisions").await, 1);
    let page = alice.get(ADMIN).await.body;
    assert!(page.contains("et par message") && page.contains("compte supprimé"));
}

#[tokio::test]
async fn fermer_une_ecole_efface_ses_signalements() {
    let app = ecoles().await;
    let mut a1 = app.logged_in(A1).await;
    let mut admin = app.logged_in(ALICE).await;
    let (a2, a3) = (app.user_id(A2).await, app.user_id(A3).await);
    signaler(&mut a1, &format!("profil/{a2}"), &[("motif", "haine")]).await;
    decider(&app, &mut admin, "classer", "vu").await;
    signaler(&mut a1, &format!("profil/{a3}"), &[("motif", "danger")]).await;
    // Celui d'une autre école, qui doit rester.
    let (a, b): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT organisation_id FROM users WHERE email = ?),
                (SELECT organisation_id FROM users WHERE email = ?)",
    )
    .bind(A1)
    .bind(B1)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO signalements (created_at, organisation_id, cible_type, cible_id, motif)
         VALUES (0, ?, 'profil', 1, 'haine')",
    )
    .bind(b)
    .execute(&app.state.db)
    .await
    .unwrap();
    // Sans confirmation, rien ne part.
    dashu::organisations::fermer(&app.state, a, false)
        .await
        .unwrap();
    assert_eq!(compter(&app, "signalements").await, 3);
    dashu::organisations::fermer(&app.state, a, true)
        .await
        .unwrap();
    let restes: Vec<i64> = sqlx::query_scalar("SELECT organisation_id FROM signalements")
        .fetch_all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(restes, [b]);
    assert_eq!(compter(&app, "signalement_decisions").await, 0);
}

#[tokio::test]
async fn la_console_marque_le_compte_d_un_administrateur() {
    let app = ecoles().await;
    let mut a1 = app.logged_in(A1).await;
    let quoi = format!("/signaler/profil/{}", app.user_id(A3).await);
    let avert = "il garde un accès technique au serveur";
    assert!(!a1.get(&quoi).await.body.contains(avert));
    let marquer = |adresse: &str, etat: &str| {
        app.run_binary(&["organisation", "compte-admin", adresse, etat])
    };
    let (ok, sortie, erreur) = marquer(A3, "on");
    assert!(ok, "{erreur}");
    assert!(sortie.contains("va au référent"), "{sortie}");
    assert!(a1.get(&quoi).await.body.contains(avert));
    // Adresse inconnue ou état illisible : un échec, rien n'est marqué.
    assert!(!marquer("personne@ecole-a.test", "on").0);
    assert!(!marquer(A2, "peut-etre").0);
    let marques: i64 = sqlx::query_scalar("SELECT sum(compte_admin) FROM users")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(marques, 1);
    assert!(marquer(A3, "off").0);
    assert!(!a1.get(&quoi).await.body.contains(avert));
}

#[tokio::test]
async fn un_mot_interdit_est_refuse_dans_ce_que_les_autres_voient() {
    let app = TestApp::new().await.avec_signalement();
    let mut bob = app.logged_in(BOB).await;
    let lire = || async {
        sqlx::query_as::<_, (String, Option<String>)>(
            "SELECT first_name, username FROM users WHERE email = ?",
        )
        .bind(BOB)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
    };
    let nom = |p: &'static str| [("first_name", p), ("last_name", "Nègre")];
    bob.post("/settings/profile", &nom("Bob")).await;
    bob.post("/settings/profile", &nom("Connard")).await;
    assert_eq!(lire().await.0, "Bob");
    let avant = lire().await.1;
    bob.post("/settings/profil/nom", &[("username", "gros.connard")])
        .await;
    assert_eq!(lire().await.1, avant);

    // Un espace à soi s'appelle comme on veut ; il faut le renommer pour inviter.
    let espace = app.space_id(BOB, "ecole").await;
    let form = |n: &'static str| [("name", n), ("color", "blue"), ("icon", "home")];
    let nom_espace = || async {
        sqlx::query_scalar::<_, String>("SELECT name FROM spaces WHERE id = ?")
            .bind(espace)
            .fetch_one(&app.state.db)
            .await
            .unwrap()
    };
    let url = format!("/settings/spaces/{espace}");
    bob.post(&url, &form("Bande de connards")).await;
    assert_eq!(nom_espace().await, "Bande de connards");
    let inviter = format!("{url}/invitations");
    bob.post(&inviter, &[("membre", ALICE)]).await;
    assert_eq!(compter(&app, "space_invitations").await, 0);
    bob.post(&url, &form("Mairie de Puteaux")).await;
    bob.post(&inviter, &[("membre", ALICE)]).await;
    assert_eq!(compter(&app, "space_invitations").await, 1);
    bob.post(&url, &form("Bande de connards")).await;
    assert_eq!(nom_espace().await, "Mairie de Puteaux");
    // Une note, elle, n'est jamais filtrée.
    let id = note(&mut bob, "ecole", "Connard", "Quel connard").await;
    assert_eq!(app.note_text(id).await.0, "Connard");
}

async fn marquer(app: &TestApp, email: &str) {
    dashu::signalements::regler_compte_admin(&app.state.db, email, true)
        .await
        .unwrap();
}

/// Relecture de Yasmine, M2.
#[tokio::test]
async fn un_referent_marque_ne_recoit_pas_ce_qui_vise_un_administrateur() {
    let app = ecoles().await;
    // L'administrateur de Survol tient un compte d'élève et celui du référent.
    marquer(&app, A3).await;
    let mut a1 = app.logged_in(A1).await;
    let mut direction = app.logged_in(ADMIN_A).await;
    let quoi = format!("profil/{}", app.user_id(A3).await);
    let form = [("motif", "haine"), ("texte", "il insiste"), ("accord", "1")];
    signaler(&mut a1, &quoi, &form).await;
    assert!(direction.get("/ecole").await.body.contains("il insiste"));
    // Marqué après coup, le référent ne le voit plus ; il n'en reçoit plus.
    marquer(&app, ADMIN_A).await;
    let page = direction.get("/ecole").await.body;
    assert!(!page.contains("il insiste") && !page.contains("Propos haineux"));
    let page = a1.get(&format!("/signaler/{quoi}")).await.body;
    assert!(page.contains("internet-signalement.gouv.fr"));
    signaler(&mut a1, &quoi, &form).await;
    assert_eq!(compter(&app, "signalements").await, 1);
}

/// B1.
#[tokio::test]
async fn sa_propre_note_invite_a_signaler_la_personne() {
    let app = TestApp::new().await.avec_signalement();
    let (_, mut bob, id) = bob_partage_avec_alice(&app).await;
    let page = bob.get(&format!("/signaler/note/{id}")).await.body;
    let espace = app.space_id(BOB, "ecole").await;
    assert!(page.contains("Signale plutôt la personne"));
    assert!(page.contains(&format!("/settings/spaces/{espace}/members")));
    assert!(!page.contains("Envoyer le signalement"));
    signaler(&mut bob, &format!("note/{id}"), &[("motif", "haine")]).await;
    assert_eq!(compter(&app, "signalements").await, 0);
}

/// B4.
#[tokio::test]
async fn un_numero_redonne_n_est_pas_retire() {
    let app = TestApp::new().await.avec_signalement();
    let (mut alice, mut bob, id) = bob_partage_avec_alice(&app).await;
    let espace = app.space_id(BOB, "ecole").await;
    // La note signalée est effacée ; une autre, plus récente, a son numéro.
    signaler(&mut alice, &format!("note/{id}"), &[("motif", "haine")]).await;
    sqlx::query("UPDATE notes SET created_at = created_at + 60 WHERE id = ?")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    decider(&app, &mut alice, "retirer", "x").await;
    let ou: i64 = sqlx::query_scalar("SELECT space_id FROM notes WHERE id = ?")
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(ou, espace);
    // De même pour un espace dont tous les membres sont arrivés après.
    signaler(
        &mut alice,
        &format!("espace/{espace}"),
        &[("motif", "haine")],
    )
    .await;
    sqlx::query("UPDATE space_members SET joined_at = 9999999999")
        .execute(&app.state.db)
        .await
        .unwrap();
    decider(&app, &mut alice, "retirer", "x").await;
    assert_eq!(compter(&app, "space_members").await, 1);
    assert_eq!(compter(&app, "signalement_decisions").await, 0);
    // Le même espace, lui, se retire, invitations sur Survol comprises : leur
    // lien reste, sans le groupe.
    sqlx::query(
        "INSERT INTO invitations (token_hash, invitant_id, email, created_at, expires_at, space_id)
         SELECT 'h', user_id, 'n@perso.test', 0, 9, id FROM spaces WHERE id = ?",
    )
    .bind(espace)
    .execute(&app.state.db)
    .await
    .unwrap();
    sqlx::query("UPDATE space_members SET joined_at = 0")
        .execute(&app.state.db)
        .await
        .unwrap();
    decider(&app, &mut alice, "retirer", "x").await;
    assert_eq!(compter(&app, "space_members").await, 0);
    assert_eq!(compter(&app, "invitations WHERE space_id IS NULL").await, 1);
    assert_eq!(bob.get("/").await.status, StatusCode::OK);
}

/// B5 : cacher, oui ; transmettre un texte sans l'accord de son auteur, non.
#[tokio::test]
async fn marquer_un_compte_cache_l_existant_sans_le_transmettre() {
    let app = ecoles().await;
    let mut a1 = app.logged_in(A1).await;
    let mut a2 = app.logged_in(A2).await;
    let mut admin = app.logged_in(ALICE).await;
    let mut direction = app.logged_in(ADMIN_A).await;
    let quoi = format!("profil/{}", app.user_id(A3).await);
    // Un signalement transmis à l'école (motif seul), un autre non.
    let form = [
        ("motif", "haine"),
        ("texte", "texte réservé"),
        ("ecole", "1"),
    ];
    signaler(&mut a1, &quoi, &form).await;
    signaler(
        &mut a2,
        &quoi,
        &[("motif", "sexuel"), ("texte", "texte réservé")],
    )
    .await;
    assert!(admin.get(ADMIN).await.body.contains("texte réservé"));
    marquer(&app, A3).await;
    dashu::signalements::regler_compte_admin(&app.state.db, A3, false)
        .await
        .unwrap();
    let page = admin.get(ADMIN).await.body;
    assert!(!page.contains("texte réservé") && !page.contains("Aline"));
    let page = direction.get("/ecole").await.body;
    assert!(!page.contains("texte réservé") && !page.contains("Contenu sexuel"));
    assert!(page.contains("clos sans examen"));
    // Clos : l'auteur le lit et peut recommencer.
    assert!(a1.get(SUIVI).await.body.contains("Clos sans examen"));
    signaler(&mut a1, &quoi, &form).await;
    assert_eq!(compter(&app, "signalements").await, 3);
}

/// B3 : le journal du serveur, que lit l'administrateur. Tous les tests d'un
/// processus écrivent dans le même journal : celui-ci se relance seul.
#[test]
fn le_journal_ne_dit_rien_d_un_signalement_remis_au_referent() {
    lancer_seul("signalements::journal_seul");
}

/// Relance ce binaire de test pour un seul test, dans son propre processus.
fn lancer_seul(test: &str) {
    let sortie = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "--ignored", test])
        .output()
        .unwrap();
    let texte = String::from_utf8_lossy(&sortie.stdout);
    assert!(sortie.status.success(), "{texte}");
    assert!(texte.contains("1 passed"), "{texte}");
}

#[tokio::test]
#[ignore = "lancé seul par le test précédent"]
async fn journal_seul() {
    let logs = crate::common::captured_logs();
    let recus = || {
        String::from_utf8_lossy(&logs.0.lock().unwrap())
            .matches("signalement reçu")
            .count()
    };
    let app = ecoles().await;
    marquer(&app, A3).await;
    let mut a1 = app.logged_in(A1).await;
    let (a2, a3) = (app.user_id(A2).await, app.user_id(A3).await);
    let form = [("motif", "haine"), ("accord", "1")];
    signaler(&mut a1, &format!("profil/{a3}"), &form).await;
    assert_eq!((compter(&app, "signalements").await, recus()), (1, 0));
    signaler(&mut a1, &format!("profil/{a2}"), &form).await;
    assert_eq!((compter(&app, "signalements").await, recus()), (2, 1));
}

/// Éteint, comme en production par défaut : rien ne se voit, tout répond 404.
#[tokio::test]
async fn eteint_aucune_entree_et_404_partout() {
    let (app, a, _) = deux_ecoles().await;
    nommer(&app, A1, "Aline", "aline.un").await;
    nommer(&app, A2, "Bruno", "bruno.deux").await;
    dashu::annuaire::regler(&app.state.db, a, true)
        .await
        .unwrap();
    let mut a1 = app.logged_in(A1).await;
    let mut a2 = app.logged_in(A2).await;
    let mut admin = app.logged_in(ALICE).await;
    let mut direction = app.logged_in(ADMIN_A).await;
    let (id1, id2) = (app.user_id(A1).await, app.user_id(A2).await);
    let id = note(&mut a1, "ecole", "Exposé", "texte").await;
    let slug = app.share_space(A1, "ecole", A2).await;
    let espace = app.space_id(A1, "ecole").await;
    sqlx::query("INSERT INTO spaces (user_id, slug, name, color, icon, position) VALUES (?, 'projet', 'Projet', 'blue', 'home', 9)")
        .bind(id1)
        .execute(&app.state.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO space_invitations (space_id, user_id, invited_by, created_at) VALUES (?, ?, ?, 0)")
        .bind(app.space_id(A1, "projet").await)
        .bind(id2)
        .bind(id1)
        .execute(&app.state.db)
        .await
        .unwrap();

    // Aucune entrée, dans chaque page qui en a une une fois allumé.
    let mut pages = vec![
        direction.get("/ecole").await,
        admin.get("/settings/instance").await,
        admin.get("/settings/compte").await,
    ];
    for chemin in [
        format!("/e/{slug}/notes/{id}"),
        format!("/settings/spaces/{espace}/members"),
        "/settings/espaces".into(),
        "/settings/compte".into(),
        "/mon-ecole".into(),
    ] {
        pages.push(a2.get(&chemin).await);
    }
    for page in pages {
        assert_eq!(page.status, StatusCode::OK);
        for trace in ["/signaler/", "/bloquer/", "ignalement", "Signaler"] {
            assert!(!page.body.contains(trace), "« {trace} » affiché");
        }
    }

    // Pages et écritures : 404, rien n'est créé.
    for chemin in [
        format!("/signaler/note/{id}"),
        format!("/signaler/profil/{id1}"),
        format!("/signaler/espace/{espace}"),
        format!("/bloquer/{id1}"),
    ] {
        assert_eq!(a2.get(&chemin).await.status, StatusCode::NOT_FOUND);
        let envoi = a2.post(&chemin, &[("motif", "haine")]).await;
        assert_eq!(envoi.status, StatusCode::NOT_FOUND, "{chemin}");
    }
    for chemin in [SUIVI, "/suspendu"] {
        assert_eq!(a2.get(chemin).await.status, StatusCode::NOT_FOUND);
    }
    assert_eq!(admin.get(ADMIN).await.status, StatusCode::NOT_FOUND);
    for chemin in [
        format!("/debloquer/{id1}"),
        format!("{ADMIN}/1"),
        format!("/settings/instance/comptes/{id1}/reactiver"),
    ] {
        let envoi = admin
            .post(&chemin, &[("action", "classer"), ("raison", "x")])
            .await;
        assert_eq!(envoi.status, StatusCode::NOT_FOUND, "{chemin}");
    }
    let jeton = token(&app, ALICE, "app").await;
    for (methode, chemin) in [
        (Method::GET, "/api/v1/reports".to_string()),
        (Method::POST, "/api/v1/reports".into()),
        (Method::GET, "/api/v1/reports/reasons".into()),
        (Method::GET, "/api/v1/blocks".into()),
        (Method::GET, format!("/api/v1/blocks/{id1}")),
        (Method::PUT, format!("/api/v1/blocks/{id1}")),
        (Method::DELETE, format!("/api/v1/blocks/{id1}")),
    ] {
        let (statut, _) = app.api(methode, &chemin, None, Some(&jeton)).await;
        assert_eq!(statut, StatusCode::NOT_FOUND, "{chemin}");
    }
    assert_eq!(compter(&app, "signalements").await, 0);
    assert_eq!(compter(&app, "blocages").await, 0);
}

/// Le filtre de mots s'allume pour tout le processus : à part, lui aussi.
#[test]
fn eteint_aucun_mot_n_est_refuse() {
    lancer_seul("signalements::mots_eteints_seul");
}

#[tokio::test]
#[ignore = "lancé seul par le test précédent"]
async fn mots_eteints_seul() {
    let app = TestApp::new().await;
    let mut bob = app.logged_in(BOB).await;
    let form = [("first_name", "Connard"), ("last_name", "Test")];
    bob.post("/settings/profile", &form).await;
    let prenom: String = sqlx::query_scalar("SELECT first_name FROM users WHERE email = ?")
        .bind(BOB)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(prenom, "Connard");
    assert!(!dashu::mots::interdit("connard"));
    let _allume = app.avec_signalement();
    assert!(dashu::mots::interdit("connard"));
}

/// Les routes de l'app : fermées si le signalement est éteint, ouvertes en
/// lecture seule, tenues par le débit du compte, coupées par une suspension.
#[tokio::test]
async fn l_app_signale_et_bloque_dans_les_memes_limites() {
    let app = TestApp::new().await;
    let (_, _, note) = bob_partage_avec_alice(&app).await;
    let (acces, _) = telephone(&app, ALICE).await;
    let id_bob = app.user_id(BOB).await;
    let bloc = format!("/api/app/v1/blocks/{id_bob}");
    let corps = json!({ "type": "note", "id": note, "reason": "haine" });
    let routes = [
        (Method::GET, "/api/app/v1/reports"),
        (Method::POST, "/api/app/v1/reports"),
        (Method::GET, "/api/app/v1/reports/reasons"),
        (Method::GET, "/api/app/v1/blocks"),
        (Method::GET, bloc.as_str()),
        (Method::PUT, bloc.as_str()),
        (Method::DELETE, bloc.as_str()),
    ];
    for (methode, chemin) in &routes {
        let (statut, _) = app
            .api(methode.clone(), chemin, Some(corps.clone()), Some(&acces))
            .await;
        assert_eq!(statut, StatusCode::NOT_FOUND, "{methode} {chemin}");
    }

    let app = app.avec_signalement().avec_paiement().await;
    sqlx::query("UPDATE users SET essai_jusqu_au = 1 WHERE email = ?")
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    for (methode, chemin) in &routes {
        let (statut, recu) = app
            .api(methode.clone(), chemin, Some(corps.clone()), Some(&acces))
            .await;
        assert!(statut.is_success(), "{methode} {chemin} : {statut} {recu}");
    }
    assert_eq!(compter(&app, "signalements").await, 1);

    let id = app.user_id(ALICE).await;
    while app.state.debit_api.check_key(&id).is_ok() {}
    let (statut, _) = app
        .api(
            Method::POST,
            "/api/app/v1/reports",
            Some(corps.clone()),
            Some(&acces),
        )
        .await;
    assert_eq!(statut, StatusCode::TOO_MANY_REQUESTS);

    sqlx::query(
        "UPDATE users SET suspended_at = 1, suspension_motif = 'essai',
                session_epoch = session_epoch + 1 WHERE email = ?",
    )
    .bind(ALICE)
    .execute(&app.state.db)
    .await
    .unwrap();
    for (methode, chemin) in &routes {
        let (statut, _) = app
            .api(methode.clone(), chemin, Some(corps.clone()), Some(&acces))
            .await;
        assert_eq!(statut, StatusCode::UNAUTHORIZED, "{methode} {chemin}");
    }
}
