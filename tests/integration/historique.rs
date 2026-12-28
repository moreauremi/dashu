//! Historique d'une note (SPEC, « Historique d'une note ») : ce qui est gardé,
//! combien de temps, qui le lit, et la remise.

use crate::api_contenu::tool;
use crate::app_connexion::{executer, nombre, telephone};
use crate::common::{ALICE, API_TOKEN, BOB, Client, TestApp, TestResponse, token};
use crate::notes_direct::note_in;
use axum::http::{Method, StatusCode};
use serde_json::json;

const EVE: &str = "eve@example.test";

async fn ecrire(c: &mut Client, note: i64, texte: &str) {
    let r = c
        .post(
            &format!("/notes/{note}"),
            &[("title", "Projet"), ("body_md", texte)],
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
}

async fn remplacer(app: &TestApp, jeton: &str, note: i64, texte: &str) {
    let r = tool(
        app,
        jeton,
        "remplacer_note",
        json!({ "id": note, "body_md": texte }),
    )
    .await;
    assert_eq!(r["isError"], false, "{r}");
}

/// Les textes gardés en clair, du plus ancien au plus récent, avec leur numéro.
async fn versions(app: &TestApp, note: i64) -> Vec<(i64, String)> {
    let rangees: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, body_md FROM note_versions WHERE note_id = ? ORDER BY id")
            .bind(note)
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    let cle = dashu::notes::cle::cle();
    rangees
        .into_iter()
        .map(|(id, texte)| {
            assert!(texte.starts_with("c1:"), "chiffrée en base");
            (id, cle.texte(note, &texte).unwrap())
        })
        .collect()
}

async fn textes(app: &TestApp, note: i64) -> Vec<String> {
    versions(app, note).await.into_iter().map(|v| v.1).collect()
}

async fn page(c: &mut Client, chemin: &str) -> TestResponse {
    let r = c.get(chemin).await;
    assert_eq!(r.status, StatusCode::OK, "{chemin}");
    r
}

#[tokio::test]
async fn claude_remplace_et_la_personne_remet() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let jeton = token(&app, ALICE, "Claude").await;
    let note = note_in(&app, ALICE, "ecole", "Mon **vrai** texte").await;

    remplacer(&app, &jeton, note, "Texte de Claude").await;
    remplacer(&app, &jeton, note, "Texte de Claude").await;
    assert_eq!(textes(&app, note).await, ["Mon **vrai** texte"]);

    assert!(
        page(&mut alice, &format!("/notes/{note}"))
            .await
            .body
            .contains(&format!("href=\"/notes/{note}/historique\""))
    );
    let liste = page(&mut alice, &format!("/notes/{note}/historique")).await;
    assert!(liste.body.contains("Avant une modification de Claude"));
    let version = versions(&app, note).await[0].0;
    let chemin = format!("/notes/{note}/historique/{version}");
    assert!(liste.body.contains(&chemin));
    let vue = page(&mut alice, &chemin).await;
    assert!(vue.body.contains("Mon <strong>vrai</strong> texte"));
    assert!(vue.body.contains("Remettre cette version"));

    let r = alice.post(&chemin, &[]).await;
    assert_eq!(r.location(), format!("/notes/{note}"));
    assert_eq!(app.note_text(note).await.1, "Mon **vrai** texte");
    assert_eq!(
        textes(&app, note).await,
        ["Mon **vrai** texte", "Texte de Claude"]
    );
    let liste = page(&mut alice, &format!("/notes/{note}/historique")).await;
    assert!(liste.body.contains("Avant le retour à une autre version"));
}

#[tokio::test]
async fn une_rafale_de_claude_ne_chasse_pas_le_texte_d_avant() {
    let app = TestApp::new().await;
    let jeton = token(&app, ALICE, "Claude").await;
    let note = note_in(&app, ALICE, "ecole", "Écrit à la main").await;
    for i in 0..35 {
        remplacer(&app, &jeton, note, &format!("Essai {i}")).await;
    }
    let gardes = textes(&app, note).await;
    assert_eq!(gardes.len(), 30);
    assert_eq!(gardes[0], "Écrit à la main");
    assert_eq!(gardes[29], "Essai 33");

    // Des versions espacées : la plus ancienne part d'abord.
    executer(
        &app,
        "UPDATE note_versions SET created_at = created_at - 700 * (100 - id)",
    )
    .await;
    remplacer(&app, &jeton, note, "Dernier").await;
    let gardes = textes(&app, note).await;
    assert_eq!(gardes.len(), 30);
    assert_eq!(gardes[0], "Essai 5");

    // Trente jours plus tard, il n'y en a plus.
    dashu::trash::purge_at(&app.state, dashu::time::now() + 29 * 86_400)
        .await
        .unwrap();
    assert!(!textes(&app, note).await.is_empty());
    dashu::trash::purge_at(&app.state, dashu::time::now() + 31 * 86_400)
        .await
        .unwrap();
    assert!(textes(&app, note).await.is_empty());
}

