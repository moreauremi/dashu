//! Organisations du pilote (spec du pilote v3) : isolement entre écoles,
//! tenu par la base (déclencheurs de 0052) et par le code ; outils réservés,
//! jetons et Google fermés aux comptes d'organisation ; console
//! `dashu organisation`. Chaque scénario finit par l'invariant : aucun accès
//! à un espace ne croise deux organisations.

use std::collections::BTreeSet;

use crate::common::{ALICE, API_TOKEN, BOB, Client, PASSWORD, TestApp, note_id, token};
use crate::oauth;
use axum::http::{Method, StatusCode};
use dashu::organisations::{self, INVITATION_NEUTRE, INVITATIONS_EPUISEES, QUOTA_OCTETS, Refusees};
use serde_json::json;
use sha2::{Digest, Sha256};

pub(crate) const ADMIN_A: &str = "direction@ecole-a.test";
pub(crate) const A1: &str = "eleve1@ecole-a.test";
pub(crate) const A2: &str = "eleve2@ecole-a.test";
pub(crate) const A3: &str = "eleve3@ecole-a.test";
pub(crate) const B1: &str = "eleve1@ecole-b.test";
/// Mot présent seulement dans les données de l'école B.
const SECRET: &str = "ornithorynque";

/// Application avec deux écoles : A (son administrateur, A1, A2, A3) et B
/// (B1) ; Alice (administratrice d'installation) et Bob, sans organisation.
pub(crate) async fn deux_ecoles() -> (TestApp, i64, i64) {
    let app = TestApp::with_emails(&[ADMIN_A, "direction@ecole-b.test", A1, A2, A3, B1]).await;
    let a = organisations::creer(
        &app.state.db,
        "École A",
        "ecole-a.test",
        ADMIN_A,
        &Refusees::default(),
    )
    .await
    .unwrap();
    let b = organisations::creer(
        &app.state.db,
        "École B",
        "ecole-b.test",
        "direction@ecole-b.test",
        &Refusees::default(),
    )
    .await
    .unwrap();
    dashu::auth::set_password(&app.state.db, ADMIN_A, PASSWORD.into())
        .await
        .unwrap();
    for (email, org) in [(A1, a), (A2, a), (A3, a), (B1, b)] {
        dans_l_ecole(&app, email, org).await;
    }
    (app, a, b)
}

/// Crée un compte (avec mot de passe) et le range dans l'organisation.
async fn dans_l_ecole(app: &TestApp, email: &str, org: i64) {
    app.add_user(email).await;
    sqlx::query("UPDATE users SET organisation_id = ? WHERE email = ?")
        .bind(org)
        .bind(email)
        .execute(&app.state.db)
        .await
        .unwrap();
}

/// L'invariant de fin de scénario : zéro accès croisé.
async fn sans_croisement(app: &TestApp) {
    let crossed = organisations::croisements(&app.state.db).await.unwrap();
    assert!(crossed.is_empty(), "accès croisés : {crossed:?}");
}

async fn count(app: &TestApp, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Message d'erreur SQLite d'une écriture refusée.
fn refus(result: Result<sqlx::sqlite::SqliteQueryResult, sqlx::Error>) -> String {
    match result {
        Err(sqlx::Error::Database(e)) => e.message().to_string(),
        other => panic!("écriture acceptée à tort : {other:?}"),
    }
}

#[tokio::test]
async fn creer_une_organisation_et_son_administrateur_d_ecole() {
    // Sans administrateur d'installation : refusé (sinon `ensure_admin` en
    // ferait un de l'administrateur d'école), et rien n'est écrit.
    let vide = TestApp::empty().await;
    let refus = organisations::creer(
        &vide.state.db,
        "École",
        "e.test",
        "x@e.test",
        &Refusees::default(),
    )
    .await
    .unwrap_err();
    assert!(
        refus.to_string().contains("aucun administrateur"),
        "{refus}"
    );
    assert_eq!(count(&vide, "SELECT count(*) FROM organisations").await, 0);
    assert_eq!(count(&vide, "SELECT count(*) FROM users").await, 0);

    let app = TestApp::new().await;
    let db = &app.state.db;
    let creer = |email: &'static str, refusees: Refusees| async move {
        organisations::creer(db, "École", "ecole.test", email, &refusees).await
    };
    // Un compte existant n'est jamais rattaché, Alice (administratrice) comprise.
    for email in [ALICE, BOB] {
        let e = creer(email, Refusees::default()).await.unwrap_err();
        assert!(e.to_string().contains("déjà un compte"), "{e}");
    }
    let e = creer(
        "api@ecole.test",
        Refusees {
            api_user_email: Some("API@ecole.test".into()),
            allowed_emails_dans_env: false,
        },
    )
    .await
    .unwrap_err();
    assert!(e.to_string().contains("API_USER_EMAIL"), "{e}");
    let e = creer(
        "x@ecole.test",
        Refusees {
            api_user_email: None,
            allowed_emails_dans_env: true,
        },
    )
    .await
    .unwrap_err();
    assert!(e.to_string().contains("ALLOWED_EMAILS"), "{e}");
    let e = organisations::creer(
        db,
        "École",
        "pas un domaine",
        "x@ecole.test",
        &Refusees::default(),
    )
    .await
    .unwrap_err();
    assert!(e.to_string().contains("domaine"), "{e}");
    assert_eq!(count(&app, "SELECT count(*) FROM organisations").await, 0);

    let id = creer("Direction@Ecole.test", Refusees::default())
        .await
        .unwrap();
    let (org, org_admin, is_admin, quota, hash): (
        Option<i64>,
        bool,
        bool,
        Option<i64>,
        Option<String>,
    ) = sqlx::query_as(
        "SELECT organisation_id, org_admin, is_admin, quota_bytes, password_hash
             FROM users WHERE email = 'direction@ecole.test'",
    )
    .fetch_one(db)
    .await
    .unwrap();
    assert_eq!(org, Some(id));
    assert!(org_admin && !is_admin);
    // Plafond de 2 Go écrit à la création, avec sa ligne de journal (C8).
    assert_eq!(quota, Some(QUOTA_OCTETS));
    assert_eq!(QUOTA_OCTETS, 2_147_483_648);
    let journal: Option<i64> = sqlx::query_scalar(
        "SELECT after_bytes FROM quota_changes WHERE email = 'direction@ecole.test'",
    )
    .fetch_one(db)
    .await
    .unwrap();
    assert_eq!(journal, Some(QUOTA_OCTETS));
    assert_eq!(hash, None, "pas de mot de passe à la création");
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM allowed_emails WHERE email = 'direction@ecole.test'"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM organisation_domaines WHERE domaine = 'ecole.test'"
        )
        .await,
        1
    );
    // L'administrateur d'installation reste Alice, seule.
    dashu::instance::ensure_admin(db).await.unwrap();
    assert_eq!(
        count(&app, "SELECT count(*) FROM users WHERE is_admin = 1").await,
        1
    );

    let liste = organisations::lister(db).await.unwrap();
    assert!(
        liste.contains(&format!("{id} · École · ecole.test · 1 compte(s)")),
        "{liste}"
    );

    // La console : création, liste, usage.
    let (ok, out, err) = app.run_binary(&[
        "organisation",
        "creer",
        "École C",
        "ecole-c.test",
        "direction@ecole-c.test",
    ]);
    assert!(ok, "{err}");
    assert!(out.contains("créée"), "{out}");
    let (ok, out, _) = app.run_binary(&["organisation", "lister"]);
    assert!(ok);
    assert!(
        out.contains("École C · ecole-c.test · 1 compte(s)"),
        "{out}"
    );
    let (ok, _, err) = app.run_binary(&["organisation", "inconnue"]);
    assert!(!ok);
    assert!(err.contains("dashu organisation creer"), "{err}");
    sans_croisement(&app).await;
}

