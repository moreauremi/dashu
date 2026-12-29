//! Réunir une classe (SPEC, « Espaces partagés », « Réunir une classe ») : un
//! vrai nom avant la première invitation, à qui est l'espace, et la liste.

use crate::common::{ALICE, API_TOKEN, BOB, Client, TestApp, TestResponse, between};
use crate::organisations::{A1, A2, A3, B1, deux_ecoles};
use axum::http::{Method, StatusCode};
use dashu::noms::{INVITATION_PAR_NOM, RECHERCHES_EPUISEES, RECHERCHES_PAR_HEURE};
use serde_json::json;

const NOM: (&str, &str) = ("nom", "BTS SIO 2");

async fn inviter(client: &mut Client, espace: i64, form: &[(&str, &str)]) -> TestResponse {
    client
        .post(&format!("/settings/spaces/{espace}/invitations"), form)
        .await
}

async fn invitations(app: &TestApp) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM space_invitations")
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn nom_de(app: &TestApp, espace: i64) -> String {
    sqlx::query_scalar("SELECT name FROM spaces WHERE id = ?")
        .bind(espace)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Ce qui reste dans le champ de la page rendue.
fn champ(page: &str) -> &str {
    let apres = between(page, r#"<textarea name="membre""#, "</textarea>").expect("champ");
    apres.rsplit_once("innerHTML\">").expect("contenu").1
}

fn html(texte: &str) -> String {
    texte.replace('\'', "&#39;")
}

#[tokio::test]
async fn un_vrai_nom_avant_la_premiere_invitation() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let membres = format!("/settings/spaces/{ecole}/members");
    let page = alice.get(&membres).await.body;
    assert!(page.contains(r#"name="nom""#));
    // Ce que chaque membre pourra faire se lit avant le bouton, une seule fois.
    let phrase = "chaque membre peut modifier ou partager le contenu des autres";
    assert_eq!(page.matches(phrase).count(), 1);
    assert!(page.find(phrase) < page.find(">Inviter</button>"));

    // Sans nom, avec un nom d'office, trop long ou déjà pris : rien n'est créé,
    // et ce qui était tapé reste.
    for nom in [
        "",
        "école",
        " Entreprise ",
        "Perso",
        "Un nom beaucoup trop long pour un espace",
    ] {
        let r = inviter(&mut alice, ecole, &[("membre", BOB), ("nom", nom)]).await;
        assert_eq!(r.status, StatusCode::OK, "{nom}");
        assert_eq!(r.header("hx-push-url"), membres);
        assert_eq!(champ(&r.body), BOB);
        assert!(r.body.contains(r#"id="invite-bilan""#), "{nom}");
    }
    let r = inviter(&mut alice, ecole, &[("membre", BOB)]).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        (invitations(&app).await, nom_de(&app, ecole).await.as_str()),
        (0, "École")
    );

    let r = inviter(&mut alice, ecole, &[("membre", BOB), NOM]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(
        (invitations(&app).await, nom_de(&app, ecole).await.as_str()),
        (1, "BTS SIO 2")
    );
    // Le nom n'est plus demandé, et un nom envoyé quand même ne change rien.
    assert!(!alice.get(&membres).await.body.contains(r#"name="nom""#));
    inviter(&mut alice, ecole, &[("membre", BOB), ("nom", "Autre")]).await;
    assert_eq!(nom_de(&app, ecole).await, "BTS SIO 2");

    // Déjà partagé sous le nom « Entreprise » : on ne demande rien.
    app.share_space(ALICE, "entreprise", BOB).await;
    let entreprise = app.space_id(ALICE, "entreprise").await;
    let r = inviter(&mut alice, entreprise, &[("membre", BOB)]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
}

/// L'app iPhone installée et les scripts n'envoient pas de nom.
#[tokio::test]
async fn l_api_invite_sans_demander_de_nom() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    let r = app
        .api(
            Method::POST,
            "/api/v1/spaces/ecole/invitations",
            Some(json!({ "email": BOB })),
            Some(API_TOKEN),
        )
        .await;
    assert_eq!(r.0, StatusCode::CREATED, "{:?}", r.1);
    let ecole = app.space_id(ALICE, "ecole").await;
    assert_eq!(nom_de(&app, ecole).await, "École");
}

#[tokio::test]
async fn un_espace_rejoint_montre_son_proprietaire_jamais_son_adresse() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    app.share_space(ALICE, "ecole", BOB).await;
    let nommer = async |nom: Option<&str>, prenom: &str| {
        sqlx::query(
            "UPDATE users SET username = ?, first_name = ?, last_name = '' WHERE email = ?",
        )
        .bind(nom)
        .bind(prenom)
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    };

    for (nom, prenom, attendu) in [
        (Some("prof.garnier"), "Hélène", "École · @prof.garnier"),
        (None, "Hélène", "École · Hélène"),
        // Ni nom d'utilisateur, ni prénom : le nom seul, pas l'adresse.
        (None, "", "École"),
    ] {
        nommer(nom, prenom).await;
        let accueil = bob.get("/e/ecole-2/").await.body;
        let ile = between(&accueil, r#"class="island""#, "data-picker").unwrap();
        assert!(ile.contains(&format!(r#"<span class="isl-label">{attendu}</span>"#)));
        assert!(accueil.contains(&format!(r#"<span class="ios-n">{attendu}</span>"#)));
        let fichiers = bob.get("/e/perso/files?dossier=racine").await.body;
        assert!(fichiers.contains(&format!("{attendu}\n    </label>")));
        assert!(fichiers.contains(&format!(">{attendu}</option>")));
        // L'île (deux fois), la feuille, la tuile, les deux « Envoyer dans ».
        assert!(fichiers.matches(attendu).count() >= 6, "{attendu}");
        assert!(!accueil.contains(ALICE) && !fichiers.contains(ALICE));
        // Les siens gardent leur nom seul.
        assert!(ile.contains(r#"<span class="isl-label">École</span>"#));
    }
}

#[tokio::test]
async fn une_liste_melangee() {
    let eleves = ["lina@example.test", "malo@example.test", "zoe@example.test"];
    let app = TestApp::with_emails(&eleves).await;
    for eleve in eleves {
        app.add_user(eleve).await;
    }
    sqlx::query("UPDATE users SET username = 'zoe.b' WHERE email = ?")
        .bind(eleves[2])
        .execute(&app.state.db)
        .await
        .unwrap();
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    app.share_space(ALICE, "ecole", BOB).await;

    // Deux adresses invitées, dont une « Nom <adresse> » et un doublon ; un
    // @nom connu et un inconnu ; un membre ; une inconnue ; un mot seul.
    let liste = format!(
        "Lina Test <{}>; {}\nLINA@example.test, @zoe.b @personne.ici\r\n{BOB}\ninconnue@example.test\nDupont",
        eleves[0], eleves[1]
    );
    let r = inviter(&mut alice, ecole, &[("membre", &liste)]).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(invitations(&app).await, 3);
    let page = &r.body;
    assert!(page.contains("2 invitations envoyées."), "{page}");
    // Les @noms ensemble : rien ne dit lequel existe.
    assert!(page.contains("2 demandes prises en compte"), "{page}");
    assert!(page.contains("1 personne déjà membre ou invitée."));
    assert!(page.contains("2 lignes à corriger."));
    assert_eq!(champ(page), "inconnue@example.test\ndupont");

    // Tout repasse sans erreur : retour à la page ouverte, rien en double.
    let liste = format!("{} {}", eleves[0], eleves[1]);
    let r = inviter(
        &mut alice,
        ecole,
        &[("membre", &liste), ("page", "/e/ecole/")],
    )
    .await;
    assert_eq!(
        (r.status, r.location()),
        (StatusCode::SEE_OTHER, "/e/ecole/")
    );
    assert!(
        alice
            .follow(r)
            .await
            .body
            .contains("2 personnes déjà membres ou invitées.")
    );
    assert_eq!(invitations(&app).await, 3);

    // Le @nom choisi dans la recherche part seul, avec sa réponse habituelle.
    let r = inviter(
        &mut alice,
        ecole,
        &[("membre", "zoe"), ("choisi", "@zoe.b")],
    )
    .await;
    assert!(alice.follow(r).await.body.contains(INVITATION_PAR_NOM));
}

#[tokio::test]
async fn soixante_personnes_au_plus_et_chacune_compte() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let liste = |n: usize| {
        (0..n)
            .map(|i| format!("p{i}@example.test"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let comptees = async || -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM recherches_tentees")
            .fetch_one(&app.state.db)
            .await
            .unwrap()
    };

    // 61 lignes : refusées en bloc, le nom n'est pas changé non plus.
    let r = inviter(&mut alice, ecole, &[("membre", &liste(61)), NOM]).await;
    assert!(r.body.contains("60 personnes au plus à la fois"));
    assert_eq!(champ(&r.body), liste(61));
    assert_eq!(comptees().await, 0);
    assert_eq!(nom_de(&app, ecole).await, "École");

    // 60 : chacune est comptée ; la liste suivante attend, gardée entière.
    let r = inviter(&mut alice, ecole, &[("membre", &liste(60)), NOM]).await;
    assert!(r.body.contains("60 lignes à corriger."));
    assert_eq!(comptees().await, RECHERCHES_PAR_HEURE);
    let suite = format!("{BOB}\np1@example.test");
    let r = inviter(&mut alice, ecole, &[("membre", &suite)]).await;
    assert!(r.body.contains(RECHERCHES_EPUISEES));
    assert!(!r.body.contains("à corriger"));
    assert_eq!(champ(&r.body), suite);
    assert_eq!(invitations(&app).await, 0);
}

/// Paiement ouvert, un compte en essai n'invite pas sur Survol : on ne lui
/// conseille pas de le faire, et on ne lui propose pas de coupon.
#[tokio::test]
async fn un_compte_invite_est_envoye_vers_le_support() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    sqlx::query("UPDATE users SET essai_jusqu_au = 1 WHERE email = ?")
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    let app = app.avec_paiement().await;
    alice.suivre(&app);
    let r = inviter(&mut alice, ecole, &[("membre", "p1@example.test"), NOM]).await;
    let seule = alice.follow(r).await.body;
    let deux = [("membre", "p1@example.test\np2@example.test"), NOM];
    let liste = inviter(&mut alice, ecole, &deux).await.body;
    for page in [seule, liste] {
        assert!(page.contains("demander une invitation à support@survol.dev"));
        assert!(!page.contains("Réglages › Inviter sur Survol"), "{page}");
        assert!(!page.contains("Offrir un coupon"), "{page}");
    }
}

#[tokio::test]
async fn une_adresse_seule_compte_aussi_comme_une_recherche() {
    let app = TestApp::new().await;
    app.logged_in(BOB).await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let comptees = async || -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM recherches_tentees")
            .fetch_one(&app.state.db)
            .await
            .unwrap()
    };
    // Une adresse inconnue, puis une connue : une place chacune, mêmes réponses qu'avant.
    let page = inviter(&mut alice, ecole, &[("membre", "p1@example.test"), NOM])
        .await
        .body;
    assert!(page.contains("Aucun compte ne porte l&#39;adresse p1@example.test"));
    // Elle dit quoi faire.
    assert!(page.contains("Inviter sur Survol") && page.contains("support@survol.dev"));
    assert_eq!(comptees().await, 1);
    // La liste ne compte pas deux fois la même personne.
    inviter(
        &mut alice,
        ecole,
        &[("membre", "p1@example.test\np2@example.test")],
    )
    .await;
    assert_eq!(comptees().await, 3);
    // Plafond atteint : le refus est le même pour une adresse connue ou non.
    for _ in comptees().await..RECHERCHES_PAR_HEURE {
        assert!(
            dashu::noms::recherche_permise(&app.state.db, app.user_id(ALICE).await)
                .await
                .unwrap()
        );
    }
    for qui in [BOB, "p1@example.test"] {
        let r = inviter(&mut alice, ecole, &[("membre", qui)]).await;
        let page = alice.follow(r).await.body;
        assert!(page.contains(RECHERCHES_EPUISEES), "{qui}");
        let (statut, corps) = app
            .api(
                Method::POST,
                "/api/v1/spaces/ecole/invitations",
                Some(json!({ "email": qui })),
                Some(API_TOKEN),
            )
            .await;
        assert_eq!(statut, StatusCode::BAD_REQUEST);
        assert!(corps.to_string().contains(RECHERCHES_EPUISEES), "{corps}");
    }
    assert_eq!(invitations(&app).await, 0);
    // Une heure plus tard, l'invitation part.
    sqlx::query("UPDATE recherches_tentees SET at = at - 3601")
        .execute(&app.state.db)
        .await
        .unwrap();
    let r = inviter(&mut alice, ecole, &[("membre", BOB)]).await;
    let page = alice.follow(r).await.body;
    assert!(page.contains(&format!("Invitation envoyée à {BOB}")));
    assert_eq!(invitations(&app).await, 1);
}

#[tokio::test]
async fn dans_une_ecole_la_liste_ne_dit_pas_qui_a_un_compte() {
    let (app, _, _) = deux_ecoles().await;
    for email in [A2, A3, B1] {
        app.logged_in(email).await;
    }
    let mut a1 = app.logged_in(A1).await;
    let ecole = app.space_id(A1, "ecole").await;

    // Deux comptes de l'école, un d'une autre, un inconnu : une seule réponse.
    let connus = format!("{A2} {A3}");
    let mut pages = Vec::new();
    for liste in [connus, format!("{B1} personne@ecole-a.test")] {
        let r = inviter(&mut a1, ecole, &[("membre", &liste), NOM]).await;
        assert_eq!(r.status, StatusCode::SEE_OTHER);
        let page = a1.follow(r).await.body;
        pages.push(
            between(&page, "2 demandes prises en compte", "<")
                .expect("bilan neutre")
                .to_string(),
        );
        assert!(!page.contains(B1) && !page.contains("personne@ecole-a.test"));
    }
    assert_eq!(pages[0], pages[1]);
    assert_eq!(invitations(&app).await, 2);

    // Soixante par jour : quatre sont comptées, cinquante posées dans la base ;
    // six passent, deux restent.
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 50)
         INSERT INTO invitations_tentees (user_id, at) SELECT ?, unixepoch() FROM n",
    )
    .bind(app.user_id(A1).await)
    .execute(&app.state.db)
    .await
    .unwrap();
    let liste: Vec<String> = (0..8).map(|i| format!("x{i}@ecole-a.test")).collect();
    let r = inviter(&mut a1, ecole, &[("membre", &liste.join(";"))]).await;
    assert!(r.body.contains("6 demandes prises en compte"));
    assert!(
        r.body
            .contains(&html(dashu::organisations::INVITATIONS_EPUISEES))
    );
    assert!(r.body.contains("Pas encore invitées : 2 personnes"));
    assert_eq!(champ(&r.body), "x6@ecole-a.test\nx7@ecole-a.test");
}

#[tokio::test]
async fn une_liste_garde_les_blocages_et_les_droits() {
    let app = TestApp::with_emails(&["lina@example.test"]).await;
    app.add_user("lina@example.test").await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    sqlx::query("INSERT INTO blocages (user_id, bloque_id, created_at) VALUES (?, ?, 0)")
        .bind(app.user_id(BOB).await)
        .bind(app.user_id(ALICE).await)
        .execute(&app.state.db)
        .await
        .unwrap();

    // Bloquée : la même réponse qu'une adresse inconnue.
    let liste = format!("lina@example.test\n{BOB}\ninconnue@example.test");
    let r = inviter(&mut alice, ecole, &[("membre", &liste), NOM]).await;
    assert_eq!(invitations(&app).await, 1);
    assert_eq!(champ(&r.body), format!("{BOB}\ninconnue@example.test"));
    let raison = |qui: &str| between(&r.body, &format!("<li>{qui}"), "</li>").unwrap();
    assert_eq!(raison(BOB), raison("inconnue@example.test"));

    // Un membre n'invite pas ; un inconnu ne voit pas l'espace.
    let mut lina = app.logged_in("lina@example.test").await;
    app.share_space(ALICE, "ecole", "lina@example.test").await;
    let r = inviter(&mut lina, ecole, &[("membre", &liste), ("nom", "Pris")]).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = inviter(&mut bob, ecole, &[("membre", &liste), ("nom", "Pris")]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(nom_de(&app, ecole).await, "BTS SIO 2");
    // Perso ne se partage pas, même par liste.
    let perso = app.space_id(ALICE, "perso").await;
    let r = inviter(&mut alice, perso, &[("membre", &liste)]).await;
    assert!(alice.follow(r).await.body.contains("reste privé"));
    assert_eq!(invitations(&app).await, 1);
}