#[tokio::test]
async fn ce_qu_une_personne_ecrit_au_milieu_d_une_rafale_reste() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let jeton = token(&app, ALICE, "Claude").await;
    let note = note_in(&app, ALICE, "ecole", "Avant").await;
    remplacer(&app, &jeton, note, "Claude commence").await;
    ecrire(&mut alice, note, "Alice au milieu").await;
    for i in 0..40 {
        remplacer(&app, &jeton, note, &format!("Essai {i}")).await;
    }
    let gardes = textes(&app, note).await;
    assert_eq!(gardes.len(), 30);
    assert_eq!(gardes[..3], ["Avant", "Claude commence", "Alice au milieu"]);
}

#[tokio::test]
async fn un_espace_plein_ne_vide_pas_les_autres() {
    let app = TestApp::new().await;
    let jeton = token(&app, ALICE, "Claude").await;
    let perso = note_in(&app, ALICE, "perso", "À moi").await;
    let ecole = note_in(&app, ALICE, "ecole", "Un").await;
    remplacer(&app, &jeton, perso, "Suite").await;
    remplacer(&app, &jeton, ecole, "Deux").await;
    executer(&app, "UPDATE note_versions SET taille = 20000000").await;
    remplacer(&app, &jeton, ecole, "Trois").await;
    assert_eq!(textes(&app, perso).await, ["À moi"]);
    assert_eq!(textes(&app, ecole).await, ["Deux"]);
    // Tous les espaces du compte : 160 Mo, pris sur celui où l'on écrit.
    executer(
        &app,
        &format!("UPDATE note_versions SET taille = 160000000 WHERE note_id = {perso}"),
    )
    .await;
    remplacer(&app, &jeton, ecole, "Quatre").await;
    assert_eq!(textes(&app, perso).await, ["À moi"]);
    assert_eq!(textes(&app, ecole).await, ["Trois"]);
}