#[tokio::test]
async fn ensure_admin_ne_choisit_jamais_un_compte_d_ecole() {
    // Base sans administrateur, dont le plus ancien compte est d'une école.
    let app = TestApp::empty().await;
    let db = &app.state.db;
    sqlx::query("INSERT INTO organisations (id, nom, created_at) VALUES (1, 'École', 0)")
        .execute(db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users (email, created_at, organisation_id) VALUES ('e@ecole.test', 0, 1)",
    )
    .execute(db)
    .await
    .unwrap();
    dashu::instance::ensure_admin(db).await.unwrap();
    assert_eq!(
        count(&app, "SELECT count(*) FROM users WHERE is_admin = 1").await,
        0
    );
    app.add_user(ALICE).await;
    let admin: String = sqlx::query_scalar("SELECT email FROM users WHERE is_admin = 1")
        .fetch_one(db)
        .await
        .unwrap();
    assert_eq!(admin, ALICE);
}

#[tokio::test]
async fn la_base_refuse_les_croisements_d_organisations() {
    let (app, a, b) = deux_ecoles().await;
    let db = &app.state.db;
    for email in [A1, A2, B1, ALICE, BOB] {
        app.logged_in(email).await;
    }
    let a1 = app.user_id(A1).await;
    let a2 = app.user_id(A2).await;
    let b1 = app.user_id(B1).await;
    let bob = app.user_id(BOB).await;
    let ecole_a1 = app.space_id(A1, "ecole").await;
    let ecole_alice = app.space_id(ALICE, "ecole").await;
    let member = |space: i64, user: i64| {
        sqlx::query(
            "INSERT INTO space_members (space_id, user_id, slug, position, joined_at)
             VALUES (?, ?, 'invite', 50, 0)",
        )
        .bind(space)
        .bind(user)
        .execute(db)
    };
    let invite = |space: i64, user: i64, by: i64| {
        sqlx::query(
            "INSERT INTO space_invitations (space_id, user_id, invited_by, created_at) VALUES (?, ?, ?, 0)",
        )
        .bind(space)
        .bind(user)
        .bind(by)
        .execute(db)
    };

    // 1. Membre ou invité d'une autre école, ou sans organisation : refusé.
    assert_eq!(refus(member(ecole_a1, b1).await), "organisation différente");
    assert_eq!(
        refus(member(ecole_a1, bob).await),
        "organisation différente"
    );
    assert_eq!(
        refus(member(ecole_alice, a1).await),
        "organisation différente"
    );
    assert_eq!(
        refus(invite(ecole_a1, b1, a1).await),
        "organisation différente"
    );
    assert_eq!(
        refus(invite(ecole_alice, a2, app.user_id(ALICE).await).await),
        "organisation différente"
    );
    // Même école, et deux comptes sans organisation : comme avant.
    member(ecole_a1, a2).await.unwrap();
    member(ecole_alice, bob).await.unwrap();

    // 2. Changer d'organisation avec une appartenance croisée : refusé.
    let move_to = |user: i64, org: Option<i64>| {
        sqlx::query("UPDATE users SET organisation_id = ? WHERE id = ?")
            .bind(org)
            .bind(user)
            .execute(db)
    };
    assert_eq!(refus(move_to(a2, Some(b)).await), "appartenances croisées");
    assert_eq!(refus(move_to(a1, None).await), "appartenances croisées");
    assert_eq!(refus(move_to(bob, Some(a)).await), "appartenances croisées");
    // Sans croisement : accepté (B1 ne partage rien).
    move_to(b1, Some(a)).await.unwrap();
    move_to(b1, Some(b)).await.unwrap();

    // 3. Rôles : jamais is_admin dans une école, jamais org_admin sans école.
    let e = refus(
        sqlx::query("UPDATE users SET is_admin = 1 WHERE id = ?")
            .bind(a1)
            .execute(db)
            .await,
    );
    assert_eq!(e, "rôles incompatibles");
    let e = refus(
        sqlx::query("INSERT INTO users (email, created_at, org_admin) VALUES ('z@x.test', 0, 1)")
            .execute(db)
            .await,
    );
    assert_eq!(e, "rôles incompatibles");
    let e = refus(
        sqlx::query("UPDATE users SET org_admin = 1 WHERE id = ?")
            .bind(bob)
            .execute(db)
            .await,
    );
    assert_eq!(e, "rôles incompatibles");
    let e = refus(
        sqlx::query("UPDATE users SET organisation_id = ? WHERE email = ?")
            .bind(a)
            .bind(ALICE)
            .execute(db)
            .await,
    );
    assert!(
        e == "rôles incompatibles" || e == "appartenances croisées",
        "{e}"
    );

    // 4. Un espace ne passe pas à un propriétaire d'une autre école que ses membres.
    let e = refus(
        sqlx::query("UPDATE spaces SET user_id = ?, slug = 'repris' WHERE id = ?")
            .bind(b1)
            .bind(ecole_a1)
            .execute(db)
            .await,
    );
    assert_eq!(e, "organisation différente");

    // 5. Les UPDATE croisés sont refusés comme les INSERT (A1, revue du
    // 19 déc.) : un membre ou un invité ne change pas de compte ni d'espace
    // pour passer chez une autre école.
    let e = refus(
        sqlx::query("UPDATE space_members SET user_id = ? WHERE space_id = ? AND user_id = ?")
            .bind(b1)
            .bind(ecole_a1)
            .bind(a2)
            .execute(db)
            .await,
    );
    assert_eq!(e, "organisation différente");
    let e = refus(
        sqlx::query("UPDATE space_members SET space_id = ? WHERE space_id = ? AND user_id = ?")
            .bind(ecole_alice)
            .bind(ecole_a1)
            .bind(a2)
            .execute(db)
            .await,
    );
    assert_eq!(e, "organisation différente");
    let a3 = app.user_id(A3).await;
    invite(ecole_a1, a3, a1).await.unwrap();
    let e = refus(
        sqlx::query("UPDATE space_invitations SET user_id = ? WHERE space_id = ? AND user_id = ?")
            .bind(b1)
            .bind(ecole_a1)
            .bind(a3)
            .execute(db)
            .await,
    );
    assert_eq!(e, "organisation différente");
    let e = refus(
        sqlx::query("UPDATE space_invitations SET space_id = ? WHERE space_id = ? AND user_id = ?")
            .bind(ecole_alice)
            .bind(ecole_a1)
            .bind(a3)
            .execute(db)
            .await,
    );
    assert_eq!(e, "organisation différente");
    // Le déclencheur 4 regarde aussi les invitations : sans membre d'une
    // autre école, une invitation en attente suffit à bloquer le transfert.
    sqlx::query("DELETE FROM space_members WHERE space_id = ? AND user_id = ?")
        .bind(ecole_a1)
        .bind(a2)
        .execute(db)
        .await
        .unwrap();
    let e = refus(
        sqlx::query("UPDATE spaces SET user_id = ?, slug = 'repris' WHERE id = ?")
            .bind(b1)
            .bind(ecole_a1)
            .execute(db)
            .await,
    );
    assert_eq!(e, "organisation différente");
    sqlx::query("DELETE FROM space_invitations WHERE space_id = ? AND user_id = ?")
        .bind(ecole_a1)
        .bind(a3)
        .execute(db)
        .await
        .unwrap();
    member(ecole_a1, a2).await.unwrap();
    sans_croisement(&app).await;

    // Au démarrage : une base touchée à la main (déclencheur retiré) refuse
    // de servir.
    sqlx::query("DROP TRIGGER space_members_meme_org")
        .execute(db)
        .await
        .unwrap();
    member(ecole_a1, b1).await.unwrap();
    assert_eq!(
        organisations::croisements(db).await.unwrap(),
        vec![(b1, ecole_a1)]
    );
    let e = dashu::db::connect(&app.database_url()).await.unwrap_err();
    assert!(
        e.to_string().contains("isolement des organisations rompu"),
        "{e}"
    );
}

