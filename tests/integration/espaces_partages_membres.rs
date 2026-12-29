//! Espaces partagés : invitations, membres, départ (SPEC, « Espaces
//! partagés »). Les droits du propriétaire sont vérifiés par le serveur.

use crate::common::{ALICE, API_TOKEN, BOB, Client, TestApp};
use axum::http::{Method, StatusCode};

/// Nombre de lignes renvoyées par une requête SQL à un seul entier.
async fn scalar(app: &TestApp, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Alice invite Bob dans son espace `slug` ; renvoie la page Membres suivie.
async fn invite(app: &TestApp, alice: &mut Client, slug: &str, email: &str) -> String {
    let space = app.space_id(ALICE, slug).await;
    let response = alice
        .post(
            &format!("/settings/spaces/{space}/invitations"),
            &[("email", email), ("nom", "BTS SIO 2")],
        )
        .await;
    // Une adresse sans compte rend la page tout de suite, avec le coupon à offrir.
    if response.status == StatusCode::OK {
        assert!(response.body.contains("Offrir un coupon"));
        return response.body;
    }
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    assert_eq!(
        response.location(),
        format!("/settings/spaces/{space}/members")
    );
    alice.follow(response).await.body
}

async fn invitations(app: &TestApp) -> i64 {
    scalar(app, "SELECT count(*) FROM space_invitations").await
}

async fn invitation_of(app: &TestApp, email: &str) -> i64 {
    let user = app.user_id(email).await;
    sqlx::query_scalar("SELECT id FROM space_invitations WHERE user_id = ?")
        .bind(user)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn inviter_puis_accepter() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    // Bob a déjà un « ecole » : l'espace partagé prendra une adresse suffixée.
    let page = invite(&app, &mut alice, "ecole", BOB).await;
    assert!(page.contains("Invitation envoyée"));
    assert!(page.contains("Invitations en attente"));

    let settings = bob.get("/settings/espaces").await;
    assert!(settings.body.contains("Invitations"));
    assert!(settings.body.contains("Accepter"));
    assert!(settings.body.contains("Refuser"));

    let inv = invitation_of(&app, BOB).await;
    let accepted = bob
        .post(&format!("/settings/invitations/{inv}/accept"), &[])
        .await;
    assert_eq!(accepted.status, StatusCode::SEE_OTHER);
    assert_eq!(invitations(&app).await, 0);

    // Son slug est suffixé et il arrive en dernier dans son île.
    let (slug, position): (String, i64) =
        sqlx::query_as("SELECT slug, position FROM space_members WHERE user_id = ?")
            .bind(app.user_id(BOB).await)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(slug, "ecole-2");
    assert_eq!(position, 3);
    assert_eq!(bob.get("/e/ecole-2/").await.status, StatusCode::OK);

    let settings = bob.get("/settings/espaces").await;
    assert!(settings.body.contains("Partagé par"));
    assert!(!settings.body.contains("invité par"));
    // Alice voit qu'elle partage avec une personne.
    let settings = alice.get("/settings/espaces").await;
    assert!(settings.body.contains("Partagé avec 1 personne"));
    assert!(!settings.body.contains("1 personnes"));
}

#[tokio::test]
async fn refus_d_invitation_sans_rien_creer() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    // Un compte qui existe mais n'est plus dans la liste autorisée.
    app.add_user("dave@example.test").await;

    let cases = [
        ("carol@example.test", "Aucun compte"),
        ("dave@example.test", "Aucun compte"),
        ("", "Saisis"),
        (ALICE, "déjà le propriétaire"),
    ];
    for (email, message) in cases {
        let page = invite(&app, &mut alice, "ecole", email).await;
        assert!(page.contains(message), "{email} : {page}");
    }
    assert_eq!(invitations(&app).await, 0);

    // Perso reste privé.
    let perso = app.space_id(ALICE, "perso").await;
    let response = alice
        .post(
            &format!("/settings/spaces/{perso}/invitations"),
            &[("email", BOB), ("nom", "BTS SIO 2")],
        )
        .await;
    let page = alice.follow(response).await;
    assert!(page.body.contains("reste privé"));
    assert_eq!(invitations(&app).await, 0);

    // Doublon.
    invite(&app, &mut alice, "ecole", BOB).await;
    let page = invite(&app, &mut alice, "ecole", BOB).await;
    assert!(page.contains("déjà une invitation"));
    assert_eq!(invitations(&app).await, 1);

    // Déjà membre.
    app.share_space(ALICE, "entreprise", BOB).await;
    let page = invite(&app, &mut alice, "entreprise", BOB).await;
    assert!(page.contains("déjà membre"));
    assert_eq!(invitations(&app).await, 1);

    // Espace archivé.
    sqlx::query("UPDATE spaces SET archived_at = 1 WHERE id = ?")
        .bind(app.space_id(ALICE, "ecole").await)
        .execute(&app.state.db)
        .await
        .unwrap();
    sqlx::query("DELETE FROM space_invitations")
        .execute(&app.state.db)
        .await
        .unwrap();
    let page = invite(&app, &mut alice, "ecole", BOB).await;
    assert!(page.contains("archivé"));
    assert_eq!(invitations(&app).await, 0);
}

