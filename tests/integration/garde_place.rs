//! La place d'un groupe est celle de son créateur (SPEC, « Quota de stockage ») :
//! au-dessus de son plafond, plus aucun fichier n'arrive dans ses groupes ; un
//! déplacement qui change la personne chez qui un fichier compte vérifie sa
//! place ; « Vider la corbeille » prend ce que d'anciens membres ont jeté ; un
//! départ qui laisse des fichiers prévient le créateur.

use crate::common::{
    ALICE, BOB, Client, TestApp, decrypt, device, fake_service, subscription, token,
};
use axum::http::{Method, StatusCode};
use dashu::{tools, worker};
use serde_json::json;

const CLAIRE: &str = "claire@example.test";
const AU_MEMBRE: &str = "Ce groupe n'a plus de place pour de nouveaux fichiers. Préviens la personne qui l'a créé : elle peut en libérer.";

async fn sql(app: &TestApp, texte: &str) {
    sqlx::raw_sql(texte).execute(&app.state.db).await.unwrap();
}

async fn nombre(app: &TestApp, texte: &str) -> i64 {
    sqlx::query_scalar(texte)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Un fichier de `size` octets, en base seulement. `expire` : dans Temporaire.
async fn fichier(
    app: &TestApp,
    email: &str,
    espace: i64,
    nom: &str,
    size: i64,
    expire: bool,
) -> i64 {
    sqlx::query(
        "INSERT INTO files (user_id, space_id, name, mime, size, sha256, storage_key, expires_at, created_at, updated_at)
         VALUES (?, ?, ?, 'text/plain', ?, 'x', ?, ?, 0, 0)",
    )
    .bind(app.user_id(email).await)
    .bind(espace)
    .bind(nom)
    .bind(size)
    .bind(format!("cle-{nom}"))
    .bind(expire.then_some(4_102_444_800_i64))
    .execute(&app.state.db)
    .await
    .unwrap()
    .last_insert_rowid()
}

async fn espace_de(app: &TestApp, fichier: i64) -> i64 {
    nombre(
        app,
        &format!("SELECT space_id FROM files WHERE id = {fichier}"),
    )
    .await
}

async fn ranger(client: &mut Client, quoi: &str, id: i64, vers: i64) {
    let r = client
        .post(
            &format!("/{quoi}/{id}/move"),
            &[("space_id", &vers.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
}

/// Alice (plafond 10 000 octets) partage École avec Bob et Claire.
async fn groupe() -> (TestApp, Client, Client, i64) {
    let app = TestApp::with_emails(&[CLAIRE]).await;
    let alice = app.logged_in(ALICE).await;
    let bob = app.logged_in(BOB).await;
    app.logged_in(CLAIRE).await;
    app.share_space(ALICE, "ecole", BOB).await;
    app.share_space(ALICE, "ecole", CLAIRE).await;
    sqlx::query("UPDATE users SET quota_bytes = 10000 WHERE email = ?")
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    let ecole = app.space_id(ALICE, "ecole").await;
    (app, alice, bob, ecole)
}

#[tokio::test]
async fn un_groupe_dont_le_createur_deborde_ne_recoit_plus_de_fichier() {
    let (app, mut alice, mut bob, ecole) = groupe().await;
    let tb = token(&app, BOB, "Bob").await;
    let (perso_alice, perso_bob) = (
        app.space_id(ALICE, "perso").await,
        app.space_id(BOB, "perso").await,
    );
    let gros = fichier(&app, ALICE, perso_alice, "gros.txt", 10_000, false).await;

    // Pile au plafond : le groupe reçoit encore. Deux vidéos de Bob, chacune avec
    // sa copie compressée : la première sort du groupe, la seconde attend.
    let mut videos = Vec::new();
    for nom in ["un.mov", "deux.mov"] {
        let envoi = bob.start_upload_in(nom, 4096, ecole).await;
        assert_eq!(envoi.status, StatusCode::CREATED, "{}", envoi.body);
        let fini = bob.put_chunk(&envoi.body, 0, &[9; 4096], true).await;
        assert_eq!(fini.status, StatusCode::CREATED, "{}", fini.body);
        let video = nombre(&app, "SELECT max(id) FROM files").await;
        let r = bob.post(&format!("/files/{video}/compress"), &[]).await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
        let tache = nombre(&app, "SELECT max(id) FROM jobs WHERE kind = 'compress'").await;
        videos.push((video, tache));
    }
    let finir = |tache: i64| {
        let dossier = tools::job_dir(&app.work_dir, tache);
        std::fs::write(dossier.join("started"), "").unwrap();
        worker::process_job(&dossier, &|spec, dossier, _| {
            std::fs::write(dossier.join(&spec.output), [1; 100]).map_err(|e| e.to_string())
        });
    };
    let (_, remplacer) = videos[0];
    finir(remplacer);
    tools::collect(&app.state).await.unwrap();
    let copie = nombre(
        &app,
        &format!("SELECT result_file_id FROM jobs WHERE id = {remplacer}"),
    )
    .await;
    ranger(&mut bob, "files", copie, perso_bob).await;
    let en_route = bob.start_upload_in("en-route.txt", 10, ecole).await;
    assert_eq!(en_route.status, StatusCode::CREATED, "{}", en_route.body);

    // Un octet de trop : plus rien n'arrive.
    sql(
        &app,
        &format!("UPDATE files SET size = 10001 WHERE id = {gros}"),
    )
    .await;
    let avant = nombre(
        &app,
        &format!("SELECT count(*) FROM files WHERE space_id = {ecole}"),
    )
    .await;
    let r = bob.put_chunk(&en_route.body, 0, &[1; 10], true).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(r.body.contains(AU_MEMBRE), "{}", r.body);
    assert_eq!(nombre(&app, "SELECT count(*) FROM uploads").await, 0);
    let r = bob.start_upload_in("non.txt", 1, ecole).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(r.body.contains(AU_MEMBRE), "{}", r.body);
    let r = alice.start_upload_in("non.txt", 1, ecole).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(r.body.contains("Tu dépasses ta place"), "{}", r.body);
    assert!(r.body.contains("Réglages › Données"), "{}", r.body);

    // Conversion finie trop tard, « Remplacer l'original » par une copie sortie.
    let (_, tardive) = videos[1];
    finir(tardive);
    tools::collect(&app.state).await.unwrap();
    let (etat, erreur): (String, Option<String>) =
        sqlx::query_as("SELECT status, error FROM jobs WHERE id = ?")
            .bind(tardive)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(
        (etat.as_str(), erreur.as_deref()),
        ("failed", Some(AU_MEMBRE))
    );
    let (code, _) = app
        .api(
            Method::POST,
            &format!("/api/v1/jobs/{remplacer}/replace"),
            None,
            Some(&tb),
        )
        .await;
    assert_eq!(code, StatusCode::PAYLOAD_TOO_LARGE);

    // Garder un fichier de Temporaire, ranger un fichier, un dossier.
    let temporaire = fichier(&app, BOB, perso_bob, "temporaire.txt", 5, true).await;
    let r = bob
        .post(
            &format!("/files/{temporaire}/keep"),
            &[("space_id", &ecole.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    let a_lui = fichier(&app, BOB, perso_bob, "a-lui.txt", 5, false).await;
    ranger(&mut bob, "files", a_lui, ecole).await;
    assert!(
        bob.get("/files")
            .await
            .body
            .contains("Ce groupe n&#39;a plus de place")
    );
    let slug: String = sqlx::query_scalar("SELECT slug FROM space_members WHERE user_id = ?")
        .bind(app.user_id(BOB).await)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let (code, corps) = app
        .api(
            Method::PATCH,
            &format!("/api/v1/files/{a_lui}"),
            Some(json!({ "space": slug })),
            Some(&tb),
        )
        .await;
    assert_eq!(code, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(corps["error"], AU_MEMBRE);
    let bob_id = app.user_id(BOB).await;
    sql(
        &app,
        &format!(
            "INSERT INTO folders (id, user_id, space_id, parent_id, name, created_at) VALUES
               (900, {bob_id}, {perso_bob}, NULL, 'Plein', 0), (901, {bob_id}, {perso_bob}, 900, 'Dessous', 0),
               (902, {bob_id}, {perso_bob}, NULL, 'Sans fichier', 0), (903, {bob_id}, {ecole}, NULL, 'Du groupe', 0);
             UPDATE files SET folder_id = 901 WHERE id = {a_lui};"
        ),
    )
    .await;
    ranger(&mut bob, "folders", 900, ecole).await;
    assert_eq!(espace_de(&app, a_lui).await, perso_bob);
    let espace_du_dossier = |id: i64| format!("SELECT space_id FROM folders WHERE id = {id}");
    assert_eq!(nombre(&app, &espace_du_dossier(900)).await, perso_bob);
    let apres = nombre(
        &app,
        &format!("SELECT count(*) FROM files WHERE space_id = {ecole}"),
    )
    .await;
    assert_eq!(apres, avant, "aucun fichier de plus dans le groupe");

    // Restent possibles : un dossier sans fichier, une note (son image reste où
    // elle est), ranger dans le groupe, la corbeille et retour, sortir.
    ranger(&mut bob, "folders", 902, ecole).await;
    assert_eq!(nombre(&app, &espace_du_dossier(902)).await, ecole);
    let creee = bob.post("/notes", &[]).await;
    let note: i64 = creee
        .location()
        .rsplit('/')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    bob.post(
        &format!("/notes/{note}"),
        &[
            ("title", "Image"),
            ("body_md", &format!("![](/files/{a_lui}/raw)")),
        ],
    )
    .await;
    ranger(&mut bob, "notes", note, ecole).await;
    assert_eq!(
        nombre(
            &app,
            &format!("SELECT space_id FROM notes WHERE id = {note}")
        )
        .await,
        ecole
    );
    assert_eq!(espace_de(&app, a_lui).await, perso_bob);
    let (video, _) = videos[0];
    let r = bob
        .post(
            &format!("/files/{video}/move"),
            &[("space_id", &ecole.to_string()), ("folder_id", "903")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(
        nombre(
            &app,
            &format!("SELECT folder_id FROM files WHERE id = {video}")
        )
        .await,
        903
    );
    bob.post(&format!("/files/{video}/delete"), &[]).await;
    assert_ne!(espace_de(&app, video).await, ecole);
    bob.post(&format!("/settings/trash/fichier/{video}/restore"), &[])
        .await;
    assert_eq!(espace_de(&app, video).await, ecole);
    ranger(&mut bob, "files", video, perso_bob).await;
    assert_eq!(espace_de(&app, video).await, perso_bob);

    // Alice fait de la place : le groupe reçoit de nouveau.
    sql(
        &app,
        &format!("UPDATE files SET size = 9000 WHERE id = {gros}"),
    )
    .await;
    ranger(&mut bob, "files", video, ecole).await;
    assert_eq!(espace_de(&app, video).await, ecole);
}

/// Ranger chez soi le fichier d'un membre le fait compter chez soi : la place se
/// vérifie, seul, dans un dossier, ou par l'API.
#[tokio::test]
async fn un_fichier_qui_change_de_compte_doit_y_tenir() {
    let (app, mut alice, mut bob, ecole) = groupe().await;
    let ta = token(&app, ALICE, "Alice").await;
    let (perso, entreprise) = (
        app.space_id(ALICE, "perso").await,
        app.space_id(ALICE, "entreprise").await,
    );
    let bob_id = app.user_id(BOB).await;
    let sien = fichier(&app, ALICE, perso, "sien.txt", 5000, false).await;
    let gros = fichier(&app, BOB, ecole, "gros.txt", 6000, false).await;
    let petit = fichier(&app, BOB, ecole, "petit.txt", 4000, false).await;

    ranger(&mut alice, "files", gros, perso).await;
    assert_eq!(espace_de(&app, gros).await, ecole);
    assert!(alice.get("/files").await.body.contains("Espace plein"));
    let (code, _) = app
        .api(
            Method::PATCH,
            &format!("/api/v1/files/{gros}"),
            Some(json!({ "space": "perso" })),
            Some(&ta),
        )
        .await;
    assert_eq!(code, StatusCode::PAYLOAD_TOO_LARGE);
    // Dans un dossier, c'est la somme qui compte : 4 000 passe, 10 000 non.
    sql(
        &app,
        &format!(
            "INSERT INTO folders (id, user_id, space_id, name, created_at) VALUES (900, {bob_id}, {ecole}, 'Lot', 0);
             UPDATE files SET folder_id = 900 WHERE id IN ({gros}, {petit});"
        ),
    )
    .await;
    ranger(&mut alice, "folders", 900, perso).await;
    assert_eq!(espace_de(&app, petit).await, ecole);
    sql(
        &app,
        &format!("UPDATE files SET folder_id = NULL WHERE id = {gros}"),
    )
    .await;
    ranger(&mut alice, "folders", 900, perso).await;
    assert_eq!(espace_de(&app, petit).await, perso);

    // Bob parti, son gros fichier compte déjà chez Alice : elle déborde, et le
    // range quand même entre ses propres espaces, comme les siens.
    bob.post(&format!("/settings/spaces/{ecole}/leave"), &[])
        .await;
    ranger(&mut alice, "files", gros, perso).await;
    assert_eq!(espace_de(&app, gros).await, perso);
    ranger(&mut alice, "files", sien, entreprise).await;
    assert_eq!(espace_de(&app, sien).await, entreprise);
}

#[tokio::test]
async fn vider_efface_ce_qu_un_ancien_membre_a_jete_jamais_ce_qu_un_membre_a_jete() {
    let (app, mut alice, mut bob, ecole) = groupe().await;
    let mut claire = app.logged_in(CLAIRE).await;
    let de_bob = fichier(&app, BOB, ecole, "bob.txt", 10, false).await;
    let de_claire = fichier(&app, CLAIRE, ecole, "claire.txt", 10, false).await;
    let d_alice = fichier(&app, ALICE, ecole, "alice.txt", 10, false).await;
    for (client, id) in [
        (&mut bob, de_bob),
        (&mut claire, de_claire),
        (&mut alice, d_alice),
    ] {
        client.post(&format!("/files/{id}/delete"), &[]).await;
    }
    let corbeille = "/e/ecole/files?dossier=corbeille";
    let page = alice.get(corbeille).await.body;
    assert!(
        page.contains("1 élément que tu as supprimé sera effacé"),
        "{page}"
    );
    assert!(page.contains("2 autres éléments restent."), "{page}");

    bob.post(&format!("/settings/spaces/{ecole}/leave"), &[])
        .await;
    let page = alice.get(corbeille).await.body;
    assert!(
        page.contains("2 éléments, dont 1 supprimé par d'anciens membres, seront effacés"),
        "{page}"
    );
    assert!(page.contains("1 autre élément reste."), "{page}");

    // Un membre ne vide que ce qu'il a jeté : rien de Bob ni d'Alice.
    let reste = "SELECT count(*) FROM files";
    let slug = "/settings/trash/empty";
    claire
        .with_header("x-espace", "perso")
        .post(slug, &[])
        .await;
    assert_eq!(nombre(&app, reste).await, 2);
    let encore = fichier(&app, CLAIRE, ecole, "claire2.txt", 10, false).await;
    claire.post(&format!("/files/{encore}/delete"), &[]).await;
    alice.with_header("x-espace", "ecole").post(slug, &[]).await;
    let garde: Vec<i64> = sqlx::query_scalar("SELECT id FROM files")
        .fetch_all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(garde, [encore], "seul reste ce que Claire a jeté");
}

#[tokio::test]
async fn un_depart_qui_laisse_des_fichiers_previent_le_createur() {
    let (app, mut alice, mut bob, ecole) = groupe().await;
    let mut claire = app.logged_in(CLAIRE).await;
    let (origine, recus) = fake_service(&app).await;
    let mut telephone = device();
    let r = alice
        .post_json(
            "/settings/notifications/abonnement",
            &subscription(&format!("{origine}/alice"), &telephone),
        )
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    fichier(&app, BOB, ecole, "secret-un.txt", 1024, false).await;
    fichier(&app, BOB, ecole, "secret-deux.txt", 1024, false).await;

    // Claire part la première, sans fichier : rien ne doit partir pour elle.
    for client in [&mut claire, &mut bob] {
        let r = client
            .post(&format!("/settings/spaces/{ecole}/leave"), &[])
            .await;
        assert_eq!(r.status, StatusCode::SEE_OTHER);
    }
    for _ in 0..100 {
        if !recus.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let recus = recus.lock().unwrap().clone();
    assert_eq!(recus.len(), 1);
    let message = decrypt(&mut telephone, &recus[0].2);
    assert!(
        message["title"].as_str().unwrap().contains(" a quitté « "),
        "{message}"
    );
    assert_eq!(
        message["body"],
        "Ses 2 fichiers (2 Ko) restent et comptent dans ta place."
    );
    assert_eq!(message["url"], format!("/settings/spaces/{ecole}/members"));
    assert!(!message.to_string().contains("secret"), "{message}");
}
