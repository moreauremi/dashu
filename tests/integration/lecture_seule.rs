//! Lecture seule (SPEC, « Lecture seule ») : dans un espace partagé, l'auteur
//! d'une note ou d'un fichier choisit si les autres peuvent le modifier. Un
//! test par chemin d'écriture (src/verrou.rs) : la réponse, puis la base.

use crate::api_contenu::tool;
use crate::app_connexion::{editeur, telephone};
use crate::common::{ALICE, BOB, Client, PASSWORD, TestApp, TestResponse, token};
use crate::md_depose::{bilan, deposer, question};
use crate::notes_direct::{note_in, open, recv, recv_type, send, step};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

const FERME: StatusCode = StatusCode::LOCKED;
const EVE: &str = "eve@example.test";

/// École, à Alice, partagée avec Bob. Une note et un fichier d'Alice dedans,
/// en lecture seule pour les autres.
struct Cas {
    app: TestApp,
    alice: Client,
    bob: Client,
    ecole: i64,
    /// Le slug d'École chez Bob.
    chez_bob: String,
    note: i64,
    fichier: i64,
}

async fn cas() -> Cas {
    let app = TestApp::with_emails(&[EVE]).await;
    let mut alice = app.logged_in(ALICE).await;
    let bob = app.logged_in(BOB).await;
    let chez_bob = app.share_space(ALICE, "ecole", BOB).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let note = note_in(&app, ALICE, "ecole", "Texte d'Alice").await;
    let fichier = envoyer(&mut alice, "cours.pdf", ecole).await;
    regler(&mut alice, "notes", note, "oui").await;
    regler(&mut alice, "files", fichier, "oui").await;
    Cas {
        app,
        alice,
        bob,
        ecole,
        chez_bob,
        note,
        fichier,
    }
}

async fn envoyer(c: &mut Client, nom: &str, space: i64) -> i64 {
    let r = deposer(c, nom, b"%PDF-1.4 contenu", space, "").await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    r.header("x-file-id").parse().unwrap()
}

async fn regler(c: &mut Client, genre: &str, id: i64, seule: &str) {
    let r = c
        .post(&format!("/{genre}/{id}/lecture-seule"), &[("seule", seule)])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
}

/// Une note écrite par ce compte dans l'espace `slug`.
async fn note_de(c: &mut Client, slug: &str, texte: &str) -> i64 {
    let r = c.post(&format!("/e/{slug}/notes"), &[]).await;
    let id = r.location().rsplit('/').next().unwrap().parse().unwrap();
    assert_eq!(ecrire(c, id, texte).await.status, StatusCode::OK);
    id
}

async fn ecrire(c: &mut Client, note: i64, texte: &str) -> TestResponse {
    c.post(
        &format!("/notes/{note}"),
        &[("title", "Titre"), ("body_md", texte)],
    )
    .await
}

/// La page, une fois arrivé dans le bon espace.
async fn page(c: &mut Client, chemin: &str) -> String {
    let mut r = c.get(chemin).await;
    if r.status == StatusCode::SEE_OTHER {
        r = c.follow(r).await;
    }
    assert_eq!(r.status, StatusCode::OK, "{chemin}");
    r.body
}

