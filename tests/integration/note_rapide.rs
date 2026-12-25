//! « Note rapide » (SPEC, « Note rapide ») : créée là où on est, rangée sans
//! recharger l'éditeur, nommée par sa première ligne, et effacée à la fermeture
//! seulement si elle n'a jamais servi.

use crate::common::{ALICE, API_TOKEN, BOB, Client, TestApp, between, note_id};
use crate::notes_direct::{open, recv, send, step};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

/// « Note rapide », puis la page de l'éditeur : l'identifiant et la page.
async fn neuve(client: &mut Client, adresse: &str) -> (i64, String) {
    let creee = client.post(adresse, &[]).await;
    let id = note_id(&creee);
    let page = client.get(creee.location()).await;
    assert_eq!(page.status, StatusCode::OK);
    (id, page.body)
}

/// Ferme la note ; `vide` : la page n'a rien vu s'écrire.
async fn fermer(client: &mut Client, id: i64, champs: &[(&str, &str)]) -> Value {
    let r = client.post(&format!("/notes/{id}/fermer"), champs).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    serde_json::from_str(&r.body).unwrap()
}

const VIDE: &[(&str, &str)] = &[("vide", "1")];

async fn existe(app: &TestApp, id: i64) -> bool {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM notes WHERE id = ?)")
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn une_note_jamais_ecrite_s_efface_sans_corbeille() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (id, page) = neuve(&mut alice, "/notes").await;
    assert!(page.contains("data-neuve"));
    assert!(page.contains("Titre (facultatif)"));

    let r = fermer(&mut alice, id, VIDE).await;
    assert_eq!(r["effacee"], true);
    assert_eq!(r["texte"], "Note vide\u{a0}: rien n'a été gardé.");
    assert!(!existe(&app, id).await);
    let index: i64 = sqlx::query_scalar("SELECT count(*) FROM notes_fts WHERE rowid = ?")
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(index, 0);
    // Une seconde demande ne trouve plus rien.
    let encore = alice.post(&format!("/notes/{id}/fermer"), VIDE).await;
    assert_eq!(encore.status, StatusCode::NOT_FOUND);
}

/// Chaque façon dont une note a pu servir : elle reste, même si la page la dit vide.
#[tokio::test]
async fn une_note_qui_a_servi_reste() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    for (cas, titre, texte) in [
        ("titre", "Courses", ""),
        ("texte", "", "Lait"),
        ("image", "", "![croquis.jpg](/files/3/raw)"),
    ] {
        let (id, _) = neuve(&mut alice, "/notes").await;
        let url = format!("/notes/{id}");
        alice
            .post(&url, &[("title", titre), ("body_md", texte)])
            .await;
        assert_eq!(
            fermer(&mut alice, id, VIDE).await["effacee"],
            false,
            "{cas}"
        );
        assert!(existe(&app, id).await, "{cas}");
        assert_eq!(app.note_text(id).await, (titre.into(), texte.into()));
    }

    // Vidée après coup : son histoire la garde.
    let (id, _) = neuve(&mut alice, "/notes").await;
    let url = format!("/notes/{id}");
    for texte in ["Un mot", ""] {
        alice.post(&url, &[("title", ""), ("body_md", texte)]).await;
    }
    assert_eq!(fermer(&mut alice, id, VIDE).await["effacee"], false);
    assert!(existe(&app, id).await, "vidée après coup");
    alice.post(&format!("{url}/delete"), &[]).await;

    // Une étiquette ; une épingle.
    for (action, champs) in [("tags", vec![("name", "bts")]), ("pin", vec![])] {
        let (id, _) = neuve(&mut alice, "/notes").await;
        alice.post(&format!("/notes/{id}/{action}"), &champs).await;
        assert_eq!(fermer(&mut alice, id, VIDE).await["effacee"], false);
        assert!(existe(&app, id).await, "{action}");
        alice.post(&format!("/notes/{id}/delete"), &[]).await;
    }

    // Une page qui a vu s'écrire quelque chose ne demande pas l'effacement.
    let (id, _) = neuve(&mut alice, "/notes").await;
    assert_eq!(fermer(&mut alice, id, &[]).await["effacee"], false);
    assert!(existe(&app, id).await);
}