#[tokio::test]
async fn refuser_et_annuler_une_invitation() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    invite(&app, &mut alice, "ecole", BOB).await;
    let inv = invitation_of(&app, BOB).await;

    let declined = bob
        .post(&format!("/settings/invitations/{inv}/decline"), &[])
        .await;
    assert_eq!(declined.status, StatusCode::SEE_OTHER);
    assert_eq!(invitations(&app).await, 0);
    assert_eq!(scalar(&app, "SELECT count(*) FROM space_members").await, 0);
    // Refuser deux fois : plus rien à refuser.
    let again = bob
        .post(&format!("/settings/invitations/{inv}/decline"), &[])
        .await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);

    // Le propriétaire réinvite, puis annule.
    invite(&app, &mut alice, "ecole", BOB).await;
    let inv = invitation_of(&app, BOB).await;
    let space = app.space_id(ALICE, "ecole").await;
    let cancelled = alice
        .post(
            &format!("/settings/spaces/{space}/invitations/{inv}/cancel"),
            &[],
        )
        .await;
    assert_eq!(cancelled.status, StatusCode::SEE_OTHER);
    assert_eq!(invitations(&app).await, 0);
}

#[tokio::test]
async fn invitation_d_un_autre_compte() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    invite(&app, &mut alice, "ecole", BOB).await;
    let inv = invitation_of(&app, BOB).await;

    // Alice n'est pas l'invitée : ni accepter, ni refuser.
    let accepted = alice
        .post(&format!("/settings/invitations/{inv}/accept"), &[])
        .await;
    assert_eq!(accepted.status, StatusCode::NOT_FOUND);
    let declined = alice
        .post(&format!("/settings/invitations/{inv}/decline"), &[])
        .await;
    assert_eq!(declined.status, StatusCode::NOT_FOUND);
    assert_eq!(invitations(&app).await, 1);
    assert_eq!(scalar(&app, "SELECT count(*) FROM space_members").await, 0);
}

#[tokio::test]
async fn limite_de_huit_espaces() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    for name in ["Un", "Deux", "Trois", "Quatre", "Cinq"] {
        bob.post(
            "/settings/spaces",
            &[("name", name), ("color", "blue"), ("icon", "home")],
        )
        .await;
    }
    assert_eq!(
        scalar(
            &app,
            &format!(
                "SELECT count(*) FROM spaces WHERE user_id = {}",
                app.user_id(BOB).await
            )
        )
        .await,
        8
    );
    invite(&app, &mut alice, "ecole", BOB).await;
    let inv = invitation_of(&app, BOB).await;
    let response = bob
        .post(&format!("/settings/invitations/{inv}/accept"), &[])
        .await;
    let page = bob.follow(response).await;
    assert!(page.body.contains("8 espaces au plus"));
    assert_eq!(scalar(&app, "SELECT count(*) FROM space_members").await, 0);
    assert_eq!(invitations(&app).await, 1);
}