/// Invite par adresse depuis l'espace École du propriétaire : statut,
/// adresse de retour et message affiché ensuite.
async fn inviter(
    app: &TestApp,
    client: &mut Client,
    owner: &str,
    email: &str,
) -> (StatusCode, String, String) {
    let space = app.space_id(owner, "ecole").await;
    let response = client
        .post(
            &format!("/settings/spaces/{space}/invitations"),
            &[("email", email), ("nom", "BTS SIO 2")],
        )
        .await;
    let status = response.status;
    // Hors école, une adresse sans compte rend la page tout de suite, avec le coupon à offrir.
    if status == StatusCode::OK {
        return (status, String::new(), response.body);
    }
    let location = response.location().to_string();
    let page = client.get(&location).await;
    (status, location, page.body)
}

#[tokio::test]
async fn invitations_entre_ecoles_reponse_unique_et_plafond() {
    let (app, _, _) = deux_ecoles().await;
    let mut a1 = app.logged_in(A1).await;
    let mut alice = app.logged_in(ALICE).await;
    for email in [A2, A3, B1, BOB] {
        app.logged_in(email).await;
    }
    let invitations = "SELECT count(*) FROM space_invitations";
    let neutre = INVITATION_NEUTRE.replace('\'', "&#39;");

    // Même école : invitation faite ; autre école, compte sans organisation,
    // adresse inconnue : rien. La réponse est la même dans tous les cas.
    let faite = inviter(&app, &mut a1, A1, A2).await;
    assert_eq!(count(&app, invitations).await, 1);
    for email in [B1, BOB, "personne@ecole-a.test"] {
        let refusee = inviter(&app, &mut a1, A1, email).await;
        assert_eq!((refusee.0, &refusee.1), (faite.0, &faite.1), "{email}");
        assert!(refusee.2.contains(&neutre), "{email}");
        assert!(
            !refusee.2.contains(email),
            "{email} : l'adresse est rappelée"
        );
    }
    assert!(faite.2.contains(&neutre));
    assert_eq!(count(&app, invitations).await, 1);
    // Déjà invitée : la même réponse encore.
    let encore = inviter(&app, &mut a1, A1, A2).await;
    assert!(encore.2.contains(&neutre));

    // Un compte sans organisation ne trouve pas un compte d'école : le
    // message d'une adresse inconnue.
    let (_, _, page) = inviter(&app, &mut alice, ALICE, A1).await;
    assert!(
        page.contains("Aucun compte ne porte l&#39;adresse"),
        "{page}"
    );
    // Non-régression : deux comptes sans organisation, comme avant.
    let (_, _, page) = inviter(&app, &mut alice, ALICE, BOB).await;
    assert!(
        page.contains(&format!("Invitation envoyée à {BOB}")),
        "{page}"
    );
    assert_eq!(count(&app, invitations).await, 2);

    // Plafond : 5 essais faits par A1, 50 posés dans la base, 4 de plus ; le
    // 60e passe, le 61e est refusé.
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 50)
         INSERT INTO invitations_tentees (user_id, at) SELECT ?, unixepoch() FROM n",
    )
    .bind(app.user_id(A1).await)
    .execute(&app.state.db)
    .await
    .unwrap();
    for _ in 0..4 {
        inviter(&app, &mut a1, A1, "x@ecole-a.test").await;
    }
    let (_, _, page) = inviter(&app, &mut a1, A1, A3).await;
    assert!(page.contains(&neutre));
    assert_eq!(count(&app, invitations).await, 3);
    let (_, _, page) = inviter(&app, &mut a1, A1, A3).await;
    assert!(
        page.contains(&INVITATIONS_EPUISEES.replace('\'', "&#39;")),
        "{page}"
    );
    // Les essais de plus d'un jour ne comptent plus.
    sqlx::query("UPDATE invitations_tentees SET at = at - 86400")
        .execute(&app.state.db)
        .await
        .unwrap();
    let (_, _, page) = inviter(&app, &mut a1, A1, A3).await;
    assert!(page.contains(&neutre));
    sans_croisement(&app).await;
}

