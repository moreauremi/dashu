//! Les cartes de Messages (src/messagerie/cartes.rs) : le titre d'un lien n'est
//! rendu qu'à qui peut ouvrir l'élément ; tous les autres cas se ressemblent.

use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::common::{ALICE, BOB, Client, TestApp, TestResponse};
use crate::md_depose::deposer;
use crate::messagerie::{API, a_deux, corps, dire, groupe, repondre};
use crate::messagerie_perso::{CARO, executer, navigateur, personnels};
use crate::notes_direct::note_in;

/// Alice, Bob et Caro dans un groupe. École, à Alice, est partagée avec Bob
/// seulement : une note, un fichier, une tâche et un rendez-vous d'Alice.
struct Cas {
    app: TestApp,
    alice: Client,
    bob: Client,
    caro: Client,
    groupe: i64,
    note: i64,
    liens: [String; 4],
}

async fn cas() -> Cas {
    let app = personnels().await;
    app.share_space(BOB, "perso", CARO).await;
    let mut alice = navigateur(&app, ALICE).await;
    let mut bob = navigateur(&app, BOB).await;
    let mut caro = navigateur(&app, CARO).await;
    let groupe = groupe(&app, &mut alice, "Festival", &[BOB, CARO]).await;
    for membre in [&mut bob, &mut caro] {
        assert_eq!(repondre(membre, groupe, true).await, StatusCode::NO_CONTENT);
    }
    let ecole = app.space_id(ALICE, "ecole").await;
    let note = note_in(&app, ALICE, "ecole", "Texte secret").await;
    let r = deposer(&mut alice, "budget.pdf", b"%PDF-1.4 contenu", ecole, "").await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let fichier = r.header("x-file-id").to_string();
    let tache = inserer(
        &app,
        ecole,
        "INSERT INTO tasks (user_id, space_id, title, created_at)
         VALUES (?, ?, 'Louer la salle', 0) RETURNING id",
    )
    .await;
    let evenement = inserer(
        &app,
        ecole,
        "INSERT INTO events (user_id, space_id, title, starts_at, ends_at, partage, created_at, updated_at)
         VALUES (?, ?, 'Montage', 1, 2, 1, 0, 0) RETURNING id",
    )
    .await;
    Cas {
        app,
        alice,
        bob,
        caro,
        groupe,
        note,
        liens: [
            format!("/notes/{note}"),
            format!("/files/{fichier}"),
            format!("/tasks/{tache}"),
            format!("/calendar/events/{evenement}"),
        ],
    }
}