#[tokio::test]
async fn un_membre_ne_gere_pas_l_espace() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    app.logged_in(BOB).await;
    let slug = app.share_space(ALICE, "ecole", BOB).await;
    let space = app.space_id(ALICE, "ecole").await;
    let mut bob = app.logged_in(BOB).await;

    let form = [("name", "Pirate"), ("color", "blue"), ("icon", "home")];
    let update = bob.post(&format!("/settings/spaces/{space}"), &form).await;
    assert_eq!(update.status, StatusCode::FORBIDDEN);
    let archive = bob
        .post(&format!("/settings/spaces/{space}/archive"), &[])
        .await;
    assert_eq!(archive.status, StatusCode::FORBIDDEN);
    sqlx::query("UPDATE spaces SET archived_at = 1 WHERE id = ?")
        .bind(space)
        .execute(&app.state.db)
        .await
        .unwrap();
    for action in ["restore"] {
        let response = bob
            .post(&format!("/settings/spaces/{space}/{action}"), &[])
            .await;
        assert_eq!(response.status, StatusCode::FORBIDDEN, "{action}");
    }
    let page = bob.get(&format!("/settings/spaces/{space}/delete")).await;
    assert_eq!(page.status, StatusCode::FORBIDDEN);
    let delete = bob
        .post(
            &format!("/settings/spaces/{space}/delete"),
            &[("content", "delete")],
        )
        .await;
    assert_eq!(delete.status, StatusCode::FORBIDDEN);
    let invite = bob
        .post(
            &format!("/settings/spaces/{space}/invitations"),
            &[("email", ALICE), ("nom", "BTS SIO 2")],
        )
        .await;
    assert_eq!(invite.status, StatusCode::FORBIDDEN);
    let alice_id = app.user_id(ALICE).await;
    let remove = bob
        .post(
            &format!("/settings/spaces/{space}/members/{alice_id}/remove"),
            &[],
        )
        .await;
    assert_eq!(remove.status, StatusCode::FORBIDDEN);

    let name: String = sqlx::query_scalar("SELECT name FROM spaces WHERE id = ?")
        .bind(space)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(name, "École");

    // Sa page Membres : lecture et « Quitter », sans formulaire d'invitation.
    let members = bob.get(&format!("/settings/spaces/{space}/members")).await;
    assert_eq!(members.status, StatusCode::OK);
    assert!(members.body.contains("Quitter le groupe"));
    assert!(!members.body.contains("/invitations\""));
    // Ce que chaque membre peut faire du contenu des autres est dit.
    assert!(
        members
            .body
            .contains("chaque membre peut modifier ou partager le contenu des autres")
    );
    // Le propriétaire, lui, ne « quitte » pas.
    let mut alice = app.logged_in(ALICE).await;
    let leave = alice
        .post(&format!("/settings/spaces/{space}/leave"), &[])
        .await;
    assert_eq!(leave.status, StatusCode::FORBIDDEN);
    // Perso n'a pas de page Membres, et un espace inconnu non plus.
    let perso = app.space_id(ALICE, "perso").await;
    let page = alice
        .get(&format!("/settings/spaces/{perso}/members"))
        .await;
    assert_eq!(page.status, StatusCode::NOT_FOUND);
    let inaccessible = bob.get(&format!("/settings/spaces/{perso}/members")).await;
    assert_eq!(inaccessible.status, StatusCode::NOT_FOUND);
    assert_eq!(bob.get(&format!("/e/{slug}/")).await.status, StatusCode::OK);
}

/// Prépare ce que le départ de Bob doit défaire : un agenda dans l'espace,
/// un lien de partage et un espace « moment ». Renvoie (espace, lien).
async fn prepare_departure(app: &TestApp) -> (i64, i64) {
    // Les espaces d'un compte naissent à sa première connexion.
    app.logged_in(ALICE).await;
    app.logged_in(BOB).await;
    app.share_space(ALICE, "ecole", BOB).await;
    let space = app.space_id(ALICE, "ecole").await;
    let bob = app.user_id(BOB).await;
    sqlx::query(
        "INSERT INTO calendar_sources (user_id, space_id, name, ical_url, created_at)
         VALUES (?, ?, 'Cours', 'https://example.test/x.ics', 0)",
    )
    .bind(bob)
    .bind(space)
    .execute(&app.state.db)
    .await
    .unwrap();
    let file = sqlx::query(
        "INSERT INTO files (user_id, space_id, name, mime, size, sha256, storage_key, created_at, updated_at)
         VALUES (?, ?, 'cours.txt', 'text/plain', 1, 'x', 'cle-depart', 0, 0)",
    )
    .bind(bob)
    .bind(space)
    .execute(&app.state.db)
    .await
    .unwrap()
    .last_insert_rowid();
    let link = sqlx::query(
        "INSERT INTO share_links (user_id, file_id, token_hash, expires_at, created_at)
         VALUES (?, ?, 'hash-depart', 4102444800, 0)",
    )
    .bind(bob)
    .bind(file)
    .execute(&app.state.db)
    .await
    .unwrap()
    .last_insert_rowid();
    sqlx::query("UPDATE users SET moment_space = ? WHERE id = ?")
        .bind(space)
        .bind(bob)
        .execute(&app.state.db)
        .await
        .unwrap();
    (space, link)
}