#[tokio::test]
async fn une_invitation_qui_croise_est_refusee_proprement() {
    let (app, _, _) = deux_ecoles().await;
    let mut b1 = app.logged_in(B1).await;
    app.logged_in(A1).await;
    // Une invitation croisée posée à la main (déclencheur retiré : elle ne
    // peut pas naître autrement) ; l'acceptation est refusée par la base.
    sqlx::query("DROP TRIGGER space_invitations_meme_org")
        .execute(&app.state.db)
        .await
        .unwrap();
    let space = app.space_id(A1, "ecole").await;
    let inv: i64 = sqlx::query_scalar(
        "INSERT INTO space_invitations (space_id, user_id, invited_by, created_at)
         VALUES (?, ?, ?, 0) RETURNING id",
    )
    .bind(space)
    .bind(app.user_id(B1).await)
    .bind(app.user_id(A1).await)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let response = b1
        .post(&format!("/settings/invitations/{inv}/accept"), &[])
        .await;
    assert_ne!(response.status, StatusCode::INTERNAL_SERVER_ERROR);
    let page = b1.follow(response).await;
    assert!(
        page.body
            .contains("Cette invitation n&#39;est plus valable."),
        "{}",
        page.body
    );
    assert_eq!(
        count(&app, "SELECT count(*) FROM space_invitations").await,
        0
    );
    assert_eq!(count(&app, "SELECT count(*) FROM space_members").await, 0);
    sans_croisement(&app).await;
}