async fn inserer(app: &TestApp, espace: i64, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .bind(app.user_id(ALICE).await)
        .bind(espace)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn demander(qui: &mut Client, chemin: &str, liens: &str) -> TestResponse {
    let adresse = reqwest::Url::parse_with_params("http://x/", [("links", liens)]).unwrap();
    let liens = adresse.query().unwrap();
    qui.get(&format!("{API}{chemin}/cards?{liens}")).await
}

async fn cartes(qui: &mut Client, liens: &str) -> Value {
    let r = demander(qui, "", liens).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    corps(&r)["cards"].clone()
}

/// Ce que l'auteur apprend avant d'envoyer dans cette conversation.
async fn fermes(qui: &mut Client, conversation: i64, lien: &str) -> Value {
    let r = demander(qui, &format!("/conversations/{conversation}"), lien).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    corps(&r)["cards"][0]["cannot_open"].clone()
}

#[tokio::test]
async fn le_titre_va_a_qui_peut_ouvrir_et_a_personne_d_autre() {
    let mut c = cas().await;
    let tous = c.liens.join(" ");
    let vues = cartes(&mut c.alice, &tous).await;
    let espace = vues[0]["space"].clone();
    assert!(espace.is_string(), "{vues}");
    let attendus = [
        ("note", "Projet"),
        ("file", "budget.pdf"),
        ("task", "Louer la salle"),
        ("event", "Montage"),
    ];
    for (i, (genre, titre)) in attendus.iter().enumerate() {
        let attendue =
            json!({ "kind": genre, "title": titre, "space": espace, "href": c.liens[i] });
        assert_eq!(vues[i], attendue);
    }
    // Bob, membre : tout sauf le rendez-vous, dont la page n'est qu'à Alice.
    let chez_bob = cartes(&mut c.bob, &tous).await;
    for (i, (_, titre)) in attendus.iter().enumerate().take(3) {
        assert_eq!(chez_bob[i]["title"], *titre);
    }
    assert!(chez_bob[3].is_null());

    // Caro, hors de l'espace : la même réponse, à l'octet près, que pour des
    // numéros qui n'existent pas.
    let faux = "/notes/999999 /files/999999 /tasks/999999 /calendar/events/999999";
    for chemin in [String::new(), format!("/conversations/{}", c.groupe)] {
        let ferme = demander(&mut c.caro, &chemin, &tous).await;
        let absent = demander(&mut c.caro, &chemin, faux).await;
        assert_eq!(ferme.status, StatusCode::OK);
        assert_eq!(ferme.status, absent.status);
        assert_eq!(ferme.body, r#"{"cards":[null,null,null,null]}"#);
        assert_eq!(ferme.body, absent.body);
    }
    // La carte s'ouvre quand la page s'ouvre, et seulement alors.
    for lien in &c.liens {
        for qui in [&mut c.alice, &mut c.bob, &mut c.caro] {
            let ouverte = qui.get(lien).await.status != StatusCode::NOT_FOUND;
            let carte = !cartes(qui, lien).await[0].is_null();
            assert_eq!(ouverte, carte, "{lien}");
        }
    }
}

#[tokio::test]
async fn depart_corbeille_outil_eteint_et_espace_supprime_ferment_la_carte() {
    let mut c = cas().await;
    let note = c.liens[0].clone();
    let id_bob = c.app.user_id(BOB).await;
    let id_caro = c.app.user_id(CARO).await;
    // Outil Notes éteint chez Bob : sa page est introuvable, sa carte aussi.
    let sql = format!(
        "INSERT INTO tool_grants (user_id, tool, granted_at) VALUES ({id_bob}, 'notes', 0)"
    );
    executer(&c.app, &sql).await;
    assert_eq!(c.bob.get(&note).await.status, StatusCode::NOT_FOUND);
    assert!(cartes(&mut c.bob, &note).await[0].is_null());
    // Alice ne l'apprend pas : pour elle, Bob est dans l'espace.
    assert_eq!(
        fermes(&mut c.alice, c.groupe, &note).await,
        json!([id_caro])
    );
    executer(&c.app, "DELETE FROM tool_grants").await;
    assert!(!cartes(&mut c.bob, &note).await[0].is_null());

    // Bob quitte l'espace.
    let ecole = c.app.space_id(ALICE, "ecole").await;
    let sql = format!("DELETE FROM space_members WHERE space_id = {ecole}");
    executer(&c.app, &sql).await;
    assert!(cartes(&mut c.bob, &note).await[0].is_null());
    assert_eq!(
        fermes(&mut c.alice, c.groupe, &note).await,
        json!([id_bob, id_caro])
    );

    // Corbeille : plus de carte, même pour Alice.
    let r = c.alice.post(&format!("{note}/delete"), &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert!(cartes(&mut c.alice, &note).await[0].is_null());
    // Espace supprimé : le fichier non plus.
    let sql = format!("UPDATE spaces SET deleted_at = 1 WHERE id = {ecole}");
    executer(&c.app, &sql).await;
    let fichier = c.liens[1].clone();
    assert!(cartes(&mut c.alice, &fichier).await[0].is_null());
}

#[tokio::test]
async fn seul_un_membre_qui_peut_ouvrir_apprend_qui_ne_peut_pas() {
    let mut c = cas().await;
    let id_alice = c.app.user_id(ALICE).await;
    let id_bob = c.app.user_id(BOB).await;
    let id_caro = c.app.user_id(CARO).await;
    let note = c.liens[0].clone();
    assert_eq!(
        fermes(&mut c.alice, c.groupe, &note).await,
        json!([id_caro])
    );
    assert_eq!(fermes(&mut c.bob, c.groupe, &note).await, json!([id_caro]));
    // Un rendez-vous ne s'ouvre que chez qui l'a créé.
    let evenement = c.liens[3].clone();
    assert_eq!(
        fermes(&mut c.alice, c.groupe, &evenement).await,
        json!([id_bob, id_caro])
    );
    // Une note d'un espace de Bob, commun avec Caro : Alice est dehors.
    let ailleurs = note_in(&c.app, BOB, "perso", "À nous deux").await;
    let ailleurs = format!("/notes/{ailleurs}");
    assert_eq!(
        fermes(&mut c.bob, c.groupe, &ailleurs).await,
        json!([id_alice])
    );
    assert!(cartes(&mut c.alice, &ailleurs).await[0].is_null());
    // Un fichier de Temporaire n'est qu'à son auteur, et n'a pas d'espace.
    let r = c.alice.upload_to_tools("brouillon.pdf", b"%PDF-1.4").await;
    let temporaire = format!("/files/{}", r.header("x-file-id"));
    let vue = cartes(&mut c.alice, &temporaire).await;
    assert_eq!(vue[0]["title"], "brouillon.pdf");
    assert!(vue[0]["space"].is_null());
    assert!(cartes(&mut c.bob, &temporaire).await[0].is_null());

    // Pour chaque genre, la liste dit la même chose que la page ouverte.
    for lien in c.liens.iter().chain([&temporaire]) {
        let mut refuses = Vec::new();
        for (id, membre) in [(id_bob, &mut c.bob), (id_caro, &mut c.caro)] {
            if membre.get(lien).await.status == StatusCode::NOT_FOUND {
                refuses.push(id);
            }
        }
        let dits = fermes(&mut c.alice, c.groupe, lien).await;
        assert_eq!(dits, json!(refuses), "{lien}");
    }

    // Hors de la conversation : 404, que la note existe ou non.
    let deux = a_deux(&c.app, &mut c.alice, BOB).await;
    dire(&mut c.alice, deux, "à deux").await;
    for conversation in [deux, 999_999] {
        for lien in [note.as_str(), "/notes/999999", "nimporte"] {
            let r = demander(&mut c.caro, &format!("/conversations/{conversation}"), lien).await;
            assert_eq!(r.status, StatusCode::NOT_FOUND);
        }
    }
    // Partie du groupe : pareil.
    let r = c
        .caro
        .post_json(
            &format!("{API}/conversations/{}/leave", c.groupe),
            &json!({}),
        )
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    let r = demander(&mut c.caro, &format!("/conversations/{}", c.groupe), &note).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(fermes(&mut c.alice, c.groupe, &note).await, json!([]));
}

/// Une suspension ou un accord retiré ne se devine pas : la réponse de
/// l'auteur ne change pas. La personne en cause, elle, n'a plus rien.
#[tokio::test]
async fn une_suspension_ou_un_accord_retire_ne_change_pas_la_reponse() {
    let mut c = cas().await;
    let note = c.liens[0].clone();
    let deux = a_deux(&c.app, &mut c.alice, CARO).await;
    dire(&mut c.alice, deux, "bonjour").await;
    let au_groupe = format!("/conversations/{}", c.groupe);
    let a_deux = format!("/conversations/{deux}");
    let avant = [
        demander(&mut c.alice, &au_groupe, &note).await.body,
        demander(&mut c.alice, &a_deux, &note).await.body,
    ];
    for colonne in ["suspended_at", "messages_retrait_le"] {
        let regler = |valeur: &str| {
            format!("UPDATE users SET {colonne} = {valeur} WHERE email IN ('{BOB}', '{CARO}')")
        };
        executer(&c.app, &regler("2")).await;
        let pendant = [
            demander(&mut c.alice, &au_groupe, &note).await.body,
            demander(&mut c.alice, &a_deux, &note).await.body,
        ];
        assert_eq!(pendant, avant, "{colonne}");
        let r = demander(&mut c.bob, "", &note).await;
        assert_ne!(r.status, StatusCode::OK, "{colonne}");
        assert!(!r.body.contains("Projet"), "{colonne}");
        executer(&c.app, &regler("NULL")).await;
    }
    assert!(!cartes(&mut c.bob, &note).await[0].is_null());
}

#[tokio::test]
async fn adresses_bizarres_trop_de_liens_et_freins() {
    let mut c = cas().await;
    let n = c.note;
    // L'adresse entière, un espace qui n'est pas le sien, des paramètres.
    let bons = format!(
        "http://localhost:3000/notes/{n} http://localhost:3000/e/inconnu/notes/{n}?depuis=/files#a /notes/{n}"
    );
    let vues = cartes(&mut c.alice, &bons).await;
    for i in 0..3 {
        assert_eq!(vues[i]["href"], format!("/notes/{n}"));
    }
    let mauvais = format!(
        "https://exemple.test/notes/{n} http://localhost:3000@exemple.test/notes/{n} //exemple.test/notes/{n} /notes/{n}/historique /notes/-1 /notes/99999999999999999999 javascript:alert(1)"
    );
    let vues = cartes(&mut c.alice, &mauvais).await;
    assert_eq!(vues, json!([null, null, null, null, null, null, null]));
    assert_eq!(cartes(&mut c.alice, "").await, json!([]));

    // Une note sans titre prend sa première ligne, comme partout.
    let r = c
        .alice
        .post(
            &format!("/notes/{n}"),
            &[("title", ""), ("body_md", "Première ligne\n\nsuite")],
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let vue = cartes(&mut c.alice, &format!("/notes/{n}")).await;
    assert_eq!(vue[0]["title"], "Première ligne");

    let conversation = format!("/conversations/{}", c.groupe);
    for (chemin, max) in [("", 50), (conversation.as_str(), 10)] {
        let lien = format!("/notes/{n} ");
        let r = demander(&mut c.alice, chemin, &lien.repeat(max)).await;
        assert_eq!(r.status, StatusCode::OK);
        // Un lien répété garde sa place dans la réponse.
        let vues = corps(&r)["cards"].as_array().unwrap().clone();
        assert_eq!(vues.len(), max);
        assert!(vues.iter().all(|v| !v.is_null() && *v == vues[0]));
        let r = demander(&mut c.alice, chemin, &lien.repeat(max + 1)).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST);
        assert!(!r.body.contains("Première"));
    }

    let id = c.app.user_id(ALICE).await;
    while c.app.state.debit_recherche.check_key(&id).is_ok() {}
    let r = demander(&mut c.alice, "", "/notes/1").await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(!r.header("retry-after").is_empty());

    // Sans session, puis messagerie éteinte.
    let r = demander(&mut c.app.client(), "", &c.liens[0]).await;
    assert_ne!(r.status, StatusCode::OK);
    let eteinte = TestApp::new().await;
    let mut alice = eteinte.logged_in(ALICE).await;
    let r = demander(&mut alice, "", "/notes/1").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}