/// Bob n'a plus rien de l'espace, mais le contenu y est resté.
async fn assert_departed(app: &TestApp, space: i64, link: i64, bob: &mut Client) {
    assert_eq!(scalar(app, "SELECT count(*) FROM space_members").await, 0);
    assert_eq!(bob.get("/e/ecole-2/").await.status, StatusCode::NOT_FOUND);
    let perso = app.space_id(BOB, "perso").await;
    let calendar: i64 = sqlx::query_scalar("SELECT space_id FROM calendar_sources")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(calendar, perso, "agenda revenu dans Perso");
    let revoked: Option<i64> =
        sqlx::query_scalar("SELECT revoked_at FROM share_links WHERE id = ?")
            .bind(link)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert!(revoked.is_some(), "lien de partage révoqué");
    let moment: Option<i64> = sqlx::query_scalar("SELECT moment_space FROM users WHERE id = ?")
        .bind(app.user_id(BOB).await)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(moment, None);
    let files: i64 = sqlx::query_scalar("SELECT count(*) FROM files WHERE space_id = ?")
        .bind(space)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(files, 1, "ce que le membre a créé reste");
}

#[tokio::test]
async fn quitter_un_espace() {
    let app = TestApp::new().await;
    let (space, link) = prepare_departure(&app).await;
    let mut bob = app.logged_in(BOB).await;
    assert_eq!(bob.get("/e/ecole-2/").await.status, StatusCode::OK);

    let response = bob
        .post(&format!("/settings/spaces/{space}/leave"), &[])
        .await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    assert_departed(&app, space, link, &mut bob).await;
}