#[tokio::test]
async fn une_ecole_ne_voit_rien_d_une_autre() {
    let (app, _, _) = deux_ecoles().await;
    let mut a1 = app.logged_in(A1).await;
    let mut b1 = app.logged_in(B1).await;
    let created = b1.post("/notes", &[]).await;
    let id = note_id(&created);
    b1.post(
        &format!("/notes/{id}"),
        &[
            ("title", "Zygomatique"),
            ("body_md", &format!("Code de la salle : {SECRET}")),
        ],
    )
    .await;
    assert_eq!(
        a1.get(&format!("/notes/{id}")).await.status,
        StatusCode::NOT_FOUND
    );
    for path in [
        "/files?type=notes".to_string(),
        format!("/files?type=notes&q={SECRET}"),
        format!("/cmd/suggest?q={SECRET}"),
        "/".to_string(),
    ] {
        let response = a1.get(&path).await;
        assert_eq!(response.status, StatusCode::OK, "{path}");
        assert!(!response.body.contains("Zygomatique"), "{path} : le titre");
        assert!(
            !response.body.contains(&format!("notes/{id}\"")),
            "{path} : le lien"
        );
        // Une recherche rappelle ses propres mots : le contenu ne compte
        // qu'ailleurs.
        if !path.contains("q=") {
            assert!(!response.body.contains(SECRET), "{path} : le contenu");
        }
    }
    // Les pages d'installation n'existent pas pour l'administrateur d'école.
    let mut direction = app.logged_in(ADMIN_A).await;
    assert_eq!(
        direction.get("/settings/instance").await.status,
        StatusCode::NOT_FOUND
    );
    sans_croisement(&app).await;
}

#[tokio::test]
async fn memoire_et_1life_fermees_aux_comptes_d_ecole() {
    const CAROL: &str = "carol@example.test";
    let app = TestApp::with_memoire_service(
        "http://127.0.0.1:1",
        "lecture",
        Some("service"),
        std::time::Duration::from_secs(1),
    )
    .await;
    let org = organisations::creer(
        &app.state.db,
        "École",
        "example.test",
        "direction@ecole.test",
        &Refusees::default(),
    )
    .await
    .unwrap();
    dans_l_ecole(&app, CAROL, org).await;
    let carol_id = app.user_id(CAROL).await;
    let mut carol = app.logged_in(CAROL).await;

    // La mémoire ouverte à tous ne l'est pas à un compte d'école.
    let r = carol
        .post("/settings/modules/memoire", &[("actif", "1")])
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(count(&app, "SELECT count(*) FROM tool_grants").await, 0);
    let modules = carol.get("/settings/modules").await;
    assert!(!modules.body.contains("/settings/modules/memoire"));
    // Même avec des lignes posées à la main, aucun outil réservé.
    for tool in ["memoire", "1life"] {
        sqlx::query("INSERT INTO tool_grants (user_id, tool, granted_at) VALUES (?, ?, 0)")
            .bind(carol_id)
            .bind(tool)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    // Seul Tableaux, allumé d'office pour un compte d'école, reste dans la liste.
    assert_eq!(
        dashu::registry::granted(&app.state.db, carol_id)
            .await
            .unwrap(),
        vec!["tableaux".to_string()]
    );
    assert_eq!(carol.get("/memoire").await.status, StatusCode::NOT_FOUND);
    let accueil = carol.get("/").await;
    assert!(!accueil.body.contains("href=\"/memoire\""));
    // Un module `Tous` réglé par le compte reste à lui (le Journal ; le Minuteur est dans le même cas).
    sqlx::query("INSERT INTO tool_grants (user_id, tool, granted_at) VALUES (?, 'journal', 0)")
        .bind(carol_id)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        dashu::registry::granted(&app.state.db, carol_id)
            .await
            .unwrap(),
        vec!["journal".to_string(), "tableaux".to_string()]
    );
    // La console refuse aussi.
    let e = dashu::registry::grant(&app.state.db, CAROL, "1life")
        .await
        .unwrap_err();
    assert!(e.to_string().contains("organisation"), "{e}");

    // Non-régression : Bob, sans organisation, s'ouvre la mémoire.
    let mut bob = app.logged_in(BOB).await;
    let r = bob
        .post("/settings/modules/memoire", &[("actif", "1")])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM tool_grants WHERE tool = 'memoire'"
        )
        .await,
        2
    );
    sans_croisement(&app).await;
}

