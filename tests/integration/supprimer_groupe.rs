//! Supprimer dans un espace partagé (SPEC, « Supprimer dans un espace partagé ») :
//! l'auteur d'un élément et le propriétaire de l'espace, personne d'autre. Un
//! essai par chemin et par rôle : la réponse, puis la base (src/verrou.rs).

use crate::api_contenu::tool;
use crate::app_connexion::{executer, nombre, telephone};
use crate::common::{ALICE, BOB, Client, TestApp, token};
use crate::md_depose::{bilan, deposer, question};
use crate::notes_direct::note_in;
use crate::tableaux::{creer, ouvrir};
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use dashu::tools;
use serde_json::json;
use std::path::Path;
use tower::ServiceExt;

const EVE: &str = "eve@example.test";
const DAN: &str = "dan@example.test";

/// École, créée par Alice, partagée avec Bob et Ève ; Dan n'en est pas. Bob y a
/// une note, un fichier, un dossier (avec une note), un tableau et une tâche.
struct Cas {
    app: TestApp,
    alice: Client,
    bob: Client,
    eve: Client,
    dan: Client,
    ecole: i64,
    /// (sorte, numéro) : `notes`, `files`, `folders`, `tableaux`, `tasks`.
    choses: [(&'static str, i64); 5],
}

async fn cas() -> Cas {
    let app = TestApp::with_emails(&[EVE, DAN]).await;
    for compte in [EVE, DAN] {
        app.add_user(compte).await;
    }
    let alice = ouvrir(&app, ALICE).await;
    let mut bob = ouvrir(&app, BOB).await;
    let eve = ouvrir(&app, EVE).await;
    let dan = ouvrir(&app, DAN).await;
    app.share_space(ALICE, "ecole", BOB).await;
    app.share_space(ALICE, "ecole", EVE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let id_bob = app.user_id(BOB).await;
    let mut notes = Vec::new();
    for texte in ["Note de Bob", "Dans le dossier de Bob"] {
        let id = note_in(&app, ALICE, "ecole", texte).await;
        executer(
            &app,
            &format!("UPDATE notes SET user_id = {id_bob} WHERE id = {id}"),
        )
        .await;
        notes.push(id);
    }
    let r = deposer(&mut bob, "bob.pdf", b"%PDF-1.4 bob", ecole, "").await;
    let fichier: i64 = r.header("x-file-id").parse().unwrap();
    executer(
        &app,
        &format!(
            "INSERT INTO folders (id, user_id, space_id, name, created_at) VALUES (900, {id_bob}, {ecole}, 'Bob', 0);
             UPDATE notes SET folder_id = 900 WHERE id = {};
             INSERT INTO tasks (id, user_id, space_id, title, created_at) VALUES (700, {id_bob}, {ecole}, 'Tâche de Bob', 0);",
            notes[1]
        ),
    )
    .await;
    let tableau = creer(&mut bob, ecole, "Schéma").await;
    Cas {
        app,
        alice,
        bob,
        eve,
        dan,
        ecole,
        choses: [
            ("notes", notes[0]),
            ("files", fichier),
            ("folders", 900),
            ("tableaux", tableau),
            ("tasks", 700),
        ],
    }
}

/// L'adresse de l'espace chez ce compte.
async fn slug_de(app: &TestApp, email: &str, espace: i64) -> String {
    sqlx::query_scalar(
        "SELECT slug FROM spaces WHERE id = ?1 AND user_id = ?2
         UNION SELECT slug FROM space_members WHERE space_id = ?1 AND user_id = ?2",
    )
    .bind(espace)
    .bind(app.user_id(email).await)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

/// Où est tout le contenu, et ce qui est dans la corbeille.
async fn photo(app: &TestApp) -> String {
    sqlx::query_scalar(
        "SELECT group_concat(x, ' ') FROM (
           SELECT 'n' || id || ':' || space_id || ':' || ifnull(folder_id, '') || ':' || ifnull(deleted_at, '') AS x FROM notes
           UNION ALL SELECT 'f' || id || ':' || space_id || ':' || ifnull(folder_id, '') || ':' || ifnull(deleted_at, '') || name FROM files
           UNION ALL SELECT 'd' || id || ':' || space_id || ':' || ifnull(parent_id, '') || ':' || ifnull(deleted_at, '') FROM folders
           UNION ALL SELECT 'b' || id || ':' || space_id || ':' || ifnull(deleted_at, '') FROM tableaux
           UNION ALL SELECT 't' || id || ':' || space_id || title FROM tasks)",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Voie {
    Site,
    Api,
    App,
    Connecteur,
}

/// Supprime par cette voie. Rend le statut (200 ou 403 pour le connecteur) et
/// le texte ; `None` si la voie n'existe pas pour cette sorte.
async fn supprimer(
    app: &TestApp,
    qui: &mut Client,
    email: &str,
    voie: Voie,
    (sorte, id): (&str, i64),
) -> Option<(StatusCode, String)> {
    match voie {
        Voie::Site => {
            let geste = if sorte == "tableaux" {
                "supprimer"
            } else {
                "delete"
            };
            let r = qui
                .post(
                    &format!("/{sorte}/{id}/{geste}"),
                    &[("contenu", "supprimer")],
                )
                .await;
            Some((r.status, r.body))
        }
        Voie::Api | Voie::App => {
            if voie == Voie::Api && sorte == "tableaux" {
                return None;
            }
            let (racine, acces) = match voie {
                Voie::Api => ("/api/v1", token(app, email, "Essai").await),
                _ => ("/api/app/v1", telephone(app, email).await.0),
            };
            let chemin = format!("{racine}/{sorte}/{id}");
            let (statut, corps) = app.api(Method::DELETE, &chemin, None, Some(&acces)).await;
            Some((statut, corps.to_string()))
        }
        Voie::Connecteur => {
            let outil = match sorte {
                "notes" => "supprimer_note",
                "files" => "supprimer_fichier",
                "folders" => "supprimer_dossier",
                "tasks" => "supprimer_tache",
                _ => return None,
            };
            let t = token(app, email, "Essai").await;
            let rendu = tool(app, &t, outil, json!({ "id": id })).await;
            let statut = match rendu["isError"] == true {
                true => StatusCode::FORBIDDEN,
                false => StatusCode::OK,
            };
            Some((statut, rendu.to_string()))
        }
    }
}

const VOIES: [Voie; 4] = [Voie::Site, Voie::Api, Voie::App, Voie::Connecteur];

/// Ce que la corbeille appelle chaque sorte ; une tâche n'y passe pas.
fn genre(sorte: &str) -> Option<&'static str> {
    Some(match sorte {
        "notes" => "note",
        "files" => "fichier",
        "folders" => "dossier",
        "tableaux" => "tableau",
        _ => return None,
    })
}

/// Ève (membre) et Dan (hors du groupe) essaient tout : rien ne bouge.
async fn refusent(c: &mut Cas) {
    let avant = photo(&c.app).await;
    for chose in c.choses {
        for voie in VOIES {
            let Some((statut, texte)) = supprimer(&c.app, &mut c.eve, EVE, voie, chose).await
            else {
                continue;
            };
            let attendu = match voie {
                Voie::Site => StatusCode::LOCKED,
                _ => StatusCode::FORBIDDEN,
            };
            assert_eq!(statut, attendu, "{chose:?} {voie:?} : {texte}");
            // Le site échappe l'apostrophe.
            assert!(
                texte.contains("auteur ou le créateur du groupe peut supprimer"),
                "{chose:?} {voie:?} : {texte}"
            );
            let (statut, texte) = supprimer(&c.app, &mut c.dan, DAN, voie, chose)
                .await
                .unwrap();
            assert!(
                statut == StatusCode::NOT_FOUND
                    || (voie == Voie::Connecteur && statut == StatusCode::FORBIDDEN),
                "{chose:?} {voie:?} : {statut}"
            );
            assert!(!texte.contains("créateur du groupe"), "{chose:?} : {texte}");
            assert_eq!(photo(&c.app).await, avant, "{chose:?} {voie:?}");
        }
    }
}

#[tokio::test]
async fn un_autre_membre_ne_met_rien_a_la_corbeille() {
    let mut c = cas().await;
    refusent(&mut c).await;
    // La barre de commandes non plus.
    let slug = slug_de(&c.app, EVE, c.ecole).await;
    let r = c
        .eve
        .command("/supprimer tâche Tâche de Bob", &format!("/e/{slug}/"))
        .await;
    assert_eq!(
        nombre(&c.app, "SELECT count(*) FROM tasks WHERE id = 700").await,
        1,
        "{}",
        r.body
    );
}

#[tokio::test]
async fn en_lecture_seule_non_plus() {
    let mut c = cas().await;
    executer(
        &c.app,
        "UPDATE notes SET lecture_seule = 1; UPDATE files SET lecture_seule = 1;",
    )
    .await;
    refusent(&mut c).await;
}

/// L'auteur, puis le créateur : chaque sorte par chaque voie, puis l'effacement,
/// que l'autre membre et le compte hors du groupe n'obtiennent pas.
#[tokio::test]
async fn l_auteur_et_le_createur_suppriment_et_effacent() {
    for auteur in [true, false] {
        for voie in VOIES {
            let mut c = cas().await;
            let (qui, email) = match auteur {
                true => (&mut c.bob, BOB),
                false => (&mut c.alice, ALICE),
            };
            for chose in c.choses {
                let Some((statut, texte)) = supprimer(&c.app, qui, email, voie, chose).await else {
                    continue;
                };
                assert!(
                    statut.is_success() || statut == StatusCode::SEE_OTHER,
                    "{chose:?} {voie:?} {email} : {statut} {texte}"
                );
                let (sorte, id) = chose;
                let la = format!("SELECT count(*) FROM {sorte} WHERE id = {id}");
                let Some(genre) = genre(sorte) else {
                    assert_eq!(nombre(&c.app, &la).await, 0, "{chose:?}");
                    continue;
                };
                let jete = format!("{la} AND deleted_at IS NOT NULL");
                assert_eq!(nombre(&c.app, &jete).await, 1, "{chose:?}");
                let effacer = format!("/settings/trash/{genre}/{id}/erase");
                let corbeille = c.eve.get("/files?dossier=corbeille").await;
                assert!(!corbeille.body.contains(&effacer), "{chose:?} : bouton");
                let r = c.eve.post(&effacer, &[]).await;
                assert_eq!(r.status, StatusCode::LOCKED, "{chose:?} : {}", r.body);
                let r = c.dan.post(&effacer, &[]).await;
                assert_eq!(r.status, StatusCode::NOT_FOUND, "{chose:?}");
                assert_eq!(nombre(&c.app, &jete).await, 1, "{chose:?}");
                let r = qui.post(&effacer, &[]).await;
                assert_eq!(r.status, StatusCode::SEE_OTHER, "{chose:?} : {}", r.body);
                assert_eq!(nombre(&c.app, &la).await, 0, "{chose:?}");
            }
        }
    }
}

/// « Vider » n'efface pas le travail d'un autre, même mis à la corbeille par soi
/// (avant cette règle), et le dit ; restaurer reste ouvert à tous les membres.
#[tokio::test]
async fn vider_garde_ce_qui_est_aux_autres() {
    let mut c = cas().await;
    let eve = c.app.user_id(EVE).await;
    for chose in c.choses {
        supprimer(&c.app, &mut c.bob, BOB, Voie::Site, chose).await;
    }
    for table in ["notes", "files", "folders", "tableaux"] {
        executer(
            &c.app,
            &format!("UPDATE {table} SET deleted_by = {eve} WHERE deleted_at IS NOT NULL"),
        )
        .await;
    }
    let avant = photo(&c.app).await;
    let r = c
        .eve
        .post("/settings/trash/empty", &[("annonce", "4")])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert_eq!(photo(&c.app).await, avant);
    let page = c.eve.get("/files?dossier=corbeille").await.body;
    assert!(!page.contains("/settings/trash/empty"), "{page}");
    for (sorte, id) in c.choses {
        let Some(genre) = genre(sorte) else { continue };
        let r = c
            .eve
            .post(&format!("/settings/trash/{genre}/{id}/restore"), &[])
            .await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{sorte} : {}", r.body);
    }
    let restent = "SELECT count(*) FROM notes WHERE deleted_at IS NOT NULL";
    assert_eq!(nombre(&c.app, restent).await, 0);
}

/// Sortir l'élément d'un autre du groupe le retire aux membres : même règle. Le
/// ranger dans un dossier du groupe reste permis.
#[tokio::test]
async fn sortir_du_groupe_suit_la_meme_regle() {
    let mut c = cas().await;
    let avant = photo(&c.app).await;
    let perso = c.app.space_id(EVE, "perso").await.to_string();
    let t = token(&c.app, EVE, "Essai").await;
    for (sorte, id) in c.choses {
        if sorte == "tableaux" {
            continue;
        }
        let r = c
            .eve
            .post(&format!("/{sorte}/{id}/move"), &[("space_id", &perso)])
            .await;
        assert!(
            r.status == StatusCode::LOCKED || sorte == "folders",
            "{sorte} : {} {}",
            r.status,
            r.body
        );
        let (statut, corps) = c
            .app
            .api(
                Method::PATCH,
                &format!("/api/v1/{sorte}/{id}"),
                Some(json!({ "space": "perso" })),
                Some(&t),
            )
            .await;
        assert_eq!(statut, StatusCode::FORBIDDEN, "{sorte} : {corps}");
        assert!(corps.to_string().contains("sortir"), "{sorte} : {corps}");
        assert_eq!(photo(&c.app).await, avant, "{sorte}");
    }
    // La fiche d'une tâche : rien n'est enregistré à moitié.
    let r = c
        .eve
        .post(
            "/tasks/700",
            &[
                ("title", "Autre titre"),
                ("space_id", &perso),
                ("priority", "normal"),
                ("status", "todo"),
            ],
        )
        .await;
    assert_eq!(r.status, StatusCode::LOCKED, "{}", r.body);
    assert_eq!(photo(&c.app).await, avant);

    let note = c.choses[0].1;
    let ecole = c.ecole.to_string();
    let r = c
        .eve
        .post(
            &format!("/notes/{note}/move"),
            &[("space_id", ecole.as_str()), ("folder_id", "900")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let perso = c.app.space_id(BOB, "perso").await.to_string();
    for (sorte, id) in c.choses {
        if sorte != "tableaux" {
            let r = c
                .bob
                .post(&format!("/{sorte}/{id}/move"), &[("space_id", &perso)])
                .await;
            assert!(!r.status.is_client_error(), "{sorte} : {}", r.body);
        }
    }
    let restent = format!(
        "SELECT (SELECT count(*) FROM notes WHERE space_id = {ecole}) + (SELECT count(*) FROM folders WHERE space_id = {ecole})
              + (SELECT count(*) FROM files WHERE space_id = {ecole}) + (SELECT count(*) FROM tasks WHERE space_id = {ecole})"
    );
    assert_eq!(nombre(&c.app, &restent).await, 0);
}

/// Un dossier part avec son contenu seulement si tout est à soi, à tous les
/// niveaux ; vidé d'abord dans le dossier du dessus, il suffit qu'il soit à soi.
#[tokio::test]
async fn un_dossier_avec_le_travail_d_un_autre() {
    let mut c = cas().await;
    let eve = c.app.user_id(EVE).await;
    let note = c.choses[0].1;
    executer(
        &c.app,
        &format!(
            "INSERT INTO folders (id, user_id, space_id, parent_id, name, created_at) VALUES
               (910, {eve}, {ecole}, NULL, 'Ève', 0), (911, {eve}, {ecole}, 910, 'TP', 0),
               (912, {eve}, {ecole}, NULL, 'À elle', 0);
             UPDATE notes SET folder_id = 911 WHERE id = {note};",
            ecole = c.ecole
        ),
    )
    .await;
    let avant = photo(&c.app).await;
    let r = c
        .eve
        .post("/folders/910/delete", &[("contenu", "supprimer")])
        .await;
    assert_eq!(r.status, StatusCode::LOCKED);
    assert!(r.body.contains("un autre membre"), "{}", r.body);
    let (statut, texte) = supprimer(&c.app, &mut c.eve, EVE, Voie::Api, ("folders", 910))
        .await
        .unwrap();
    assert_eq!(statut, StatusCode::FORBIDDEN, "{texte}");
    // Le dossier de Bob, même vidé d'abord : il n'est pas à elle.
    let r = c
        .eve
        .post("/folders/900/delete", &[("contenu", "remonter")])
        .await;
    assert_eq!(r.status, StatusCode::LOCKED);
    assert_eq!(photo(&c.app).await, avant);

    // La page ne propose que ce qui passe.
    let liste = c
        .eve
        .get(&format!("/e/{}/files", slug_de(&c.app, EVE, c.ecole).await))
        .await
        .body;
    let bloc = |id: i64| {
        let debut = format!("id=\"pm-actions-folder-{id}\"");
        let suite = liste.split(&debut).nth(1).expect("menu du dossier");
        suite.split("</li>").next().unwrap().to_string()
    };
    assert!(!bloc(900).contains("/folders/900/delete"), "{}", bloc(900));
    assert!(bloc(910).contains("value=\"remonter\""), "{}", bloc(910));
    assert!(!bloc(910).contains("value=\"supprimer\""), "{}", bloc(910));
    assert!(bloc(912).contains("/folders/912/delete"), "{}", bloc(912));

    for (dossier, contenu) in [(912, "supprimer"), (910, "remonter")] {
        let r = c
            .eve
            .post(
                &format!("/folders/{dossier}/delete"),
                &[("contenu", contenu)],
            )
            .await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{dossier} : {}", r.body);
    }
    let reste = format!("SELECT count(*) FROM notes WHERE id = {note} AND deleted_at IS NULL");
    assert_eq!(nombre(&c.app, &reste).await, 1);
    // La créatrice du groupe emporte tout.
    let r = c
        .alice
        .post("/folders/911/delete", &[("contenu", "supprimer")])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert_eq!(nombre(&c.app, &reste).await, 0);
}

/// Remplacer un fichier (même nom, conversion, `.md` devenu note) met l'ancien à
/// la corbeille : même règle.
#[tokio::test]
async fn remplacer_le_fichier_d_un_autre() {
    let mut c = cas().await;
    let fichier = c.choses[1].1;
    let q = question(&mut c.eve, &["bob.pdf"], c.ecole).await.unwrap();
    let html = q["html"].as_str().unwrap();
    assert!(html.contains("autre membre"), "{html}");
    assert!(!html.contains("value=\"remplacer\""), "{html}");
    let suite = format!("&remplace=fichier-{fichier}");
    let r = deposer(&mut c.eve, "bob.pdf", b"%PDF-1.4 eve", c.ecole, &suite).await;
    assert_eq!(bilan(&r)["garde"], true, "{}", r.body);

    let copie: i64 = r.header("x-file-id").parse().unwrap();
    let eve = c.app.user_id(EVE).await;
    executer(
        &c.app,
        &format!(
            "INSERT INTO jobs (user_id, space_id, file_id, result_file_id, kind, source_name, source_size, status, created_at, updated_at)
             VALUES ({eve}, {}, {fichier}, {copie}, 'compress', 'bob.pdf', 12, 'done', 0, 0)",
            c.ecole
        ),
    )
    .await;
    let tache = nombre(&c.app, "SELECT max(id) FROM jobs").await;
    let route = format!("/files/jobs/{tache}/replace");
    let r = c.eve.post(&route, &[]).await;
    assert_eq!(r.status, StatusCode::LOCKED, "{}", r.body);

    // Le .md arrive par l'API : il y reste un fichier.
    let bob = c.app.user_id(BOB).await;
    executer(
        &c.app,
        &format!("UPDATE files SET name = 'cours.md', mime = 'text/markdown' WHERE id = {fichier}"),
    )
    .await;
    let r = c.eve.post(&format!("/files/{fichier}/note"), &[]).await;
    assert_eq!(r.status, StatusCode::LOCKED, "{}", r.body);
    let ici = format!(
        "SELECT count(*) FROM files WHERE id = {fichier} AND user_id = {bob} AND space_id = {}",
        c.ecole
    );
    assert_eq!(nombre(&c.app, &ici).await, 1);
    let r = c.bob.post(&format!("/files/{fichier}/note"), &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert_eq!(nombre(&c.app, &ici).await, 0);
}

/// Sans auteur (compte supprimé), un élément ne se supprime que par le créateur.
#[tokio::test]
async fn sans_auteur_seulement_le_createur() {
    let mut c = cas().await;
    let tableau = c.choses[3];
    executer(&c.app, "UPDATE tableaux SET created_by = NULL").await;
    for (qui, email) in [(&mut c.eve, EVE), (&mut c.bob, BOB)] {
        let (statut, texte) = supprimer(&c.app, qui, email, Voie::Site, tableau)
            .await
            .unwrap();
        assert_eq!(statut, StatusCode::LOCKED, "{texte}");
    }
    let (statut, texte) = supprimer(&c.app, &mut c.alice, ALICE, Voie::Site, tableau)
        .await
        .unwrap();
    assert_eq!(statut, StatusCode::SEE_OTHER, "{texte}");
    let effacer = format!("/settings/trash/tableau/{}/erase", tableau.1);
    assert_eq!(c.bob.post(&effacer, &[]).await.status, StatusCode::LOCKED);
    assert_eq!(
        c.alice.post(&effacer, &[]).await.status,
        StatusCode::SEE_OTHER
    );
}

/// Le bouton n'est pas montré à qui n'a pas le droit ; l'auteur et le créateur
/// le gardent.
#[tokio::test]
async fn les_pages_ne_montrent_pas_le_bouton() {
    let mut c = cas().await;
    let [note, fichier, _, tableau, tache] = c.choses.map(|(_, id)| id);
    let aujourdhui = "UPDATE tasks SET due_date = '2020-01-01' WHERE id = 700";
    executer(&c.app, aujourdhui).await;
    let ecole = c.ecole;
    for (qui, email, permis) in [
        (&mut c.eve, EVE, false),
        (&mut c.bob, BOB, true),
        (&mut c.alice, ALICE, true),
    ] {
        let slug = slug_de(&c.app, email, ecole).await;
        for (page, bouton) in [
            (
                format!("/e/{slug}/notes/{note}"),
                format!("/notes/{note}/delete"),
            ),
            (
                format!("/e/{slug}/files/{fichier}"),
                format!("/files/{fichier}/delete"),
            ),
            (
                format!("/e/{slug}/files"),
                format!("/files/{fichier}/delete"),
            ),
            (
                format!("/e/{slug}/tableaux"),
                format!("/tableaux/{tableau}/supprimer"),
            ),
            (
                format!("/e/{slug}/tasks/{tache}"),
                format!("/tasks/{tache}/delete"),
            ),
            (
                format!("/e/{slug}/widgets/tasks"),
                format!("hx-delete=\"/tasks/{tache}\""),
            ),
        ] {
            let r = qui.get(&page).await;
            assert_eq!(r.status, StatusCode::OK, "{email} {page}");
            assert_eq!(
                r.body.contains(&bouton),
                permis,
                "{email} {page} : {bouton}"
            );
        }
        // La fiche de la tâche ne propose que les espaces où elle peut aller.
        let fiche = qui.get(&format!("/e/{slug}/tasks/{tache}")).await.body;
        let choix = fiche.split("name=\"space_id\"").nth(1).unwrap();
        let choix = choix.split("</select>").next().unwrap();
        assert_eq!(choix.matches("<option").count() > 1, permis, "{email}");
    }
}

/// En deux temps : le travail d'un autre rangé dans un dossier à soi, puis ce
/// dossier supprimé, sorti du groupe, ou effacé après que le créateur l'a jeté.
#[tokio::test]
async fn un_dossier_a_soi_n_emporte_pas_le_travail_d_un_autre() {
    let mut c = cas().await;
    let eve = c.app.user_id(EVE).await;
    let ecole = c.ecole.to_string();
    executer(
        &c.app,
        &format!(
            "INSERT INTO folders (id, user_id, space_id, parent_id, name, created_at) VALUES
               (910, {eve}, {ecole}, NULL, 'Ève', 0), (911, {eve}, {ecole}, 910, 'TP', 0);"
        ),
    )
    .await;
    // La note, le fichier, puis le dossier de Bob : un seul suffit à refuser.
    for (sorte, id) in &c.choses[..3] {
        let r = c
            .eve
            .post(
                &format!("/{sorte}/{id}/move"),
                &[("space_id", ecole.as_str()), ("folder_id", "911")],
            )
            .await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{sorte} : {}", r.body);
        let avant = photo(&c.app).await;
        for voie in VOIES {
            let (statut, texte) = supprimer(&c.app, &mut c.eve, EVE, voie, ("folders", 910))
                .await
                .unwrap();
            assert!(statut.is_client_error(), "{sorte} {voie:?} : {texte}");
        }
        let perso = c.app.space_id(EVE, "perso").await.to_string();
        c.eve
            .post("/folders/910/move", &[("space_id", &perso)])
            .await;
        assert_eq!(photo(&c.app).await, avant, "{sorte}");
        // Rangé à la racine pour l'élément suivant.
        let r = c
            .eve
            .post(&format!("/{sorte}/{id}/move"), &[("space_id", &ecole)])
            .await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{sorte} : {}", r.body);
    }
    let note = c.choses[0].1;
    executer(
        &c.app,
        &format!("UPDATE notes SET folder_id = 911 WHERE id = {note}"),
    )
    .await;
    supprimer(&c.app, &mut c.alice, ALICE, Voie::Site, ("folders", 910)).await;
    let jete = photo(&c.app).await;
    for (qui, attendu) in [
        (&mut c.eve, StatusCode::LOCKED),
        (&mut c.bob, StatusCode::LOCKED),
        (&mut c.dan, StatusCode::NOT_FOUND),
    ] {
        let r = qui.post("/settings/trash/dossier/910/erase", &[]).await;
        assert_eq!(r.status, attendu, "{}", r.body);
        qui.post("/settings/trash/empty", &[("annonce", "1")]).await;
        assert_eq!(photo(&c.app).await, jete);
    }
    // Restauré par Ève, il ne devient pas supprimable pour autant.
    let r = c.eve.post("/settings/trash/dossier/910/restore", &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let (statut, _) = supprimer(&c.app, &mut c.eve, EVE, Voie::Site, ("folders", 910))
        .await
        .unwrap();
    assert_eq!(statut, StatusCode::LOCKED);
    // Le créateur le jette encore : la purge n'attend personne.
    supprimer(&c.app, &mut c.alice, ALICE, Voie::Site, ("folders", 910)).await;
    dashu::trash::purge_at(&c.app.state, dashu::time::now() + 400 * 86400)
        .await
        .unwrap();
    let reste = format!("SELECT count(*) FROM notes WHERE id = {note}");
    assert_eq!(nombre(&c.app, &reste).await, 0);
}

/// L'auteur s'en va (de lui-même, retiré, compte supprimé) : il ne touche plus à
/// rien, les autres membres non plus, et le créateur peut tout retirer.
#[tokio::test]
async fn l_auteur_parti_le_createur_retire_tout() {
    for depart in 0..3 {
        let mut c = cas().await;
        let quitter = format!("/settings/spaces/{}/leave", c.ecole);
        let retirer = format!(
            "/settings/spaces/{}/members/{}/remove",
            c.ecole,
            c.app.user_id(BOB).await
        );
        let r = match depart {
            0 => c.bob.post(&quitter, &[]).await,
            1 => c.alice.post(&retirer, &[]).await,
            _ => {
                let mdp = [("password", crate::common::PASSWORD)];
                c.bob.post("/settings/donnees/supprimer", &mdp).await
            }
        };
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{depart} : {}", r.body);
        let avant = photo(&c.app).await;
        for chose in c.choses {
            if depart < 2 {
                let (statut, texte) = supprimer(&c.app, &mut c.bob, BOB, Voie::Site, chose)
                    .await
                    .unwrap();
                assert_eq!(
                    statut,
                    StatusCode::NOT_FOUND,
                    "{depart} {chose:?} : {texte}"
                );
            }
            let (statut, texte) = supprimer(&c.app, &mut c.eve, EVE, Voie::Site, chose)
                .await
                .unwrap();
            assert_eq!(statut, StatusCode::LOCKED, "{depart} {chose:?} : {texte}");
        }
        assert_eq!(photo(&c.app).await, avant, "{depart}");
        for (sorte, id) in c.choses {
            let (statut, texte) = supprimer(&c.app, &mut c.alice, ALICE, Voie::Site, (sorte, id))
                .await
                .unwrap();
            assert_eq!(statut, StatusCode::SEE_OTHER, "{depart} {sorte} : {texte}");
            if let Some(genre) = genre(sorte) {
                let effacer = format!("/settings/trash/{genre}/{id}/erase");
                let r = c.alice.post(&effacer, &[]).await;
                assert_eq!(r.status, StatusCode::SEE_OTHER, "{depart} {sorte}");
            }
            let la = format!("SELECT count(*) FROM {sorte} WHERE id = {id}");
            assert_eq!(nombre(&c.app, &la).await, 0, "{depart} {sorte}");
        }
    }
}

/// Bob range sa note dans le dossier d'Ève pendant qu'elle le supprime : la note
/// ne part jamais avec lui, quel que soit l'ordre.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ranger_pendant_la_suppression_ne_perd_rien() {
    let c = cas().await;
    let eve = c.app.user_id(EVE).await;
    let note = c.choses[0].1;
    let (jeton_eve, jeton_bob) = (
        token(&c.app, EVE, "Essai").await,
        token(&c.app, BOB, "Essai").await,
    );
    let chemin = format!("/api/v1/notes/{note}");
    for tour in 0..20 {
        let dossier = 1000 + tour;
        executer(
            &c.app,
            &format!(
                "INSERT INTO folders (id, user_id, space_id, name, created_at)
                 VALUES ({dossier}, {eve}, {}, 'Course {tour}', 0)",
                c.ecole
            ),
        )
        .await;
        let dossiers = format!("/api/v1/folders/{dossier}");
        let (rangee, supprime) = tokio::join!(
            c.app.api(
                Method::PATCH,
                &chemin,
                Some(json!({ "folder": dossier })),
                Some(&jeton_bob)
            ),
            c.app.api(Method::DELETE, &dossiers, None, Some(&jeton_eve)),
        );
        // L'un des deux arrive trop tard, jamais les deux à la fois.
        assert_ne!(
            rangee.0.is_success(),
            supprime.0.is_success(),
            "{tour} : {rangee:?} {supprime:?}"
        );
        let la = format!(
            "SELECT count(*) FROM notes WHERE id = {note} AND deleted_at IS NULL AND space_id = {}",
            c.ecole
        );
        assert_eq!(nombre(&c.app, &la).await, 1, "{tour}");
        executer(
            &c.app,
            &format!("UPDATE notes SET folder_id = NULL WHERE id = {note}"),
        )
        .await;
    }
}

/// « Déplacer vers… » ne propose à chacun que ce que le serveur accepte : à qui
/// n'est ni l'auteur ni le créateur, les dossiers du groupe seulement.
#[tokio::test]
async fn deplacer_vers_ne_propose_que_ce_qui_passe() {
    let mut c = cas().await;
    let eve = c.app.user_id(EVE).await;
    let ecole = c.ecole.to_string();
    let [note, fichier, dossier, ..] = c.choses.map(|(_, id)| id);
    let autre = note_in(&c.app, ALICE, "ecole", "Rangée chez Ève").await;
    executer(
        &c.app,
        &format!(
            "INSERT INTO folders (id, user_id, space_id, parent_id, name, created_at) VALUES
               (910, {eve}, {ecole}, NULL, 'Ève', 0), (911, {eve}, {ecole}, 910, 'TP', 0),
               (912, {eve}, {ecole}, NULL, 'À elle', 0);
             UPDATE notes SET folder_id = 911 WHERE id = {autre};"
        ),
    )
    .await;
    // Vrai si un autre espace est proposé ; le groupe l'est toujours.
    async fn ailleurs(qui: &mut Client, ecole: &str, element: &str) -> bool {
        let r = qui.get_fragment(&format!("/destinations?{element}")).await;
        assert_eq!(r.status, StatusCode::OK, "{element} : {}", r.body);
        let espaces: Vec<&str> = r
            .body
            .split("name=\"space_id\" value=\"")
            .skip(1)
            .map(|suite| suite.split('"').next().unwrap())
            .collect();
        assert!(espaces.contains(&ecole), "{element} : {espaces:?}");
        let ailleurs = espaces.iter().any(|id| *id != ecole);
        assert_eq!(
            r.body.contains("plus pour les autres membres"),
            ailleurs,
            "{element} : l'avertissement"
        );
        ailleurs
    }
    for element in [
        format!("note={note}"),
        format!("fichier={fichier}"),
        format!("dossier={dossier}"),
    ] {
        assert!(!ailleurs(&mut c.eve, &ecole, &element).await, "{element}");
        assert!(ailleurs(&mut c.bob, &ecole, &element).await, "{element}");
        assert!(ailleurs(&mut c.alice, &ecole, &element).await, "{element}");
    }
    // Son dossier : pas avec le travail d'un autre dedans, à aucun niveau.
    assert!(!ailleurs(&mut c.eve, &ecole, "dossier=910").await);
    assert!(ailleurs(&mut c.eve, &ecole, "dossier=912").await);
}

/// Un élément en lecture seule d'un autre, rangé dans son dossier, n'empêche pas
/// de le supprimer : il remonte comme le reste, toujours fermé et à son auteur.
#[tokio::test]
async fn un_element_ferme_remonte_quand_son_dossier_part() {
    let mut c = cas().await;
    let eve = c.app.user_id(EVE).await;
    let bob = c.app.user_id(BOB).await;
    let [note, fichier, ..] = c.choses.map(|(_, id)| id);
    executer(
        &c.app,
        &format!(
            "INSERT INTO folders (id, user_id, space_id, parent_id, name, created_at) VALUES
               (910, {eve}, {ecole}, NULL, 'Ève', 0), (911, {eve}, {ecole}, 910, 'TP', 0);
             UPDATE notes SET lecture_seule = 1, folder_id = 910 WHERE id = {note};
             UPDATE files SET lecture_seule = 1, folder_id = 911 WHERE id = {fichier};",
            ecole = c.ecole
        ),
    )
    .await;
    // Tout supprimer reste refusé.
    let avant = photo(&c.app).await;
    let r = c
        .eve
        .post("/folders/910/delete", &[("contenu", "supprimer")])
        .await;
    assert_eq!(r.status, StatusCode::LOCKED, "{}", r.body);
    assert_eq!(photo(&c.app).await, avant);
    for dossier in [910, 911] {
        let r = c
            .eve
            .post(
                &format!("/folders/{dossier}/delete"),
                &[("contenu", "remonter")],
            )
            .await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{dossier} : {}", r.body);
    }
    for (table, id) in [("notes", note), ("files", fichier)] {
        let intact = format!(
            "SELECT count(*) FROM {table} WHERE id = {id} AND user_id = {bob} AND space_id = {}
               AND folder_id IS NULL AND lecture_seule = 1 AND deleted_at IS NULL",
            c.ecole
        );
        assert_eq!(nombre(&c.app, &intact).await, 1, "{table}");
    }
}

/// L'envoi d'un autre membre vers un dossier qu'on sort du groupe arrive à la
/// racine du groupe ; le sien suit le dossier.
#[tokio::test]
async fn un_envoi_en_cours_survit_au_dossier_sorti() {
    let mut c = cas().await;
    let eve = c.app.user_id(EVE).await;
    let ecole = c.ecole;
    executer(
        &c.app,
        &format!(
            "INSERT INTO folders (id, user_id, space_id, parent_id, name, created_at) VALUES
               (910, {eve}, {ecole}, NULL, 'Ève', 0), (911, {eve}, {ecole}, 910, 'TP', 0);"
        ),
    )
    .await;
    let mut envois = Vec::new();
    for email in [EVE, BOB] {
        let t = token(&c.app, email, "Essai").await;
        let demande = json!({ "name": "envoi.pdf", "size": 12, "folder": 911 });
        let route = "/api/v1/files/uploads";
        let (statut, corps) = c
            .app
            .api(Method::POST, route, Some(demande), Some(&t))
            .await;
        assert_eq!(statut, StatusCode::CREATED, "{corps}");
        let envoi = format!("{route}/{}", corps["upload"].as_str().unwrap());
        let debut = Some(b"%PDF-1".to_vec());
        let (statut, ..) = c
            .app
            .api_bytes(Method::PUT, &format!("{envoi}?offset=0"), debut, Some(&t))
            .await;
        assert_eq!(statut, StatusCode::OK, "{email}");
        envois.push((email, t, envoi));
    }
    let perso = c.app.space_id(EVE, "perso").await;
    let r = c
        .eve
        .post("/folders/910/move", &[("space_id", &perso.to_string())])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    for (email, t, envoi) in envois {
        let fin = Some(b".4 fin".to_vec());
        let (statut, _, corps) = c
            .app
            .api_bytes(Method::PUT, &format!("{envoi}?offset=6"), fin, Some(&t))
            .await;
        let corps = String::from_utf8_lossy(&corps);
        assert_eq!(statut, StatusCode::CREATED, "{email} : {corps}");
        let (espace, dossier) = match email {
            EVE => (perso, "= 911"),
            _ => (ecole, "IS NULL"),
        };
        let la = format!(
            "SELECT count(*) FROM files WHERE name = 'envoi.pdf' AND user_id = {}
               AND space_id = {espace} AND folder_id {dossier}",
            c.app.user_id(email).await
        );
        assert_eq!(nombre(&c.app, &la).await, 1, "{email}");
    }
}

/// Décocher la tâche qu'un autre a faite retire la suivante, sauf si quelqu'un y
/// a touché, de quelque façon que ce soit.
#[tokio::test]
async fn decocher_garde_la_suivante_qu_un_autre_a_touchee() {
    let mut perdues = Vec::new();
    for touche in [
        "",
        "UPDATE tasks SET title = 'Autre' WHERE id = {n}",
        "UPDATE tasks SET note = 'Vu' WHERE id = {n}",
        "UPDATE tasks SET doing = 1 WHERE id = {n}",
        "UPDATE tasks SET due_date = '2030-01-01' WHERE id = {n}",
        "INSERT INTO task_items (task_id, title, position) VALUES ({n}, 'Étape', 0)",
        // Une séance du Minuteur, puis une suite que la suivante a déjà.
        "INSERT INTO minuteur_seances (user_id, task_id, duree_s, pause_s, created_at)
           VALUES ({bob}, {n}, 1500, 300, 0)",
        "INSERT INTO tasks (id, user_id, space_id, title, created_at)
           SELECT 790, user_id, space_id, 'La suite', 0 FROM tasks WHERE id = {n};
         UPDATE tasks SET next_id = 790 WHERE id = {n}",
    ] {
        let mut c = cas().await;
        let bob = c.app.user_id(BOB).await;
        executer(
            &c.app,
            "UPDATE tasks SET repeat = 'daily', due_date = '2026-12-04' WHERE id = 700",
        )
        .await;
        let statut = "/tasks/700/status";
        c.bob.post(statut, &[("status", "done")]).await;
        let suivante = nombre(
            &c.app,
            "SELECT ifnull(next_id, 0) FROM tasks WHERE id = 700",
        )
        .await;
        assert_ne!(suivante, 0, "la suivante");
        if !touche.is_empty() {
            let sql = touche
                .replace("{n}", &suivante.to_string())
                .replace("{bob}", &bob.to_string());
            executer(&c.app, &sql).await;
        }
        c.eve.post(statut, &[("status", "todo")]).await;
        let faite = "SELECT done FROM tasks WHERE id = 700";
        assert_eq!(nombre(&c.app, faite).await, 0, "{touche}");
        let la = format!("SELECT count(*) FROM tasks WHERE id = {suivante}");
        if nombre(&c.app, &la).await != i64::from(!touche.is_empty()) {
            perdues.push(touche);
        }
    }
    assert!(perdues.is_empty(), "{perdues:#?}");
}

/// Le dossier s'en va pendant qu'un membre y envoie un fichier d'un seul
/// morceau : le fichier arrive quand même dans le groupe. Retiré du groupe
/// entre-temps, le membre n'y range plus rien.
#[tokio::test]
async fn un_envoi_d_un_seul_morceau_suit_ce_que_devient_le_dossier() {
    let mut vus = Vec::new();
    for geste in ["", "sorti", "supprimé", "retiré"] {
        let mut c = cas().await;
        let (bob, eve) = (c.app.user_id(BOB).await, c.app.user_id(EVE).await);
        let ecole = c.ecole;
        executer(
            &c.app,
            &format!(
                "INSERT INTO folders (id, user_id, space_id, name, created_at)
                   VALUES (910, {eve}, {ecole}, 'Ève', 0)"
            ),
        )
        .await;
        let t = token(&c.app, BOB, "Essai").await;
        let demande = json!({ "name": "envoi.pdf", "size": 12, "folder": 910 });
        let route = "/api/v1/files/uploads";
        let (statut, corps) = c
            .app
            .api(Method::POST, route, Some(demande), Some(&t))
            .await;
        assert_eq!(statut, StatusCode::CREATED, "{corps}");
        // Le corps attend : le geste passe pendant sa réception.
        let (commence, recu) = tokio::sync::oneshot::channel::<()>();
        let (finir, suite) = tokio::sync::oneshot::channel::<()>();
        let morceau = futures_util::stream::once(async move {
            let _ = commence.send(());
            let _ = suite.await;
            Ok::<_, std::io::Error>(b"%PDF-1.4 fin".to_vec())
        });
        let envoi = Request::builder()
            .method(Method::PUT)
            .uri(format!(
                "{route}/{}?offset=0",
                corps["upload"].as_str().unwrap()
            ))
            .header("authorization", format!("Bearer {t}"))
            .header("content-type", "application/octet-stream")
            .body(Body::from_stream(morceau))
            .unwrap();
        let envoi = tokio::spawn(c.app.router.clone().oneshot(envoi));
        recu.await.unwrap();
        let perso = c.app.space_id(EVE, "perso").await.to_string();
        let r = match geste {
            "sorti" => {
                let ou = [("space_id", perso.as_str())];
                c.eve.post("/folders/910/move", &ou).await
            }
            "supprimé" => {
                let contenu = [("contenu", "remonter")];
                c.eve.post("/folders/910/delete", &contenu).await
            }
            "retiré" => {
                let retirer = format!("/settings/spaces/{ecole}/members/{bob}/remove");
                c.alice.post(&retirer, &[]).await
            }
            _ => c.eve.get("/files").await,
        };
        assert!(!r.status.is_client_error(), "{geste} : {}", r.body);
        finir.send(()).unwrap();
        let statut = envoi.await.unwrap().unwrap().status().as_u16();
        let compte = |ou: &str| {
            format!("SELECT count(*) FROM files WHERE name = 'envoi.pdf' AND user_id = {bob} {ou}")
        };
        let dossier = if geste.is_empty() { "= 910" } else { "IS NULL" };
        let ici = compte(&format!("AND space_id = {ecole} AND folder_id {dossier}"));
        vus.push((
            geste,
            statut,
            nombre(&c.app, &compte("")).await,
            nombre(&c.app, &ici).await,
        ));
    }
    assert_eq!(
        vus,
        [
            ("", 201, 1, 1),
            ("sorti", 201, 1, 1),
            ("supprimé", 201, 1, 1),
            ("retiré", 404, 0, 0)
        ]
    );
}

/// Deux membres cochent et décochent ensemble : faite, la tâche a sa suivante,
/// une seule ; pas faite, elle n'en a pas.
#[tokio::test]
async fn cocher_a_deux_garde_une_seule_suivante() {
    let mut c = cas().await;
    let statut = "/tasks/700/status";
    let mut vus = std::collections::BTreeMap::new();
    for (depart, un, deux) in [
        ("todo", "done", "done"),
        ("done", "todo", "todo"),
        ("done", "todo", "done"),
        ("todo", "todo", "done"),
    ] {
        for _ in 0..60 {
            executer(
                &c.app,
                "DELETE FROM tasks WHERE id <> 700;
                 UPDATE tasks SET repeat = 'daily', due_date = '2026-12-04', done = 0, doing = 0,
                   next_id = NULL WHERE id = 700",
            )
            .await;
            c.bob.post(statut, &[("status", depart)]).await;
            let (de_bob, d_eve) = ([("status", un)], [("status", deux)]);
            let (a, b) = tokio::join!(c.bob.post(statut, &de_bob), c.eve.post(statut, &d_eve));
            for r in [a, b] {
                assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
            }
            // Autres tâches, faite, lien vers la suivante.
            let etat = nombre(
                &c.app,
                "SELECT (SELECT count(*) FROM tasks WHERE id <> 700) * 100 + done * 10
                   + (next_id IS NOT NULL) FROM tasks WHERE id = 700",
            )
            .await;
            *vus.entry((depart, un, deux, etat)).or_insert(0) += 1;
        }
    }
    assert!(
        vus.keys().all(|(.., etat)| [0, 111].contains(etat)),
        "{vus:#?}"
    );
}

/// « Déplacer vers… » d'un élément qu'un autre a fermé : rien n'est proposé, et
/// la fenêtre dit pourquoi.
#[tokio::test]
async fn deplacer_vers_ne_propose_rien_pour_un_element_ferme() {
    let mut c = cas().await;
    let [note, fichier, ..] = c.choses.map(|(_, id)| id);
    executer(
        &c.app,
        &format!(
            "UPDATE notes SET lecture_seule = 1 WHERE id = {note};
             UPDATE files SET lecture_seule = 1 WHERE id = {fichier}"
        ),
    )
    .await;
    for element in [format!("note={note}"), format!("fichier={fichier}")] {
        let url = format!("/destinations?{element}");
        let r = c.eve.get_fragment(&url).await;
        assert_eq!(r.status, StatusCode::OK, "{element} : {}", r.body);
        assert!(!r.body.contains("name=\"space_id\""), "{element}");
        assert!(r.body.contains("en lecture seule"), "{element}");
        // Son auteur et le créateur le rangent toujours.
        for qui in [&mut c.bob, &mut c.alice] {
            let r = qui.get_fragment(&url).await;
            assert!(r.body.contains("name=\"space_id\""), "{element}");
        }
    }
}

/// Le faux service finit les conversions en attente, puis Survol les relève.
/// Rend leur nombre.
async fn finir_conversions(app: &TestApp) -> usize {
    let taches: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM jobs WHERE kind = 'convert' AND status = 'queued'")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    let service = |spec: &tools::JobSpec, dir: &Path, _: &dyn Fn(u8)| {
        std::fs::write(dir.join(&spec.output), b"copie").map_err(|e| e.to_string())
    };
    for tache in &taches {
        let dir = tools::job_dir(&app.work_dir, *tache);
        std::fs::write(dir.join("started"), "").unwrap();
        tools::worker::process_job(&dir, &service);
    }
    tools::collect(&app.state).await.unwrap();
    taches.len()
}

/// Bob convertit le fichier d'Ève, qui le sort du groupe avant la fin : la copie,
/// au nom de Bob, reste dans le groupe. S'il n'en est plus membre, pas de copie.
#[tokio::test]
async fn une_conversion_en_cours_reste_dans_le_groupe() {
    let mut vus = Vec::new();
    for geste in ["", "dossier sorti", "fichier sorti", "retiré"] {
        let mut c = cas().await;
        let (bob, eve) = (c.app.user_id(BOB).await, c.app.user_id(EVE).await);
        let ecole = c.ecole;
        executer(
            &c.app,
            &format!(
                "INSERT INTO folders (id, user_id, space_id, name, created_at)
                   VALUES (910, {eve}, {ecole}, 'Ève', 0)"
            ),
        )
        .await;
        c.eve.upload_in_folder("IMG_1.HEIC", b"heic", 910).await;
        let fichier = "SELECT id FROM files WHERE name = 'IMG_1.HEIC' AND folder_id = 910";
        let fichier = nombre(&c.app, fichier).await;
        // Chacun sa conversion : celle d'Ève suit toujours son fichier.
        for qui in [&mut c.bob, &mut c.eve] {
            let r = qui
                .post(&format!("/files/{fichier}/convert"), &[("to", "jpg")])
                .await;
            assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
        }
        let perso = c.app.space_id(EVE, "perso").await;
        let ailleurs = perso.to_string();
        let ou = [("space_id", ailleurs.as_str())];
        let r = match geste {
            "dossier sorti" => c.eve.post("/folders/910/move", &ou).await,
            "fichier sorti" => c.eve.post(&format!("/files/{fichier}/move"), &ou).await,
            "retiré" => {
                let retirer = format!("/settings/spaces/{ecole}/members/{bob}/remove");
                c.alice.post(&retirer, &[]).await
            }
            _ => c.eve.get("/files").await,
        };
        assert!(!r.status.is_client_error(), "{geste} : {}", r.body);
        assert_eq!(finir_conversions(&c.app).await, 2);
        // Où est la copie de chacun : l'espace, et le dossier (0 : la racine).
        let mut copies = Vec::new();
        for qui in [bob, eve] {
            let copie: Option<(i64, Option<i64>)> = sqlx::query_as(
                "SELECT space_id, folder_id FROM files WHERE user_id = ? AND mime = 'image/jpeg'",
            )
            .bind(qui)
            .fetch_optional(&c.app.state.db)
            .await
            .unwrap();
            copies.push(match copie {
                None => "aucune".to_string(),
                Some((espace, dossier)) => {
                    let espace = match espace {
                        e if e == ecole => "groupe",
                        e if e == perso => "Perso d'Ève",
                        _ => "ailleurs",
                    };
                    format!("{espace} {}", dossier.unwrap_or(0))
                }
            });
        }
        let reste =
            "SELECT count(*) FROM jobs WHERE kind = 'convert' AND status IN ('queued', 'running')";
        assert_eq!(nombre(&c.app, reste).await, 0, "{geste}");
        vus.push((geste, copies.join(", ")));
    }
    assert_eq!(
        vus,
        [
            ("", "groupe 910, groupe 910".to_string()),
            ("dossier sorti", "groupe 0, Perso d'Ève 910".to_string()),
            ("fichier sorti", "groupe 0, Perso d'Ève 0".to_string()),
            ("retiré", "aucune, groupe 910".to_string()),
        ]
    );
}

/// Un fichier de Temporaire gardé pendant sa conversion : la copie arrive à côté
/// de lui, dans l'espace et le dossier choisis.
#[tokio::test]
async fn garder_un_fichier_emmene_sa_conversion() {
    let mut c = cas().await;
    let (bob, ecole) = (c.app.user_id(BOB).await, c.ecole);
    let perso = c.app.space_id(BOB, "perso").await;
    c.bob.upload_to_tools("IMG_1.HEIC", b"heic").await;
    let fichier = "SELECT id FROM files WHERE name = 'IMG_1.HEIC' AND expires_at IS NOT NULL";
    let fichier = nombre(&c.app, fichier).await;
    executer(
        &c.app,
        &format!(
            "INSERT INTO folders (id, user_id, space_id, name, created_at)
               VALUES (920, {bob}, {perso}, 'Photos', 0);
             UPDATE files SET space_id = {ecole} WHERE id = {fichier}"
        ),
    )
    .await;
    let convertir = format!("/files/{fichier}/convert");
    let r = c.bob.post(&convertir, &[("to", "jpg")]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let ou = perso.to_string();
    let r = c
        .bob
        .post(
            &format!("/files/{fichier}/keep"),
            &[("space_id", &ou), ("folder_id", "920")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert_eq!(finir_conversions(&c.app).await, 1);
    let copie: (i64, Option<i64>) =
        sqlx::query_as("SELECT space_id, folder_id FROM files WHERE mime = 'image/jpeg'")
            .fetch_one(&c.app.state.db)
            .await
            .unwrap();
    assert_eq!(copie, (perso, Some(920)));
}

/// « Remplacer l'original » ramène la copie chez l'original : une conversion en
/// cours de cette copie y va aussi.
#[tokio::test]
async fn remplacer_l_original_emmene_la_conversion_de_la_copie() {
    let mut c = cas().await;
    let ecole = c.ecole.to_string();
    let perso = c.app.space_id(BOB, "perso").await;
    executer(
        &c.app,
        &format!(
            "INSERT INTO folders (id, user_id, space_id, name, created_at)
               VALUES (920, {}, {perso}, 'Photos', 0)",
            c.app.user_id(BOB).await
        ),
    )
    .await;
    c.bob.upload_in_folder("IMG_1.HEIC", b"heic", 920).await;
    let original = nombre(&c.app, "SELECT id FROM files WHERE mime = 'image/heic'").await;
    let convertir = format!("/files/{original}/convert");
    c.bob.post(&convertir, &[("to", "jpg")]).await;
    assert_eq!(finir_conversions(&c.app).await, 1);
    let tache = nombre(&c.app, "SELECT id FROM jobs WHERE kind = 'convert'").await;
    let copie = nombre(&c.app, "SELECT id FROM files WHERE mime = 'image/jpeg'").await;
    // La copie passe dans le groupe, une seconde conversion part de là.
    let ranger = format!("/files/{copie}/move");
    c.bob.post(&ranger, &[("space_id", &ecole)]).await;
    let convertir = format!("/files/{copie}/convert");
    c.bob.post(&convertir, &[("to", "png")]).await;
    let remplacer = format!("/files/jobs/{tache}/replace");
    let r = c.bob.post(&remplacer, &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert_eq!(finir_conversions(&c.app).await, 1);
    let places: Vec<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT space_id, folder_id FROM files WHERE mime IN ('image/jpeg', 'image/png')",
    )
    .fetch_all(&c.app.state.db)
    .await
    .unwrap();
    assert_eq!(places, [(perso, Some(920)); 2]);
}

/// Une fenêtre « Déplacer vers… » vide dit pourquoi : un groupe archivé n'est pas
/// un élément fermé.
#[tokio::test]
async fn deplacer_vers_dit_pourquoi_rien_n_est_propose() {
    let mut c = cas().await;
    let note = c.choses[0].1;
    let archiver = format!("/settings/spaces/{}/archive", c.ecole);
    let r = c.alice.post(&archiver, &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let url = format!("/destinations?note={note}");
    let r = c.eve.get_fragment(&url).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(!r.body.contains("name=\"space_id\""), "{}", r.body);
    assert!(!r.body.contains("en lecture seule"), "{}", r.body);
    assert!(r.body.contains("Ce groupe est archivé"), "{}", r.body);
    // Son auteur le sort toujours, sans phrase.
    let r = c.bob.get_fragment(&url).await;
    assert!(r.body.contains("name=\"space_id\""), "{}", r.body);
    assert!(!r.body.contains("Ce groupe est archivé"), "{}", r.body);
    // Fermé en plus : c'est la lecture seule qui compte.
    executer(
        &c.app,
        &format!("UPDATE notes SET lecture_seule = 1 WHERE id = {note}"),
    )
    .await;
    let r = c.eve.get_fragment(&url).await;
    assert!(r.body.contains("en lecture seule"), "{}", r.body);
}