#[tokio::test]
async fn retirer_un_membre() {
    let app = TestApp::new().await;
    let (space, link) = prepare_departure(&app).await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let bob_id = app.user_id(BOB).await;

    let members = alice
        .get(&format!("/settings/spaces/{space}/members"))
        .await;
    assert!(members.body.contains(">Retirer du groupe<"));
    let response = alice
        .post(
            &format!("/settings/spaces/{space}/members/{bob_id}/remove"),
            &[],
        )
        .await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    assert_departed(&app, space, link, &mut bob).await;

    // Retirer quelqu'un qui n'est pas membre : rien à retirer.
    let again = alice
        .post(
            &format!("/settings/spaces/{space}/members/{bob_id}/remove"),
            &[],
        )
        .await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn supprimer_un_espace_partage_en_gardant_le_contenu() {
    let app = TestApp::new().await;
    let (space, link) = prepare_departure(&app).await;
    let mut alice = app.logged_in(ALICE).await;

    // La page de confirmation compte le contenu de Bob aussi.
    let page = alice.get(&format!("/settings/spaces/{space}/delete")).await;
    assert!(page.body.contains("1 fichier"));

    let entreprise = app.space_id(ALICE, "entreprise").await;
    let target = entreprise.to_string();
    let response = alice
        .post(
            &format!("/settings/spaces/{space}/delete"),
            &[("content", "move"), ("target", &target)],
        )
        .await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    assert_eq!(scalar(&app, "SELECT count(*) FROM space_members").await, 0);
    let moved: i64 = sqlx::query_scalar("SELECT count(*) FROM files WHERE space_id = ?")
        .bind(entreprise)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(moved, 1, "le fichier de Bob suit");
    let revoked: Option<i64> =
        sqlx::query_scalar("SELECT revoked_at FROM share_links WHERE id = ?")
            .bind(link)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert!(revoked.is_some());
    let perso = app.space_id(BOB, "perso").await;
    let calendar: i64 = sqlx::query_scalar("SELECT space_id FROM calendar_sources")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(calendar, perso);
    let mut bob = app.logged_in(BOB).await;
    assert_eq!(bob.get("/e/ecole-2/").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn supprimer_un_espace_partage_avec_son_contenu() {
    let app = TestApp::new().await;
    let (space, _) = prepare_departure(&app).await;
    let mut alice = app.logged_in(ALICE).await;
    let response = alice
        .post(
            &format!("/settings/spaces/{space}/delete"),
            &[("content", "delete")],
        )
        .await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    // L'espace et ses fichiers sont dans la corbeille : visibles nulle part.
    assert_eq!(
        scalar(
            &app,
            "SELECT count(*) FROM files WHERE space_id IN (SELECT space_id FROM space_access)"
        )
        .await,
        0
    );
    assert_eq!(scalar(&app, "SELECT count(*) FROM space_members").await, 0);
    // L'agenda de Bob a quitté l'espace avant sa suppression.
    assert_eq!(
        scalar(&app, "SELECT count(*) FROM calendar_sources").await,
        1
    );
    let mut bob = app.logged_in(BOB).await;
    assert_eq!(bob.get("/e/ecole-2/").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn le_transfert_n_accepte_que_les_espaces_du_proprietaire() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    app.logged_in(BOB).await;
    // Alice partage « ecole » ; Bob partage « entreprise » avec Alice.
    app.share_space(ALICE, "ecole", BOB).await;
    app.share_space(BOB, "entreprise", ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let bob_entreprise = app.space_id(BOB, "entreprise").await;
    let mut alice = app.logged_in(ALICE).await;

    let page = alice.get(&format!("/settings/spaces/{ecole}/delete")).await;
    assert!(!page.body.contains(&format!("value=\"{bob_entreprise}\"")));
    let target = bob_entreprise.to_string();
    let response = alice
        .post(
            &format!("/settings/spaces/{ecole}/delete"),
            &[("content", "move"), ("target", &target)],
        )
        .await;
    assert_eq!(response.status, StatusCode::BAD_REQUEST);
    // Rien n'a bougé : Bob est toujours membre.
    assert_eq!(
        scalar(
            &app,
            &format!("SELECT count(*) FROM space_members WHERE space_id = {ecole}")
        )
        .await,
        1
    );
}

/// Tant que la personne invitée n'a pas accepté, le propriétaire ne voit que son
/// `@nom`, sur la page comme par l'API.
#[tokio::test]
async fn une_invitation_en_attente_ne_montre_que_le_nom_d_utilisateur() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    sqlx::query(
        "UPDATE users SET first_name = 'Prénomcaché', last_name = 'Nomcaché', username = 'bob.test'
          WHERE email = ?",
    )
    .bind(BOB)
    .execute(&app.state.db)
    .await
    .unwrap();
    let space = app.space_id(ALICE, "ecole").await;
    let url = format!("/settings/spaces/{space}/members");
    alice
        .post(
            &format!("/settings/spaces/{space}/invitations"),
            &[("membre", "@bob.test"), ("nom", "BTS SIO 2")],
        )
        .await;
    let vues = async |alice: &mut Client| {
        let page = alice.get(&url).await.body;
        let (_, api) = app
            .api(
                Method::GET,
                "/api/v1/spaces/ecole/members",
                None,
                Some(API_TOKEN),
            )
            .await;
        [page, api.to_string()]
    };
    for vue in vues(&mut alice).await {
        assert!(vue.contains("@bob.test"), "{vue}");
        assert!(!vue.contains("caché"), "{vue}");
    }
    let inv = invitation_of(&app, BOB).await;
    bob.post(&format!("/settings/invitations/{inv}/accept"), &[])
        .await;
    for vue in vues(&mut alice).await {
        assert!(vue.contains("Prénomcaché Nomcaché"), "{vue}");
    }
}

/// « Inviter » et « Nouvel espace » là où l'on change d'espace : l'île, la
/// feuille du téléphone et l'Accueil. Rien pour inviter dans Perso.
#[tokio::test]
async fn inviter_et_creer_depuis_l_espace_ouvert() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let membres = format!(r#"hx-get="/settings/spaces/{ecole}/members""#);

    let page = alice.get("/e/perso/").await.body;
    assert!(page.contains(r#"action="/settings/spaces?next=/""#));
    assert!(page.contains(r#"popovertarget="nouvel-espace""#));
    assert!(!page.contains("/members\"") && !page.contains("Espace à toi seul"));

    let page = alice.get("/e/ecole/").await.body;
    assert!(page.contains("Espace à toi seul"));
    // L'île, la feuille du téléphone, l'Accueil (ordinateur et téléphone).
    assert_eq!(page.matches(&membres).count(), 4);
    assert_eq!(
        alice
            .get("/e/ecole/files?type=notes")
            .await
            .body
            .matches(&membres)
            .count(),
        2
    );

    // La fenêtre prend #membres ; l'invitation revient à la page ouverte.
    let fenetre = alice
        .get(&format!("/settings/spaces/{ecole}/members"))
        .await
        .body;
    assert!(fenetre.contains(r#"id="membres""#));
    let inviter = format!("/settings/spaces/{ecole}/invitations");
    for (page, retour) in [
        ("/notes?tag=droit", "/notes?tag=droit"),
        ("//mal.test", "/"),
    ] {
        let r = alice
            .post(
                &inviter,
                &[("membre", BOB), ("nom", "BTS SIO 2"), ("page", page)],
            )
            .await;
        assert_eq!(r.status, StatusCode::SEE_OTHER);
        assert_eq!(r.location(), retour);
    }
    assert_eq!(invitations(&app).await, 1);
    let page = alice.get("/e/ecole/").await.body;
    assert!(page.contains("1 invitation en attente"));

    // Bob accepte : chacun voit l'autre ; lui ne peut pas inviter.
    let inv = invitation_of(&app, BOB).await;
    let mut bob = app.logged_in(BOB).await;
    bob.post(&format!("/settings/invitations/{inv}/accept"), &[])
        .await;
    let page = alice.get("/e/ecole/").await.body;
    assert!(page.contains("<span>Avec ") && page.contains("Inviter dans"));
    let page = bob.get("/e/ecole-2/").await.body;
    assert!(page.contains("<span>Avec ") && page.contains("Membres de"));
    assert!(!page.contains("Inviter dans"));
}

/// Un fichier de plus dans l'espace, à `user`, de `size` octets.
async fn fichier(app: &TestApp, user: i64, space: i64, name: &str, size: i64) -> i64 {
    sqlx::query(
        "INSERT INTO files (user_id, space_id, name, mime, size, sha256, storage_key, created_at, updated_at)
         VALUES (?, ?, ?, 'text/plain', ?, 'x', ?, 0, 0)",
    )
    .bind(user)
    .bind(space)
    .bind(name)
    .bind(size)
    .bind(format!("cle-{name}"))
    .execute(&app.state.db)
    .await
    .unwrap()
    .last_insert_rowid()
}

#[tokio::test]
async fn confirmation_de_depart_dit_les_fichiers_du_membre() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    app.share_space(ALICE, "ecole", BOB).await;
    let space = app.space_id(ALICE, "ecole").await;
    let (alice_id, bob_id) = (app.user_id(ALICE).await, app.user_id(BOB).await);
    let page = format!("/settings/spaces/{space}/members");

    // Sans fichier à lui : la confirmation d'avant, rien de plus.
    fichier(&app, alice_id, space, "alice.txt", 5 << 20).await;
    let sans = bob.get(&page).await.body;
    assert!(sans.contains("ce que tu y as créé reste dans le groupe."));
    assert!(!sans.contains("dans ta place"));

    // Un fichier : singulier.
    fichier(&app, bob_id, space, "un.txt", 340 << 20).await;
    let un = bob.get(&page).await.body;
    assert!(
        un.contains("Ton fichier (340 Mo) reste dans le groupe, ne comptera plus dans ta place, et tu ne pourras plus l&#39;ouvrir ni le supprimer."),
        "{un}"
    );

    // Trois fichiers dont un dans la corbeille du groupe : tous comptés, pas
    // celui d'Alice.
    fichier(&app, bob_id, space, "deux.txt", 1 << 20).await;
    let trois = fichier(&app, bob_id, space, "trois.txt", 1 << 20).await;
    let r = bob.post(&format!("/files/{trois}/delete"), &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let avec = bob.get(&page).await.body;
    assert!(
        avec.contains("Tes 3 fichiers (342 Mo, dont 1 dans la corbeille du groupe) restent dans le groupe, ne compteront plus dans ta place, et tu ne pourras plus les ouvrir ni les supprimer."),
        "{avec}"
    );

    // Le propriétaire n'a pas de confirmation de départ ; celle du retrait dit
    // ce que les fichiers de Bob prendront dans sa place.
    let mut alice = app.logged_in(ALICE).await;
    let chez_alice = alice.get(&page).await.body;
    assert!(!chez_alice.contains("Quitter le groupe"));
    assert!(
        chez_alice
            .contains("reste dans le groupe. Ses 3 fichiers (342 Mo) compteront dans ta place."),
        "{chez_alice}"
    );

    // Après le départ : les fichiers restent et comptent chez Alice ; Bob ne
    // peut plus les supprimer.
    assert_eq!(places(&app).await, (5 << 20, 342 << 20));
    let r = bob
        .post(&format!("/settings/spaces/{space}/leave"), &[])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(places(&app).await, (347 << 20, 0));
    let un_id: i64 = scalar(&app, "SELECT id FROM files WHERE name = 'un.txt'").await;
    let r = bob.post(&format!("/files/{un_id}/delete"), &[]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

/// Ce qu'Alice et Bob occupent, d'après la jauge ; Réglages › Données doit
/// donner le même total.
async fn places(app: &TestApp) -> (i64, i64) {
    let mut out = Vec::new();
    for email in [ALICE, BOB] {
        let stockage = dashu::settings::donnees::storage(&app.state, app.user_id(email).await)
            .await
            .unwrap()
            .unwrap();
        let lignes: i64 = stockage.rows.iter().map(|r| r.size).sum();
        assert_eq!(lignes, stockage.usage.used, "{email}");
        out.push(stockage.usage.used);
    }
    (out[0], out[1])
}

/// Les fichiers d'un ancien membre comptent chez le créateur, corbeille
/// comprise : chaque fichier chez une personne exactement, à chaque étape.
/// Au-dessus de son plafond, le créateur lit tout, n'envoie plus rien, et
/// libère la place en effaçant ces fichiers.
#[tokio::test]
async fn les_fichiers_d_un_ancien_membre_comptent_chez_le_createur() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    app.share_space(ALICE, "ecole", BOB).await;
    let db = &app.state.db;
    let groupe = app.space_id(ALICE, "ecole").await;
    let (alice_id, bob_id) = (app.user_id(ALICE).await, app.user_id(BOB).await);
    sqlx::query("UPDATE users SET quota_bytes = 1000")
        .execute(db)
        .await
        .unwrap();
    fichier(
        &app,
        alice_id,
        app.space_id(ALICE, "perso").await,
        "a.txt",
        300,
    )
    .await;
    fichier(&app, bob_id, app.space_id(BOB, "perso").await, "b.txt", 50).await;
    let envoi = bob.start_upload_in("un.txt", 600, groupe).await;
    let envoye = bob.put_chunk(&envoi.body, 0, &[b'x'; 600], true).await;
    assert_eq!(envoye.status, StatusCode::CREATED, "{}", envoye.body);
    let un = scalar(&app, "SELECT id FROM files WHERE name = 'un.txt'").await;
    let jete = fichier(&app, bob_id, groupe, "jete.txt", 200).await;
    bob.post(&format!("/files/{jete}/delete"), &[]).await;
    assert_eq!(places(&app).await, (300, 850));

    // Groupe archivé : Bob en est toujours membre, rien ne change.
    for archive in [Some(1), None] {
        sqlx::query("UPDATE spaces SET archived_at = ? WHERE id = ?")
            .bind(archive)
            .bind(groupe)
            .execute(db)
            .await
            .unwrap();
        assert_eq!(places(&app).await, (300, 850));
    }

    // Départ, retour, puis retrait.
    bob.post(&format!("/settings/spaces/{groupe}/leave"), &[])
        .await;
    assert_eq!(places(&app).await, (1100, 50));
    app.share_space(ALICE, "ecole", BOB).await;
    assert_eq!(places(&app).await, (300, 850));
    alice
        .post(
            &format!("/settings/spaces/{groupe}/members/{bob_id}/remove"),
            &[],
        )
        .await;
    assert_eq!(places(&app).await, (1100, 50));

    // Bob a retrouvé sa place ; Alice, au-dessus de la sienne, lit encore le
    // fichier mais n'envoie plus rien.
    let envoi = bob.start_upload("b2.txt", 900).await;
    assert_eq!(envoi.status, StatusCode::CREATED, "{}", envoi.body);
    let lu = alice.get(&format!("/files/{un}/download")).await;
    assert_eq!((lu.status, lu.bytes.len()), (StatusCode::OK, 600));
    let refus = alice.start_upload("a2.txt", 1).await;
    assert_eq!(refus.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(refus.body.contains("Espace plein"), "{}", refus.body);

    // La corbeille compte jusqu'à l'effacement, qui libère la place.
    alice.post(&format!("/files/{un}/delete"), &[]).await;
    assert_eq!(places(&app).await, (1100, 50));
    for id in [un, jete] {
        let r = alice
            .post(&format!("/settings/trash/fichier/{id}/erase"), &[])
            .await;
        assert_eq!(r.status, StatusCode::SEE_OTHER);
    }
    assert_eq!(places(&app).await, (300, 50));
    let envoi = alice.start_upload("a2.txt", 700).await;
    assert_eq!(envoi.status, StatusCode::CREATED, "{}", envoi.body);
}

/// Groupe supprimé, ou son contenu versé dans un autre espace du créateur : les
/// membres n'y ont plus accès, leurs fichiers comptent chez lui.
#[tokio::test]
async fn groupe_supprime_les_fichiers_des_membres_comptent_chez_le_createur() {
    for verse in [false, true] {
        let app = TestApp::new().await;
        let mut alice = app.logged_in(ALICE).await;
        app.logged_in(BOB).await;
        app.share_space(ALICE, "ecole", BOB).await;
        let groupe = app.space_id(ALICE, "ecole").await;
        let perso = app.space_id(ALICE, "perso").await.to_string();
        let bob_id = app.user_id(BOB).await;
        fichier(&app, bob_id, groupe, "un.txt", 600).await;
        assert_eq!(places(&app).await, (0, 600));
        let choix: &[(&str, &str)] = if verse {
            &[("content", "move"), ("target", &perso)]
        } else {
            &[("content", "delete")]
        };
        alice
            .post(&format!("/settings/spaces/{groupe}/delete"), choix)
            .await;
        assert_eq!(scalar(&app, "SELECT count(*) FROM space_members").await, 0);
        assert_eq!(places(&app).await, (600, 0), "versé : {verse}");
    }
}

/// Tout est déjà dans la corbeille du groupe : la phrase le dit, et le membre
/// peut encore l'y effacer, même si c'est le propriétaire qui l'y a mis.
#[tokio::test]
async fn confirmation_de_depart_quand_tout_est_dans_la_corbeille() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    app.share_space(ALICE, "ecole", BOB).await;
    let space = app.space_id(ALICE, "ecole").await;
    let bob_id = app.user_id(BOB).await;
    let page = format!("/settings/spaces/{space}/members");
    let un = fichier(&app, bob_id, space, "un.txt", 1 << 20).await;
    let deux = fichier(&app, bob_id, space, "deux.txt", 1 << 20).await;
    alice.post(&format!("/files/{un}/delete"), &[]).await;
    bob.post(&format!("/files/{deux}/delete"), &[]).await;
    let corps = bob.get(&page).await.body;
    assert!(
        corps.contains("Tes 2 fichiers (2 Mo) restent dans la corbeille du groupe, ne compteront plus dans ta place, et tu ne pourras plus les ouvrir ni les supprimer."),
        "{corps}"
    );
    let r = bob
        .post(&format!("/settings/trash/fichier/{deux}/erase"), &[])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let corps = bob.get(&page).await.body;
    assert!(
        corps.contains("Ton fichier (1 Mo) reste dans la corbeille du groupe, ne comptera plus dans ta place, et tu ne pourras plus l&#39;ouvrir ni le supprimer."),
        "{corps}"
    );
    let r = bob
        .post(&format!("/settings/trash/fichier/{un}/erase"), &[])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert!(!bob.get(&page).await.body.contains("dans ta place"));
    let reste: i64 = scalar(&app, "SELECT count(*) FROM files").await;
    assert_eq!(reste, 0);
}