#[tokio::test]
async fn jetons_connecteurs_et_sessions_des_comptes_d_ecole() {
    // Un jeton créé avant le rattachement à l'école ne vaut plus rien après.
    let app = TestApp::with_emails(&[A1]).await;
    app.add_user(A1).await;
    let ancien = token(&app, A1, "Raccourcis").await;
    let (status, _) = app
        .api(Method::GET, "/api/v1/tasks", None, Some(&ancien))
        .await;
    assert_eq!(status, StatusCode::OK);
    let org = organisations::creer(
        &app.state.db,
        "École A",
        "ecole-a.test",
        ADMIN_A,
        &Refusees::default(),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE users SET organisation_id = ? WHERE email = ?")
        .bind(org)
        .bind(A1)
        .execute(&app.state.db)
        .await
        .unwrap();
    let (status, _) = app
        .api(Method::GET, "/api/v1/tasks", None, Some(&ancien))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = app
        .api(
            Method::POST,
            "/mcp",
            Some(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} })),
            Some(&ancien),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // L'interface : ni page Connexions, ni création de jeton, ni consentement.
    let mut a1 = app.logged_in(A1).await;
    assert_eq!(
        a1.get("/settings/connexions").await.status,
        StatusCode::NOT_FOUND
    );
    let compte = a1.get("/settings/compte").await;
    assert!(!compte.body.contains("href=\"/settings/connexions\""));
    let r = a1
        .post("/settings/tokens", &[("name", "x"), ("duree", "90")])
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(
        a1.post("/settings/tokens/revoke-all", &[]).await.status,
        StatusCode::NOT_FOUND
    );
    // Ni consentement OAuth (connecteur Claude) : 404 à l'affichage et au choix.
    let client_id = oauth::register(&app, oauth::CLAUDE_CALLBACK).await;
    let consent = a1
        .get(&oauth::authorize_url(
            &client_id,
            oauth::CLAUDE_CALLBACK,
            oauth::CHALLENGE,
        ))
        .await;
    assert_eq!(consent.status, StatusCode::NOT_FOUND, "{}", consent.body);
    let r = a1.post("/oauth/authorize", &[("decision", "allow")]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(count(&app, "SELECT count(*) FROM oauth_grants").await, 0);
    // Bob, sans organisation : la page Connexions est là, comme avant.
    let mut bob = app.logged_in(BOB).await;
    assert_eq!(bob.get("/settings/connexions").await.status, StatusCode::OK);

    // Le jeton d'environnement de l'API (`API_USER_EMAIL` = Alice) ne passe
    // pas non plus si son compte est d'une école (ApiUser::load).
    let vide = TestApp::empty().await;
    vide.add_user(BOB).await; // Bob, le plus ancien, administrateur
    vide.add_user(ALICE).await;
    let org = organisations::creer(
        &vide.state.db,
        "É",
        "e.test",
        "d@e.test",
        &Refusees::default(),
    )
    .await
    .unwrap();
    let (status, _) = vide
        .api(Method::GET, "/api/v1/tasks", None, Some(API_TOKEN))
        .await;
    assert_eq!(status, StatusCode::OK);
    sqlx::query("UPDATE users SET organisation_id = ? WHERE email = ?")
        .bind(org)
        .bind(ALICE)
        .execute(&vide.state.db)
        .await
        .unwrap();
    let (status, _) = vide
        .api(Method::GET, "/api/v1/tasks", None, Some(API_TOKEN))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Organisation fermée : la session ne vaut plus rien à la requête suivante (C5).
    assert_eq!(a1.get("/").await.status, StatusCode::OK);
    sqlx::query("UPDATE organisations SET closed_at = 1 WHERE id = (SELECT organisation_id FROM users WHERE email = ?)")
        .bind(A1)
        .execute(&app.state.db)
        .await
        .unwrap();
    let r = a1.get("/").await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert!(r.location().starts_with("/login"), "{}", r.location());
    sans_croisement(&app).await;
}

#[tokio::test]
async fn partage_par_lien_dans_un_espace_d_ecole() {
    let (app, _, _) = deux_ecoles().await;
    let mut a1 = app.logged_in(A1).await;
    let mut a2 = app.logged_in(A2).await;
    let mut a3 = app.logged_in(A3).await;
    app.share_space(A1, "ecole", A2).await;
    app.share_space(A1, "ecole", A3).await;
    let space = app.space_id(A1, "ecole").await;
    let start = a2.start_upload_in("cours.pdf", 10, space).await;
    assert_eq!(start.status, StatusCode::CREATED, "{}", start.body);
    let sent = a2.put_chunk(&start.body, 0, b"%PDF cours", true).await;
    assert!(sent.status.is_success(), "{}", sent.body);
    let id: i64 = sqlx::query_scalar("SELECT id FROM files WHERE name = 'cours.pdf'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let share = format!("/files/{id}/share");
    // Un autre membre ne publie pas le fichier d'A2.
    let r = a3.post(&share, &[("duree", "1j")]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // Son auteur, et la propriétaire de l'espace, oui.
    assert_eq!(
        a2.post(&share, &[("duree", "1j")]).await.status,
        StatusCode::OK
    );
    assert_eq!(
        a1.post(&share, &[("duree", "1j")]).await.status,
        StatusCode::OK
    );
    assert_eq!(count(&app, "SELECT count(*) FROM share_links").await, 2);

    // Sans organisation : tout membre partage, comme avant.
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    app.share_space(ALICE, "ecole", BOB).await;
    let space = app.space_id(ALICE, "ecole").await;
    let start = alice.start_upload_in("plan.pdf", 9, space).await;
    alice.put_chunk(&start.body, 0, b"%PDF plan", true).await;
    let id: i64 = sqlx::query_scalar("SELECT id FROM files WHERE name = 'plan.pdf'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        bob.post(&format!("/files/{id}/share"), &[("duree", "1j")])
            .await
            .status,
        StatusCode::OK
    );
    sans_croisement(&app).await;
}

#[tokio::test]
async fn from_env_refuse_s_il_existe_des_comptes_d_ecole() {
    let app = TestApp::new().await;
    let emails = vec![ALICE.to_string(), BOB.to_string()];
    dashu::instance::replace_allowed_emails(&app.state.db, &emails)
        .await
        .unwrap();
    organisations::creer(
        &app.state.db,
        "École",
        "e.test",
        "d@e.test",
        &Refusees::default(),
    )
    .await
    .unwrap();
    let e = dashu::instance::replace_allowed_emails(&app.state.db, &emails)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("organisation"), "{e}");
    // Rien n'a bougé : l'adresse de l'école est toujours autorisée.
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM allowed_emails WHERE email = 'd@e.test'"
        )
        .await,
        1
    );
}