/// Toute la ligne, en texte, et ses tags : rien ne doit y bouger après un refus.
async fn ligne(app: &TestApp, table: &str, id: i64) -> String {
    let colonnes: String = sqlx::query_scalar(
        "SELECT group_concat('quote(\"' || name || '\")', ' || ''|'' || ') FROM pragma_table_info(?)",
    )
    .bind(table)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let (tags, cle) = match table {
        "notes" => ("note_tags", "note_id"),
        _ => ("file_tags", "file_id"),
    };
    let sql = format!(
        "SELECT {colonnes} || '|' || (SELECT count(*) FROM {tags} WHERE {cle} = {id})
           FROM {table} WHERE id = {id}"
    );
    sqlx::query_scalar(&sql)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn nombre(app: &TestApp, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn executer(app: &TestApp, sql: &str) {
    sqlx::raw_sql(sql).execute(&app.state.db).await.unwrap();
}

/// La note et le fichier du cas, tels qu'ils sont en base.
async fn etat(c: &Cas) -> (String, String) {
    (
        ligne(&c.app, "notes", c.note).await,
        ligne(&c.app, "files", c.fichier).await,
    )
}

// ---------------------------------------------------------------------
// Le réglage
// ---------------------------------------------------------------------

#[tokio::test]
async fn l_auteur_et_le_proprietaire_choisissent_et_le_choix_est_reversible() {
    let mut c = cas().await;
    // Modifiable d'office.
    let libre = note_in(&c.app, ALICE, "ecole", "Libre").await;
    let r = ecrire(&mut c.bob, libre, "Bob").await;
    assert_eq!(r.status, StatusCode::OK);

    // Un autre membre ne choisit pas, que l'élément soit ouvert ou fermé.
    for (genre, id) in [("notes", libre), ("notes", c.note), ("files", c.fichier)] {
        for seule in ["oui", "non"] {
            let chemin = format!("/{genre}/{id}/lecture-seule");
            let r = c.bob.post(&chemin, &[("seule", seule)]).await;
            assert_eq!(r.status, FERME, "{chemin} {seule}");
        }
    }

    // Une note de Bob, chez Alice : Bob ferme, Alice (propriétaire) écrit et rouvre.
    let de_bob = note_de(&mut c.bob, &c.chez_bob, "Bob").await;
    regler(&mut c.bob, "notes", de_bob, "oui").await;
    let r = ecrire(&mut c.alice, de_bob, "Alice").await;
    assert_eq!(r.status, StatusCode::OK, "la propriétaire écrit toujours");
    regler(&mut c.alice, "notes", de_bob, "non").await;

    // Rouverte par Alice, sa note redevient modifiable par Bob.
    regler(&mut c.alice, "notes", c.note, "non").await;
    let r = ecrire(&mut c.bob, c.note, "Bob").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(c.app.note_text(c.note).await.1, "Bob");

    // Un choix inconnu, et un espace que personne ne partage.
    let chemin = format!("/notes/{}/lecture-seule", c.note);
    let r = c.alice.post(&chemin, &[("seule", "x")]).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let privee = note_in(&c.app, ALICE, "entreprise", "Privée").await;
    let chemin = format!("/notes/{privee}/lecture-seule");
    let r = c.alice.post(&chemin, &[("seule", "oui")]).await;
    assert_eq!(r.status, FERME, "rien à régler hors d'un espace partagé");
    let html = page(&mut c.alice, &format!("/notes/{privee}")).await;
    assert!(!html.contains(&chemin));
}

#[tokio::test]
async fn sans_acces_rien_ne_dit_que_l_element_existe() {
    let c = cas().await;
    c.app.add_user(EVE).await;
    let mut eve = c.app.logged_in(EVE).await;
    for (genre, id) in [("notes", c.note), ("files", c.fichier)] {
        for (suite, champs) in [
            ("lecture-seule", vec![("seule", "non")]),
            ("copier", vec![]),
            ("delete", vec![]),
        ] {
            let vrai = eve.post(&format!("/{genre}/{id}/{suite}"), &champs).await;
            let faux = eve.post(&format!("/{genre}/999999/{suite}"), &champs).await;
            assert_eq!(vrai.status, StatusCode::NOT_FOUND, "{genre} {suite}");
            assert_eq!(faux.status, StatusCode::NOT_FOUND, "{genre} {suite}");
            assert!(!vrai.body.contains("ecture seule"), "{genre} {suite}");
        }
    }
    let t = token(&c.app, EVE, "Essai").await;
    for chemin in [
        format!("/api/v1/notes/{}", c.note),
        format!("/api/v1/files/{}", c.fichier),
    ] {
        let (statut, _) = c.app.api(Method::DELETE, &chemin, None, Some(&t)).await;
        assert_eq!(statut, StatusCode::NOT_FOUND, "{chemin}");
    }
    let addr = c.app.serve().await;
    let vrai = open(addr, &eve, c.note, None).await.err();
    let faux = open(addr, &eve, 999_999, None).await.err();
    assert_eq!(vrai, Some(StatusCode::NOT_FOUND));
    assert_eq!(vrai, faux);
}

// ---------------------------------------------------------------------
// Ce que l'autre membre voit et garde
// ---------------------------------------------------------------------

#[tokio::test]
async fn l_autre_membre_voit_pourquoi_et_aucun_bouton_mort() {
    let mut c = cas().await;
    let (note, fichier) = (c.note, c.fichier);
    let html = page(&mut c.bob, &format!("/notes/{note}")).await;
    assert!(
        html.contains("Seul le propriétaire de l'espace (")
            || html.contains("Seul le propriétaire de l&#39;espace ("),
        "{html}"
    );
    assert!(html.contains("Texte d"));
    for mort in ["delete", "pin", "tags", "lecture-seule"] {
        let mort = format!("/notes/{note}/{mort}");
        assert!(!html.contains(&mort), "{mort}");
    }
    for mort in ["data-edit-toggle", "js/editor.js", "sheet-supprimer"] {
        assert!(!html.contains(mort), "{mort}");
    }
    let html = page(&mut c.bob, &format!("/files/{fichier}")).await;
    assert!(html.contains("Lecture seule"));
    for mort in ["delete", "rename", "tags", "share", "lecture-seule"] {
        let mort = format!("/files/{fichier}/{mort}");
        assert!(!html.contains(&mort), "{mort}");
    }
    let html = page(&mut c.bob, &format!("/e/{}/files", c.chez_bob)).await;
    assert_eq!(html.matches(" data-ferme").count(), 1);
    assert!(!html.contains(&format!("/files/{fichier}/delete")));
    assert!(html.contains(&format!("/files/{fichier}/copier")));

    // L'autrice garde tout, et voit son choix.
    let html = page(&mut c.alice, &format!("/notes/{note}")).await;
    assert!(html.contains("data-edit-toggle"));
    assert!(html.contains(&format!("/notes/{note}/lecture-seule")));
    let html = page(&mut c.alice, "/e/ecole/files").await;
    assert!(html.contains("data-seule=\"oui\""));
    assert!(html.contains(&format!("/files/{fichier}/lecture-seule")));
}

#[tokio::test]
async fn l_autre_membre_telecharge_et_copie_chez_lui() {
    let mut c = cas().await;
    for chemin in [
        format!("/notes/{}/download.md", c.note),
        format!("/files/{}/download", c.fichier),
    ] {
        assert_eq!(c.bob.get(&chemin).await.status, StatusCode::OK, "{chemin}");
    }
    let avant = etat(&c).await;
    let perso = c.app.space_id(BOB, "perso").await;
    let bob = c.app.user_id(BOB).await;
    for chemin in [
        format!("/notes/{}/copier", c.note),
        format!("/files/{}/copier", c.fichier),
    ] {
        let r = c.bob.post(&chemin, &[]).await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{chemin} : {}", r.body);
        assert!(r.location().starts_with("/e/perso/"), "{}", r.location());
    }
    // À lui, dans son Perso, modifiables ; les originaux ne bougent pas.
    let id = |table: &str| {
        format!(
            "SELECT id FROM {table} WHERE user_id = {bob} AND space_id = {perso} AND lecture_seule = 0"
        )
    };
    let note = nombre(&c.app, &id("notes")).await;
    assert_eq!(c.app.note_text(note).await.1, "Texte d'Alice");
    let r = ecrire(&mut c.bob, note, "Bob").await;
    assert_eq!(r.status, StatusCode::OK);
    let fichier = nombre(&c.app, &id("files")).await;
    let lu = c.bob.get(&format!("/files/{fichier}/download")).await;
    assert_eq!(lu.body, "%PDF-1.4 contenu");
    assert_eq!(avant, etat(&c).await);
}

#[tokio::test]
async fn une_copie_au_dela_du_quota_est_refusee_et_ne_laisse_rien() {
    let mut c = cas().await;
    let bob = c.app.user_id(BOB).await;
    let sql = format!("UPDATE users SET quota_bytes = 1 WHERE id = {bob}");
    executer(&c.app, &sql).await;
    let avant = c.app.stored_files().len();
    let chemin = format!("/files/{}/copier", c.fichier);
    let r = c.bob.post(&chemin, &[]).await;
    assert!(r.status.is_client_error(), "{}", r.status);
    assert_eq!(nombre(&c.app, "SELECT count(*) FROM files").await, 1);
    assert_eq!(c.app.stored_files().len(), avant, "aucun contenu orphelin");
}

// ---------------------------------------------------------------------
// Les pages du site
// ---------------------------------------------------------------------

#[tokio::test]
async fn les_pages_refusent_toute_ecriture_d_une_note() {
    let mut c = cas().await;
    let base = format!("/notes/{}", c.note);
    let r = c
        .alice
        .post(&format!("{base}/tags"), &[("name", "réseau")])
        .await;
    assert_eq!(r.status, StatusCode::OK);
    let tag = nombre(&c.app, "SELECT tag_id FROM note_tags").await;
    let perso = c.app.space_id(BOB, "perso").await.to_string();
    let avant = etat(&c).await;
    for (suite, champs) in [
        ("", vec![("title", "x"), ("body_md", "y")]),
        ("/pin", vec![]),
        ("/move", vec![("space_id", perso.as_str())]),
        ("/folder", vec![("folder_id", "")]),
        ("/tags", vec![("name", "bob")]),
        ("/delete", vec![]),
    ] {
        let r = c.bob.post(&format!("{base}{suite}"), &champs).await;
        assert_eq!(r.status, FERME, "{suite} : {}", r.body);
        assert_eq!(avant, etat(&c).await, "{suite}");
    }
    let r = c.bob.delete(&format!("{base}/tags/{tag}")).await;
    assert_eq!(r.status, FERME);
    assert_eq!(avant, etat(&c).await);
}

#[tokio::test]
async fn les_pages_refusent_toute_ecriture_d_un_fichier() {
    let mut c = cas().await;
    let base = format!("/files/{}", c.fichier);
    for (suite, champ) in [("tags", ("name", "réseau")), ("share", ("duree", "1j"))] {
        let r = c.alice.post(&format!("{base}/{suite}"), &[champ]).await;
        assert_eq!(r.status, StatusCode::OK, "{suite}");
    }
    let tag = nombre(&c.app, "SELECT tag_id FROM file_tags").await;
    let lien = nombre(&c.app, "SELECT id FROM share_links").await;
    let perso = c.app.space_id(BOB, "perso").await.to_string();
    let avant = etat(&c).await;
    for (suite, champs) in [
        ("rename".to_string(), vec![("name", "bob")]),
        ("move".to_string(), vec![("space_id", perso.as_str())]),
        ("tags".to_string(), vec![("name", "bob")]),
        ("share".to_string(), vec![("duree", "1j")]),
        (format!("share/{lien}/revoke"), vec![]),
        ("delete".to_string(), vec![]),
    ] {
        let r = c.bob.post(&format!("{base}/{suite}"), &champs).await;
        assert_eq!(r.status, FERME, "{suite} : {}", r.body);
        assert_eq!(avant, etat(&c).await, "{suite}");
    }
    let r = c.bob.delete(&format!("{base}/tags/{tag}")).await;
    assert_eq!(r.status, FERME);
    assert_eq!(avant, etat(&c).await);
    let liens = nombre(&c.app, "SELECT count(*) FROM share_links").await;
    assert_eq!(liens, 1);
}

#[tokio::test]
async fn un_md_en_lecture_seule_ne_devient_pas_une_note() {
    let mut c = cas().await;
    let sql = format!(
        "UPDATE files SET name = 'plan.md', mime = 'text/markdown' WHERE id = {}",
        c.fichier
    );
    executer(&c.app, &sql).await;
    let avant = etat(&c).await;
    c.bob.post(&format!("/files/{}/note", c.fichier), &[]).await;
    let t = token(&c.app, BOB, "Essai").await;
    let chemin = format!("/api/v1/files/{}/note", c.fichier);
    let (statut, corps) = c.app.api(Method::POST, &chemin, None, Some(&t)).await;
    assert_eq!(statut, StatusCode::FORBIDDEN, "{corps}");
    assert_eq!(avant, etat(&c).await);
    assert_eq!(nombre(&c.app, "SELECT count(*) FROM notes").await, 1);
}

#[tokio::test]
async fn meme_nom_garde_les_deux() {
    let mut c = cas().await;
    let avant = etat(&c).await;
    let q = question(&mut c.bob, &["cours.pdf"], c.ecole).await.unwrap();
    let html = q["html"].as_str().unwrap();
    assert!(html.contains("lecture seule"), "{html}");
    assert!(!html.contains("value=\"remplacer\""), "{html}");
    // Une page qui demanderait quand même le remplacement.
    let suite = format!("&remplace=fichier-{}", c.fichier);
    let r = deposer(&mut c.bob, "cours.pdf", b"%PDF-1.4 bob", c.ecole, &suite).await;
    assert_eq!(bilan(&r)["garde"], true, "{}", r.body);
    assert_eq!(avant, etat(&c).await);
    // L'autrice remplace le sien : le nouveau garde le réglage.
    let r = deposer(&mut c.alice, "cours.pdf", b"%PDF-1.4 deux", c.ecole, &suite).await;
    let neuf = r.header("x-file-id");
    let sql = format!("SELECT lecture_seule FROM files WHERE id = {neuf}");
    assert_eq!(nombre(&c.app, &sql).await, 1);
}

#[tokio::test]
async fn remplacer_l_original_est_refuse() {
    let mut c = cas().await;
    let bob = c.app.user_id(BOB).await;
    let resultat = envoyer(&mut c.bob, "cours compressé.pdf", c.ecole).await;
    let sql = format!(
        "INSERT INTO jobs (user_id, space_id, file_id, result_file_id, kind, source_name, source_size, status, created_at, updated_at)
         VALUES ({bob}, {}, {}, {resultat}, 'compress', 'cours.pdf', 16, 'done', 0, 0)",
        c.ecole, c.fichier
    );
    executer(&c.app, &sql).await;
    let tache = nombre(&c.app, "SELECT max(id) FROM jobs").await;
    let avant = etat(&c).await;
    let route = format!("/files/jobs/{tache}/replace");
    let r = c.bob.post(&route, &[]).await;
    assert_eq!(r.status, FERME, "{}", r.body);
    let t = token(&c.app, BOB, "Essai").await;
    let chemin = format!("/api/v1/jobs/{tache}/replace");
    let (statut, corps) = c.app.api(Method::POST, &chemin, None, Some(&t)).await;
    assert_eq!(statut, StatusCode::FORBIDDEN, "{corps}");
    assert_eq!(avant, etat(&c).await);
    for chemin in ["/files/jobs".to_string(), format!("/files/{resultat}")] {
        let html = page(&mut c.bob, &chemin).await;
        assert!(!html.contains(&route), "{chemin} : bouton mort");
    }
}

// ---------------------------------------------------------------------
// Dossiers et corbeille
// ---------------------------------------------------------------------

#[tokio::test]
async fn un_dossier_qui_en_contient_ne_part_pas() {
    let mut c = cas().await;
    let alice = c.app.user_id(ALICE).await;
    // La note est dans un sous-dossier : l'arborescence entière est lue.
    let sql = format!(
        "INSERT INTO folders (id, user_id, space_id, parent_id, name, created_at) VALUES
           (900, {alice}, {ecole}, NULL, 'Réseaux', 0), (901, {alice}, {ecole}, 900, 'TP', 0);
         UPDATE notes SET folder_id = 901 WHERE id = {note};",
        ecole = c.ecole,
        note = c.note,
    );
    executer(&c.app, &sql).await;
    let avant = etat(&c).await;
    for contenu in ["supprimer", "remonter"] {
        let r = c
            .bob
            .post("/folders/900/delete", &[("contenu", contenu)])
            .await;
        assert_eq!(r.status, FERME, "{contenu}");
    }
    let t = token(&c.app, BOB, "Essai").await;
    let (statut, corps) = c
        .app
        .api(Method::DELETE, "/api/v1/folders/900", None, Some(&t))
        .await;
    assert_eq!(statut, StatusCode::FORBIDDEN, "{corps}");
    let perso = c.app.space_id(BOB, "perso").await.to_string();
    c.bob
        .post("/folders/900/move", &[("space_id", perso.as_str())])
        .await;
    assert_eq!(avant, etat(&c).await);
    let restent = format!("SELECT count(*) FROM folders WHERE space_id = {}", c.ecole);
    assert_eq!(nombre(&c.app, &restent).await, 2);
    // La propriétaire, elle, le supprime.
    let r = c
        .alice
        .post("/folders/900/delete", &[("contenu", "supprimer")])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
}

#[tokio::test]
async fn la_corbeille_ne_rend_ni_n_efface_l_element_d_un_autre() {
    let mut c = cas().await;
    for chemin in [
        format!("/notes/{}/delete", c.note),
        format!("/files/{}/delete", c.fichier),
    ] {
        let r = c.alice.post(&chemin, &[]).await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{chemin}");
    }
    let avant = etat(&c).await;
    let t = token(&c.app, BOB, "Essai").await;
    for (genre, id) in [("note", c.note), ("fichier", c.fichier)] {
        for geste in ["restore", "erase"] {
            let chemin = format!("/settings/trash/{genre}/{id}/{geste}");
            let r = c.bob.post(&chemin, &[]).await;
            assert_eq!(r.status, FERME, "{chemin}");
        }
        let chemin = format!("/api/v1/trash/{genre}/{id}/restore");
        let (statut, corps) = c.app.api(Method::POST, &chemin, None, Some(&t)).await;
        assert_eq!(statut, StatusCode::FORBIDDEN, "{genre} : {corps}");
    }
    // « Vider » saute ce qui n'est pas à lui.
    let r = c.bob.post("/settings/trash/empty", &[]).await;
    assert!(!r.status.is_server_error(), "{}", r.status);
    assert_eq!(avant, etat(&c).await);
    let chemin = format!("/settings/trash/note/{}/restore", c.note);
    let r = c.alice.post(&chemin, &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let sql = format!(
        "SELECT count(*) FROM notes WHERE id = {} AND deleted_at IS NULL",
        c.note
    );
    assert_eq!(nombre(&c.app, &sql).await, 1);
}

// ---------------------------------------------------------------------
// API, connecteur, app
// ---------------------------------------------------------------------

#[tokio::test]
async fn l_api_refuse() {
    let c = cas().await;
    let t = token(&c.app, BOB, "Essai").await;
    let avant = etat(&c).await;
    let n = format!("/api/v1/notes/{}", c.note);
    let f = format!("/api/v1/files/{}", c.fichier);
    let liens = format!("{f}/shares");
    for (methode, chemin, corps) in [
        (Method::PATCH, &n, Some(json!({ "title": "x" }))),
        (Method::PATCH, &n, Some(json!({ "body_md": "x" }))),
        (Method::PATCH, &n, Some(json!({ "append": "x" }))),
        (Method::PATCH, &n, Some(json!({ "pinned": true }))),
        (Method::PATCH, &n, Some(json!({ "space": "perso" }))),
        (Method::PATCH, &n, Some(json!({ "add_tags": ["x"] }))),
        (Method::DELETE, &n, None),
        (Method::PATCH, &f, Some(json!({ "name": "x.pdf" }))),
        (Method::PATCH, &f, Some(json!({ "space": "perso" }))),
        (Method::PATCH, &f, Some(json!({ "add_tags": ["x"] }))),
        (Method::POST, &liens, Some(json!({ "duration": "1j" }))),
        (Method::DELETE, &f, None),
    ] {
        let quoi = format!("{methode} {chemin} {corps:?}");
        let (statut, rendu) = c.app.api(methode, chemin, corps, Some(&t)).await;
        assert_eq!(statut, StatusCode::FORBIDDEN, "{quoi} : {rendu}");
        assert_eq!(avant, etat(&c).await, "{quoi}");
    }
    let (statut, lu) = c.app.api(Method::GET, &n, None, Some(&t)).await;
    assert_eq!(statut, StatusCode::OK);
    assert_eq!(lu["body_md"], "Texte d'Alice");
}

#[tokio::test]
async fn le_connecteur_refuse() {
    let c = cas().await;
    let t = token(&c.app, BOB, "Essai").await;
    let (note, fichier) = (c.note, c.fichier);
    let avant = etat(&c).await;
    for (nom, arguments) in [
        ("modifier_note", json!({ "id": note, "append": "x" })),
        ("remplacer_note", json!({ "id": note, "body_md": "x" })),
        ("deplacer_note", json!({ "id": note, "space": "perso" })),
        ("ranger_note", json!({ "id": note, "folder": null })),
        ("supprimer_note", json!({ "id": note })),
        (
            "modifier_fichier",
            json!({ "id": fichier, "name": "x.pdf" }),
        ),
        ("creer_lien", json!({ "id": fichier, "duration": "1j" })),
        ("supprimer_fichier", json!({ "id": fichier })),
    ] {
        let rendu: Value = tool(&c.app, &t, nom, arguments).await;
        assert_eq!(rendu["isError"], true, "{nom} : {rendu}");
        assert!(
            rendu.to_string().contains("lecture seule"),
            "{nom} : {rendu}"
        );
        assert_eq!(avant, etat(&c).await, "{nom}");
    }
}

#[tokio::test]
async fn l_app_recoit_un_refus_qu_elle_connait() {
    let mut c = cas().await;
    let (acces, _) = telephone(&c.app, BOB).await;
    let chemin = format!("/api/app/v1/notes/{}", c.note);
    let (statut, _) = c.app.api(Method::GET, &chemin, None, Some(&acces)).await;
    assert_eq!(statut, StatusCode::OK, "elle se lit toujours");
    let corps = Some(json!({ "title": "x" }));
    let (statut, rendu) = c.app.api(Method::PATCH, &chemin, corps, Some(&acces)).await;
    assert_eq!(statut, StatusCode::FORBIDDEN, "{rendu}");
    let billet = format!("{chemin}/editeur");
    let (statut, rendu) = c.app.api(Method::POST, &billet, None, Some(&acces)).await;
    assert_eq!(statut, StatusCode::FORBIDDEN, "{rendu}");

    // Vue web déjà ouverte quand Alice ferme la note : la page est refusée aussi.
    regler(&mut c.alice, "notes", c.note, "non").await;
    let mut vue = editeur(&c.app, &acces, c.note).await;
    regler(&mut c.alice, "notes", c.note, "oui").await;
    let r = vue.get(&format!("/app/notes/{}", c.note)).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
}

// ---------------------------------------------------------------------
// Édition à plusieurs
// ---------------------------------------------------------------------

fn etape(version: i64, client: &str, doc: &str) -> Value {
    json!({ "type": "steps", "version": version, "steps": [step(1)], "clientID": client,
            "doc": doc, "title": "Titre" })
}

#[tokio::test]
async fn fermee_pendant_qu_un_autre_ecrit() {
    let mut c = cas().await;
    regler(&mut c.alice, "notes", c.note, "non").await;
    let addr = c.app.serve().await;
    let mut a = open(addr, &c.alice, c.note, None).await.unwrap();
    recv(&mut a).await;
    let mut b = open(addr, &c.bob, c.note, None).await.unwrap();
    recv(&mut b).await;
    send(&mut b, etape(0, "b", "Écrit par Bob")).await;
    assert_eq!(recv_type(&mut a, "steps").await["type"], "steps");
    let r = ecrire(&mut c.bob, c.note, "Écrit par Bob").await;
    assert_eq!(r.status, StatusCode::OK);

    regler(&mut c.alice, "notes", c.note, "oui").await;
    // Bob l'apprend sans rien envoyer, puis son canal se ferme.
    let ferme = recv_type(&mut b, "locked").await;
    let message = ferme["message"].as_str().unwrap();
    assert!(message.contains("lecture seule"), "{ferme}");
    assert!(recv(&mut b).await.is_null(), "le canal se ferme");
    let texte = c.app.note_text(c.note).await.1;
    assert_eq!(texte, "Écrit par Bob", "rien n'est perdu");

    // L'envoi classique et un nouveau canal n'écrivent plus.
    let avant = etat(&c).await;
    assert_eq!(ecrire(&mut c.bob, c.note, "après").await.status, FERME);
    let mut b = open(addr, &c.bob, c.note, None).await.unwrap();
    assert_eq!(recv_type(&mut b, "locked").await["type"], "locked");
    assert!(recv(&mut b).await.is_null());
    assert_eq!(avant, etat(&c).await);

    // Alice, elle, continue dans la même session.
    send(&mut a, etape(1, "a", "Alice continue")).await;
    let suite = recv_type(&mut a, "steps").await;
    assert_eq!(suite["type"], "steps", "le canal d'Alice reste ouvert");
}

// ---------------------------------------------------------------------
// L'auteur s'en va
// ---------------------------------------------------------------------

#[tokio::test]
async fn l_auteur_parti_ne_bloque_personne() {
    let mut c = cas().await;
    let note = note_de(&mut c.bob, &c.chez_bob, "Bob").await;
    regler(&mut c.bob, "notes", note, "oui").await;
    c.app.add_user(EVE).await;
    c.app.share_space(ALICE, "ecole", EVE).await;
    let mut eve = c.app.logged_in(EVE).await;
    let chemin = format!("/notes/{note}");
    let html = page(&mut eve, &chemin).await;
    assert!(html.contains("Seul son auteur ("), "{html}");

    let quitter = format!("/settings/spaces/{}/leave", c.ecole);
    let r = c.bob.post(&quitter, &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    // Parti : la note lui est invisible ; Ève la lit, et seule la propriétaire décide.
    let choix = format!("{chemin}/lecture-seule");
    let r = c.bob.post(&choix, &[("seule", "non")]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let html = page(&mut eve, &chemin).await;
    assert!(html.contains("Lecture seule") && !html.contains("Seul son auteur ("));
    assert_eq!(ecrire(&mut eve, note, "Ève").await.status, FERME);
    regler(&mut c.alice, "notes", note, "non").await;
    assert_eq!(ecrire(&mut eve, note, "Ève").await.status, StatusCode::OK);
}

#[tokio::test]
async fn un_compte_supprime_laisse_ses_notes_au_proprietaire() {
    let mut c = cas().await;
    let note = note_de(&mut c.bob, &c.chez_bob, "Bob").await;
    regler(&mut c.bob, "notes", note, "oui").await;
    let r = c
        .bob
        .post("/settings/donnees/supprimer", &[("password", PASSWORD)])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert_eq!(
        ecrire(&mut c.alice, note, "Alice").await.status,
        StatusCode::OK
    );
    // Plus personne d'autre dans l'espace : la note s'écrit, sans rien à régler.
    let html = page(&mut c.alice, &format!("/notes/{note}")).await;
    assert!(html.contains("data-edit-toggle"));
    assert!(!html.contains(&format!("/notes/{note}/lecture-seule")));
}