#[tokio::test]
async fn la_remise_est_exacte_meme_tres_longue() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let jeton = token(&app, ALICE, "Claude").await;
    let long = "é".repeat(200_001);
    let note = note_in(&app, ALICE, "ecole", "Court").await;
    ecrire(&mut alice, note, &long).await;
    // Claude a lu la note ; ce qui a changé depuis ne se mêle pas à la version remise.
    let lue = tool(&app, &jeton, "lire_note", json!({ "id": note })).await;
    assert_eq!(lue["isError"], false);
    remplacer(&app, &jeton, note, "Résumé").await;
    ecrire(&mut alice, note, "Résumé, et une suite").await;
    let v = versions(&app, note).await;
    let (version, _) = v.iter().find(|v| v.1 == long).unwrap();
    let r = alice
        .post(&format!("/notes/{note}/historique/{version}"), &[])
        .await;
    assert_eq!(r.location(), format!("/notes/{note}"));
    assert!(app.note_text(note).await.1 == long, "le texte exact");
    // L'API garde sa limite.
    let corps = Some(json!({ "body_md": format!("{long}é"), "remise": true }));
    let chemin = format!("/api/v1/notes/{note}");
    let (statut, _) = app.api(Method::PATCH, &chemin, corps, Some(&jeton)).await;
    assert_eq!(statut, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn une_personne_qui_ecrit_laisse_le_texte_d_avant_sa_seance() {
    let app = TestApp::new().await;
    let (acces, _) = telephone(&app, ALICE).await;
    let mut alice = app.logged_in(ALICE).await;
    let jeton = token(&app, ALICE, "Claude").await;
    let note = note_in(&app, ALICE, "ecole", "Hier").await;
    for texte in ["Aujourd'hui", "Aujourd'hui, encore", ""] {
        ecrire(&mut alice, note, texte).await;
    }
    // L'app iPhone écrit comme une personne.
    let corps = Some(json!({ "body_md": "Depuis le téléphone" }));
    let chemin = format!("/api/app/v1/notes/{note}");
    let (statut, rendu) = app.api(Method::PATCH, &chemin, corps, Some(&acces)).await;
    assert_eq!(statut, StatusCode::OK, "{rendu}");
    assert_eq!(textes(&app, note).await, ["Hier"]);
    // Le texte que Claude vient d'écrire se garde avant d'être repris.
    remplacer(&app, &jeton, note, "Claude").await;
    ecrire(&mut alice, note, "Repris").await;
    assert_eq!(
        textes(&app, note).await,
        ["Hier", "Depuis le téléphone", "Claude"]
    );

    // Une note qu'on commence n'a pas de version de ses premiers mots.
    let r = alice.post("/e/ecole/notes", &[]).await;
    let neuve = r.location().rsplit('/').next().unwrap().parse().unwrap();
    for texte in ["Bon", "Bonjour"] {
        ecrire(&mut alice, neuve, texte).await;
    }
    assert!(textes(&app, neuve).await.is_empty());
}

#[tokio::test]
async fn qui_lit_et_qui_remet() {
    let app = TestApp::with_emails(&[EVE]).await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    app.add_user(EVE).await;
    let mut eve = app.logged_in(EVE).await;
    let jeton = token(&app, ALICE, "Claude").await;
    let note = note_in(&app, ALICE, "ecole", "Avant l'arrivée de Bob").await;
    remplacer(&app, &jeton, note, "Quand Bob est là").await;
    app.share_space(ALICE, "ecole", BOB).await;
    // La première version est remplacée avant son arrivée, la seconde après.
    executer(
        &app,
        "UPDATE note_versions SET created_at = created_at - 60",
    )
    .await;
    executer(
        &app,
        &format!(
            "UPDATE space_members SET joined_at = {}",
            dashu::time::now() - 30
        ),
    )
    .await;
    remplacer(&app, &jeton, note, "Maintenant").await;
    let v = versions(&app, note).await;
    let chemin = |i: usize| format!("/notes/{note}/historique/{}", v[i].0);
    let liste = format!("/notes/{note}/historique");

    // Le propriétaire voit tout, le membre ce qu'il a pu lire.
    let vue = page(&mut alice, &liste).await.body;
    assert!(vue.contains(&chemin(0)) && vue.contains(&chemin(1)));
    let vue = page(&mut bob, &liste).await.body;
    assert!(!vue.contains(&chemin(0)) && vue.contains(&chemin(1)));
    assert!(vue.contains("demandée par"), "{vue}");
    assert_eq!(bob.get(&chemin(0)).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        bob.post(&chemin(0), &[]).await.status,
        StatusCode::NOT_FOUND
    );

    // Lecture seule : il lit la version, il ne la remet pas.
    let seule = format!("/notes/{note}/lecture-seule");
    alice.post(&seule, &[("seule", "oui")]).await;
    let vue = page(&mut bob, &chemin(1)).await.body;
    assert!(vue.contains("Quand Bob est là") && !vue.contains("Remettre cette version"));
    bob.post(&chemin(1), &[]).await;
    assert_eq!(app.note_text(note).await.1, "Maintenant");
    alice.post(&seule, &[("seule", "non")]).await;
    bob.post(&chemin(1), &[]).await;
    assert_eq!(app.note_text(note).await.1, "Quand Bob est là");

    // Ni quelqu'un d'autre, ni un ancien membre, ni par le numéro d'une autre note.
    let autre = note_in(&app, EVE, "ecole", "À Eve").await;
    let croise = format!("/notes/{autre}/historique/{}", v[1].0);
    assert_eq!(eve.get(&croise).await.status, StatusCode::NOT_FOUND);
    executer(&app, "DELETE FROM space_members").await;
    for c in [&mut bob, &mut eve] {
        for chemin in [&liste, &chemin(1)] {
            assert_eq!(c.get(chemin).await.status, StatusCode::NOT_FOUND);
        }
        assert_eq!(c.post(&chemin(1), &[]).await.status, StatusCode::NOT_FOUND);
    }
    assert_eq!(app.note_text(note).await.1, "Quand Bob est là");
}

/// Déplacée et réécrite d'un même envoi : le texte remplacé est gardé, sauf devant de nouveaux lecteurs.
#[tokio::test]
async fn deplacee_et_reecrite_d_un_meme_envoi() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    app.logged_in(BOB).await;
    let note = note_in(&app, ALICE, "ecole", "Un").await;
    app.share_space(ALICE, "entreprise", BOB).await;
    for (espace, texte, gardes) in [
        ("perso", "Deux", vec!["Un"]),
        ("perso", "Trois", vec!["Un", "Deux"]),
        ("entreprise", "Quatre", vec![]),
        ("ecole", "Cinq", vec!["Quatre"]),
        // Sans rien réécrire, elle change quand même d'espace.
        ("perso", "Cinq", vec![]),
    ] {
        let (status, rendu) = app
            .api(
                Method::PATCH,
                &format!("/api/v1/notes/{note}"),
                Some(json!({ "space": espace, "body_md": texte })),
                Some(API_TOKEN),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{rendu}");
        assert_eq!(
            (&rendu["space"], &rendu["body_md"]),
            (&json!(espace), &json!(texte))
        );
        assert_eq!(textes(&app, note).await, gardes, "{espace} : {texte}");
    }
}

#[tokio::test]
async fn deplacee_jetee_copiee_supprimee() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let jeton = token(&app, ALICE, "Claude").await;
    let note = note_in(&app, ALICE, "ecole", "Avant").await;
    remplacer(&app, &jeton, note, "Après").await;

    // La corbeille, aller et retour : l'historique suit.
    alice.post(&format!("/notes/{note}/delete"), &[]).await;
    let liste = format!("/notes/{note}/historique");
    assert_eq!(alice.get(&liste).await.status, StatusCode::NOT_FOUND);
    alice
        .post(&format!("/settings/trash/note/{note}/restore"), &[])
        .await;
    assert_eq!(textes(&app, note).await, ["Avant"]);

    // Une copie n'en a pas.
    alice.post(&format!("/notes/{note}/copier"), &[]).await;
    let toutes = "SELECT count(*) FROM note_versions";
    assert_eq!(nombre(&app, toutes).await, 1);

    // La fenêtre « Déplacer » le dit avant ; un fichier n'a pas d'historique.
    let fenetre = alice
        .get_fragment(&format!("/destinations?note={note}"))
        .await;
    assert!(fenetre.body.contains("historique de la note s"));
    let ecole = app.space_id(ALICE, "ecole").await;
    let dossier: i64 = sqlx::query_scalar(
        "INSERT INTO folders (user_id, space_id, name, created_at)
         SELECT user_id, id, 'Cours', 0 FROM spaces WHERE id = ? RETURNING id",
    )
    .bind(ecole)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let fenetre = alice
        .get_fragment(&format!("/destinations?dossier={dossier}"))
        .await;
    assert!(fenetre.body.contains("historique des notes du dossier"));
    let page_suppr = page(&mut alice, &format!("/settings/spaces/{ecole}/delete")).await;
    assert!(page_suppr.body.contains("l'historique des notes s'efface"));

    // Un autre espace, par le site puis par le connecteur : il n'en reste rien.
    let perso = app.space_id(ALICE, "perso").await.to_string();
    alice
        .post(&format!("/notes/{note}/move"), &[("space_id", &perso)])
        .await;
    assert_eq!(nombre(&app, toutes).await, 0);
    remplacer(&app, &jeton, note, "Encore").await;
    assert_eq!(nombre(&app, toutes).await, 1);
    let r = tool(
        &app,
        &jeton,
        "deplacer_note",
        json!({ "id": note, "space": "ecole" }),
    )
    .await;
    assert_eq!(r["isError"], false, "{r}");
    assert_eq!(nombre(&app, toutes).await, 0);

    // Effacée pour de bon.
    remplacer(&app, &jeton, note, "Fin").await;
    assert_eq!(nombre(&app, toutes).await, 1);
    alice.post(&format!("/notes/{note}/delete"), &[]).await;
    alice
        .post(&format!("/settings/trash/note/{note}/erase"), &[])
        .await;
    assert_eq!(nombre(&app, toutes).await, 0);
}