/// Un jour d'activité est une visite : ce que la page redemande seule n'en est
/// pas une, même quand c'est la première requête de la journée.
#[tokio::test]
async fn une_page_ouverte_toute_seule_ne_compte_pas_comme_une_visite() {
    let (app, _, _) = deux_ecoles().await;
    let mut a1 = app.logged_in(A1).await;
    let id = app.user_id(A1).await;
    let vider = format!("DELETE FROM activite_jour WHERE user_id = {id}");
    let compte = format!("SELECT count(*) FROM activite_jour WHERE user_id = {id}");
    sqlx::query(&vider).execute(&app.state.db).await.unwrap();
    app.state.devices_seen.lock().unwrap().clear();

    a1.with_header("sec-fetch-mode", "cors").get("/").await;
    a1.with_header("hx-request", "true").get("/").await;
    a1.with_header("sec-fetch-mode", "no-cors").get("/").await;
    assert_eq!(count(&app, &compte).await, 0);
    // La session, elle, est notée : l'appareil a bien servi.
    assert_eq!(
        count(
            &app,
            &format!("SELECT count(*) FROM user_sessions WHERE user_id = {id}")
        )
        .await,
        1
    );
    // La personne ouvre une page, dans les cinq minutes qui suivent.
    a1.with_header("sec-fetch-mode", "navigate").get("/").await;
    assert_eq!(count(&app, &compte).await, 1);

    // Un lien suivi par htmx, puis une page qui revient à l'écran.
    for lien in [true, false] {
        sqlx::query(&vider).execute(&app.state.db).await.unwrap();
        app.state.devices_seen.lock().unwrap().clear();
        if lien {
            a1.with_header("hx-request", "true")
                .with_header("hx-boosted", "true")
                .with_header("sec-fetch-mode", "cors")
                .get("/notes")
                .await;
        } else {
            let retour = a1.post("/retour", &[]).await;
            assert_eq!(retour.status, StatusCode::NO_CONTENT);
        }
        assert_eq!(count(&app, &compte).await, 1, "lien : {lien}");
    }
    app.client().post("/retour", &[]).await;
}

#[tokio::test]
async fn jours_d_activite_notes_et_purges() {
    let (app, _, _) = deux_ecoles().await;
    let mut a1 = app.logged_in(A1).await;
    let a1_id = app.user_id(A1).await;
    a1.get("/").await;
    a1.get("/notes").await;
    let jour = dashu::time::now() / 86_400;
    let jours: Vec<i64> = sqlx::query_scalar("SELECT jour FROM activite_jour WHERE user_id = ?")
        .bind(a1_id)
        .fetch_all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(jours, vec![jour], "une ligne par jour");
    for age in [
        organisations::ACTIVITE_JOURS - 1,
        organisations::ACTIVITE_JOURS + 1,
    ] {
        sqlx::query("INSERT INTO activite_jour (user_id, jour) VALUES (?, ?)")
            .bind(a1_id)
            .bind(jour - age)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    dashu::settings::appareils::prune(&app.state.db)
        .await
        .unwrap();
    let jours: BTreeSet<i64> =
        sqlx::query_scalar("SELECT jour FROM activite_jour WHERE user_id = ?")
            .bind(a1_id)
            .fetch_all(&app.state.db)
            .await
            .unwrap()
            .into_iter()
            .collect();
    assert_eq!(
        jours,
        BTreeSet::from([jour - organisations::ACTIVITE_JOURS + 1, jour])
    );
    sans_croisement(&app).await;
}

#[tokio::test]
async fn fermer_une_ecole_n_efface_qu_elle() {
    let (app, a, b) = deux_ecoles().await;
    for email in [A1, A2, ADMIN_A, B1, ALICE, BOB] {
        let mut client = app.logged_in(email).await;
        let created = client.post("/notes", &[]).await;
        let id = note_id(&created);
        client
            .post(
                &format!("/notes/{id}"),
                &[("title", "Note"), ("body_md", "texte")],
            )
            .await;
    }
    app.share_space(A1, "ecole", A2).await;
    app.share_space(ALICE, "ecole", BOB).await;
    let hors_a = "SELECT (SELECT count(*) FROM users WHERE organisation_id IS NOT ?1)
                       + (SELECT count(*) FROM spaces s JOIN users u ON u.id = s.user_id
                           WHERE u.organisation_id IS NOT ?1)
                       + (SELECT count(*) FROM notes n JOIN users u ON u.id = n.user_id
                           WHERE u.organisation_id IS NOT ?1)
                       + (SELECT count(*) FROM space_members)";
    let autres = || {
        sqlx::query_scalar::<_, i64>(hors_a)
            .bind(a)
            .fetch_one(&app.state.db)
    };
    let avant = autres().await.unwrap();
    let mut a1 = app.logged_in(A1).await;

    // Sans --confirmer : rien ne part.
    let texte = organisations::fermer(&app.state, a, false).await.unwrap();
    assert!(texte.contains("4 compte(s)"), "{texte}");
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM organisations WHERE closed_at IS NOT NULL"
        )
        .await,
        0
    );

    // A4 : les jetons de vérification en attente de l'école partent avec elle,
    // ceux des autres écoles restent.
    for (hash, email, org) in [
        ("a".repeat(64), "attente@ecole-a.test", a),
        ("b".repeat(64), "attente@ecole-b.test", b),
    ] {
        sqlx::query(
            "INSERT INTO email_tokens (token_hash, kind, email, created_at, expires_at, organisation_id)
             VALUES (?, 'inscription_org', ?, 0, 9999999999, ?)",
        )
        .bind(hash)
        .bind(email)
        .bind(org)
        .execute(&app.state.db)
        .await
        .unwrap();
    }
    let texte = organisations::fermer(&app.state, a, true).await.unwrap();
    assert!(texte.contains("4 compte(s) supprimé(s)"), "{texte}");
    assert_eq!(
        count(
            &app,
            &format!("SELECT count(*) FROM email_tokens WHERE organisation_id = {a}")
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &app,
            &format!("SELECT count(*) FROM email_tokens WHERE organisation_id = {b}")
        )
        .await,
        1
    );
    let reste: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE organisation_id = ?")
        .bind(a)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(reste, 0);
    // Rien de l'école A ne reste (espaces, notes, membres, jours, adresses).
    for sql in [
        "SELECT count(*) FROM spaces WHERE user_id NOT IN (SELECT id FROM users)",
        "SELECT count(*) FROM notes WHERE user_id NOT IN (SELECT id FROM users)",
        "SELECT count(*) FROM activite_jour WHERE user_id NOT IN (SELECT id FROM users)",
        "SELECT count(*) FROM allowed_emails WHERE email LIKE '%@ecole-a.test'",
    ] {
        assert_eq!(count(&app, sql).await, 0, "{sql}");
    }
    // L'école B, Alice et Bob : intacts, membres compris (sauf A2 chez A1,
    // parti avec l'école A).
    assert_eq!(autres().await.unwrap(), avant - 1);
    let b_comptes: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE organisation_id = ?")
        .bind(b)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(b_comptes, 2);
    // La session d'un compte parti ne vaut plus rien ; relancer ne fait rien de plus.
    assert_eq!(a1.get("/").await.status, StatusCode::SEE_OTHER);
    let texte = organisations::fermer(&app.state, a, true).await.unwrap();
    assert!(texte.contains("0 compte(s)"), "{texte}");
    let liste = organisations::lister(&app.state.db).await.unwrap();
    assert!(
        liste.contains("École A · ecole-a.test · 0 compte(s) (fermée)"),
        "{liste}"
    );
    sans_croisement(&app).await;
}