/// Un texte peut être en route ailleurs : dans le doute, la note reste.
#[tokio::test]
async fn une_note_ouverte_ailleurs_reste() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    // Un second onglet, ou un rechargement.
    let (id, _) = neuve(&mut alice, "/notes").await;
    let second = alice.get(&format!("/notes/{id}")).await;
    assert!(!second.body.contains("data-neuve"));
    assert_eq!(fermer(&mut alice, id, VIDE).await["effacee"], false);
    assert!(existe(&app, id).await, "second onglet");

    // La note vierge resservie a pu rester ouverte dans la première page.
    let (resservie, page) = neuve(&mut alice, "/notes").await;
    assert_eq!(resservie, id);
    assert!(page.contains("data-neuve"));
    assert_eq!(fermer(&mut alice, id, VIDE).await["effacee"], false);
    assert!(existe(&app, id).await, "resservie");
    alice.post(&format!("/notes/{id}/delete"), &[]).await;

    // L'app iPhone (un deuxième appareil) l'a lue.
    let (id, _) = neuve(&mut alice, "/notes").await;
    app.api(
        Method::GET,
        &format!("/api/v1/notes/{id}"),
        None,
        Some(API_TOKEN),
    )
    .await;
    assert_eq!(fermer(&mut alice, id, VIDE).await["effacee"], false);
    assert!(existe(&app, id).await, "deuxième appareil");
    alice.post(&format!("/notes/{id}/delete"), &[]).await;

    // Créée, mais sa page ne s'est pas affichée ici.
    let creee = alice.post("/notes", &[]).await;
    let id = note_id(&creee);
    assert_eq!(fermer(&mut alice, id, VIDE).await["effacee"], false);
    assert!(existe(&app, id).await, "jamais affichée");
}

#[tokio::test]
async fn la_note_d_un_autre_ne_s_efface_pas() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    app.share_space(ALICE, "ecole", BOB).await;

    let (ecole, _) = neuve(&mut alice, "/e/ecole/notes").await;
    // Bob, membre de l'espace, dit la note vide : elle n'est pas à lui.
    assert_eq!(fermer(&mut bob, ecole, VIDE).await["effacee"], false);
    assert!(existe(&app, ecole).await);

    // Bob l'a ouverte : Alice ne l'efface plus en la fermant.
    let (id, _) = neuve(&mut alice, "/e/entreprise/notes").await;
    assert_eq!(
        bob.post(&format!("/notes/{id}/fermer"), VIDE).await.status,
        StatusCode::NOT_FOUND,
        "un compte sans accès"
    );
    assert!(existe(&app, id).await);
    // La note vierge d'École serait resservie : on repart d'une neuve.
    alice.post(&format!("/notes/{ecole}/delete"), &[]).await;
    let seconde = alice.post("/e/ecole/notes", &[]).await;
    let id = note_id(&seconde);
    alice.get(&format!("/e/ecole/notes/{id}")).await;
    let ouverte = bob.get(&format!("/notes/{id}")).await;
    assert!(!ouverte.body.contains("data-neuve"));
    assert_eq!(fermer(&mut alice, id, VIDE).await["effacee"], false);
    assert!(existe(&app, id).await, "ouverte par un autre");
}

/// Le direct : un mot reçu mais pas encore enregistré garde la note.
#[tokio::test]
async fn un_mot_en_route_garde_la_note() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let addr = app.serve().await;

    let (id, _) = neuve(&mut alice, "/notes").await;
    let mut ws = open(addr, &alice, id, None).await.unwrap();
    assert_eq!(recv(&mut ws).await["type"], "init");
    send(
        &mut ws,
        json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "a" }),
    )
    .await;
    assert_eq!(recv(&mut ws).await["type"], "steps");
    assert_eq!(fermer(&mut alice, id, VIDE).await["effacee"], false);
    assert!(existe(&app, id).await, "étape pas enregistrée");
    drop(ws);
    alice.post(&format!("/notes/{id}/delete"), &[]).await;

    // Le canal ouvert sans rien y écrire ne la garde pas.
    let (id, _) = neuve(&mut alice, "/notes").await;
    let mut ws = open(addr, &alice, id, None).await.unwrap();
    assert_eq!(recv(&mut ws).await["type"], "init");
    assert_eq!(fermer(&mut alice, id, VIDE).await["effacee"], true);
}