/// Garde des requêtes qui lisent `users` (spec v3, B3) : chaque requête
/// vérifiée à la compilation (`.sqlx/`) qui lit la table des comptes, et
/// chaque fichier qui a des requêtes sans macro, est listé dans
/// `tests/requetes_comptes.txt` avec la raison de l'absence de filtre
/// d'organisation (ou de sa présence). Une requête ajoutée, retirée ou
/// modifiée fait échouer ce test : relire la liste et écrire la raison.
#[test]
fn garde_des_requetes_sur_les_comptes() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let users = lit_les_comptes();
    let mut found = BTreeSet::new();
    for entry in std::fs::read_dir(root.join(".sqlx")).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        let query = json["query"].as_str().unwrap();
        if users(query) {
            let hash = json["hash"].as_str().unwrap().to_string();
            found.insert(format!("sqlx {hash}"));
        }
    }
    // Requêtes sans macro (`sqlx::query(`, `query_as(`, `query_scalar(`),
    // comptées par fichier, hors de la mémoire (service à part).
    let mut stack = vec![root.join("src")];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if !path.ends_with("memoire") {
                    stack.push(path);
                }
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let n = [
                "sqlx::query(",
                "sqlx::query_as(",
                "sqlx::query_scalar(",
                "sqlx::query_as::<",
                "sqlx::query_scalar::<",
            ]
            .iter()
            .map(|p| text.matches(p).count())
            .sum::<usize>();
            if n > 0 {
                let rel = path.strip_prefix(root).unwrap().display().to_string();
                found.insert(format!("dynamique {rel} {n}"));
            }
        }
    }
    let listed_text = std::fs::read_to_string(root.join("tests/requetes_comptes.txt")).unwrap();
    let mut listed = BTreeSet::new();
    for line in listed_text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
    {
        let (key, reason) = line
            .split_once(" : ")
            .unwrap_or_else(|| panic!("ligne sans « : raison » : {line}"));
        assert!(!reason.trim().is_empty(), "raison vide : {line}");
        listed.insert(key.trim().to_string());
    }
    let missing: Vec<_> = found.difference(&listed).collect();
    let stale: Vec<_> = listed.difference(&found).collect();
    assert!(
        missing.is_empty() && stale.is_empty(),
        "tests/requetes_comptes.txt n'est plus à jour.\n\
         Nouvelles ou modifiées (lire la requête, dire pourquoi elle est sûre entre écoles) : {missing:#?}\n\
         Disparues (retirer la ligne) : {stale:#?}"
    );
}

/// Une requête lit la table `users` : `FROM users`, `JOIN users`, ou
/// `users u` dans une liste de tables.
fn lit_les_comptes() -> impl Fn(&str) -> bool {
    |query: &str| {
        let q: String = query
            .chars()
            .map(|c| {
                if c.is_whitespace() {
                    ' '
                } else {
                    c.to_ascii_lowercase()
                }
            })
            .collect();
        let q = format!(" {} ", q.split_whitespace().collect::<Vec<_>>().join(" "));
        [
            " from users ",
            " join users ",
            " from users,",
            " users u ",
            " users u,",
            ", users ",
        ]
        .iter()
        .any(|p| q.contains(p))
            || q.contains(" from users)")
    }
}

#[test]
fn empreinte_de_la_garde() {
    // Le nom des fichiers `.sqlx` est l'empreinte SHA-256 du texte de la
    // requête : une requête modifiée change de ligne dans la liste.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let entry = std::fs::read_dir(root.join(".sqlx"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&entry).unwrap()).unwrap();
    let hash = format!(
        "{:x}",
        Sha256::digest(json["query"].as_str().unwrap().as_bytes())
    );
    assert_eq!(json["hash"].as_str().unwrap(), hash);
}