#[tokio::test]
async fn ou_ranger_seulement_depuis_la_racine_de_perso() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    app.logged_in(BOB).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    alice
        .post(
            "/folders",
            &[("name", "Réseaux"), ("space_id", &ecole.to_string())],
        )
        .await;
    let dossier: i64 = sqlx::query_scalar("SELECT id FROM folders WHERE name = 'Réseaux'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();

    // Dans un espace ou un dossier : la note y est, rien n'est demandé.
    for adresse in [
        "/e/ecole/notes".to_string(),
        format!("/e/ecole/notes?dossier={dossier}"),
    ] {
        let (id, page) = neuve(&mut alice, &adresse).await;
        assert!(!page.contains("Où ranger"), "{adresse}");
        let r = fermer(&mut alice, id, &[]).await;
        let lieu = if adresse.contains("dossier") {
            "École / Réseaux"
        } else {
            "École"
        };
        assert_eq!(r["texte"], format!("Note rangée dans {lieu}."));
    }

    // Depuis Perso : la question, deux autres espaces au plus.
    let (id, page) = neuve(&mut alice, "/e/perso/notes").await;
    let question = between(&page, "class=\"note-ou\"", "</div>").expect("question");
    assert_eq!(question.matches("hx-post").count(), 3);

    // Sans réponse : la note reste dans Perso, avec de quoi la ranger.
    let r = fermer(&mut alice, id, &[("question", "1")]).await;
    assert_eq!(
        r,
        json!({ "texte": "Note gardée dans Perso.", "effacee": false, "ranger": true })
    );

    // Un choix range et rend la puce, sans toucher au texte ni à sa version.
    alice
        .post(&format!("/notes/{id}"), &[("title", ""), ("body_md", "Un")])
        .await;
    let puce = alice
        .post(
            &format!("/notes/{id}/folder"),
            &[
                ("space_id", &ecole.to_string()),
                ("folder_id", &dossier.to_string()),
            ],
        )
        .await;
    assert_eq!(puce.status, StatusCode::OK);
    assert!(puce.body.contains("École / Réseaux"));
    assert!(!puce.body.contains("Où ranger"));
    let suite = alice
        .post(
            &format!("/notes/{id}"),
            &[("title", ""), ("body_md", "Un deux"), ("revision", "1")],
        )
        .await;
    assert_eq!(suite.status, StatusCode::OK, "la version n'a pas bougé");
    let place: (i64, Option<i64>) =
        sqlx::query_as("SELECT space_id, folder_id FROM notes WHERE id = ?")
            .bind(id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(place, (ecole, Some(dossier)));

    // L'espace d'un autre compte : 404.
    let bob = app.space_id(BOB, "perso").await.to_string();
    let refus = alice
        .post(&format!("/notes/{id}/folder"), &[("space_id", &bob)])
        .await;
    assert_eq!(refus.status, StatusCode::NOT_FOUND);
}

/// Sans titre, la première ligne nomme la note partout, et rien ne l'écrit.
#[tokio::test]
async fn le_titre_automatique_est_le_meme_partout() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (id, _) = neuve(&mut alice, "/notes").await;
    let url = format!("/notes/{id}");
    alice
        .post(
            &url,
            &[
                ("title", ""),
                ("body_md", "- [ ] Lait & **œufs**\n- [ ] Pain"),
            ],
        )
        .await;

    const NOM: &str = "Lait &#38; œufs";
    for page in [
        "/files",
        "/files?tri=nom",
        "/files?type=notes",
        &url,
        "/widgets/notes",
    ] {
        let corps = alice.get(page).await.body;
        let corps = corps.replace("&amp;", "&#38;");
        assert!(corps.contains(NOM), "{page}");
        assert!(!corps.contains("Sans titre"), "{page}");
    }
    for page in ["/cmd/suggest?q=", "/cmd/suggest?q=pain"] {
        let corps = alice.get_fragment(page).await.body;
        assert!(corps.contains("\"v\":\"Lait & œufs\""), "{page} : {corps}");
    }
    // La première ligne ne se répète pas sous le nom qu'elle donne.
    let liste = alice.get("/files").await.body;
    assert!(liste.contains(r#"class="file-x">Pain<"#));

    let trouvee = alice.get("/files?q=lait").await.body;
    assert!(trouvee.contains("<mark>Lait</mark>"));

    // L'API et la base gardent le titre vide.
    let api = app
        .api(
            Method::GET,
            &format!("/api/v1/notes/{id}"),
            None,
            Some(API_TOKEN),
        )
        .await;
    assert_eq!(api.1["title"], "");
    assert_eq!(app.note_text(id).await.0, "");

    // Dans la corbeille aussi.
    alice.post(&format!("{url}/delete"), &[]).await;
    let corbeille = alice.get("/files?dossier=corbeille").await;
    let corbeille = if corbeille.status == StatusCode::OK {
        corbeille
    } else {
        alice.follow(corbeille).await
    };
    assert!(corbeille.body.replace("&amp;", "&#38;").contains(NOM));

    // Sans texte non plus : sa date de création.
    let (vide, _) = neuve(&mut alice, "/e/ecole/notes").await;
    sqlx::query("UPDATE notes SET created_at = 1798160400 WHERE id = ?")
        .bind(vide)
        .execute(&app.state.db)
        .await
        .unwrap();
    let liste = alice.get("/e/ecole/files?dossier=espace").await.body;
    assert!(liste.contains("Note du 25 déc."), "{liste}");
}

/// Le retour de l'éditeur ramène à la page d'où la note est partie.
#[tokio::test]
async fn la_note_garde_la_page_quittee() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let creee = alice
        .post("/notes?depuis=%2Fe%2Fperso%2Ffiles%3Ftri%3Dnom", &[])
        .await;
    let page = alice.get(creee.location()).await.body;
    assert!(page.contains("href=\"/e/perso/files?tri=nom\" data-retour"));
    // Une adresse d'ailleurs est ignorée.
    let creee = alice
        .post("/notes?depuis=https%3A%2F%2Fexemple.org", &[])
        .await;
    assert!(!creee.location().contains("exemple.org"));
}
