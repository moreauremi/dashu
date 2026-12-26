//! Noms d'utilisateur (migration 0057) : format, unicité, délai de
//! changement, recherche bornée à l'organisation, invitation par `@nom`,
//! et l'adresse e-mail jamais montrée aux autres membres d'un espace.

use crate::common::{ALICE, BOB, Client, TestApp};
use crate::organisations::{A1, A2, A3, B1, deux_ecoles};
use axum::http::StatusCode;
use dashu::noms::{INVITATION_PAR_NOM, RECHERCHES_EPUISEES, RECHERCHES_PAR_HEURE, REFUS, VIDE};

/// Le texte tel que le gabarit l'écrit (apostrophe échappée).
fn html(texte: &str) -> String {
    texte.replace('\'', "&#39;")
}

async fn username(app: &TestApp, email: &str) -> Option<String> {
    sqlx::query_scalar("SELECT username FROM users WHERE email = ?")
        .bind(email)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn fixer(app: &TestApp, email: &str, nom: &str) {
    sqlx::query("UPDATE users SET username = ? WHERE email = ?")
        .bind(nom)
        .bind(email)
        .execute(&app.state.db)
        .await
        .unwrap();
}

/// Envoie le formulaire du profil, rend la page qui suit (message compris).
async fn nommer(client: &mut Client, nom: &str) -> String {
    let response = client
        .post("/settings/profil/nom", &[("username", nom)])
        .await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    let location = response.location().to_string();
    client.get(&location).await.body
}

/// La recherche de l'espace « ecole » de `owner` : corps du fragment.
async fn chercher(app: &TestApp, client: &mut Client, owner: &str, q: &str) -> String {
    let space = app.space_id(owner, "ecole").await;
    let response = client
        .get(&format!("/settings/spaces/{space}/chercher?membre={q}"))
        .await;
    assert_eq!(response.status, StatusCode::OK);
    response.body
}

/// Invite depuis l'espace « ecole » : statut, retour, et page qui suit.
async fn inviter(
    app: &TestApp,
    client: &mut Client,
    owner: &str,
    membre: &str,
) -> (StatusCode, String, String) {
    let space = app.space_id(owner, "ecole").await;
    let response = client
        .post(
            &format!("/settings/spaces/{space}/invitations"),
            &[("membre", membre), ("nom", "BTS SIO 2")],
        )
        .await;
    let status = response.status;
    let location = response.location().to_string();
    let page = client.get(&location).await;
    (status, location, page.body)
}

async fn invitations(app: &TestApp) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM space_invitations")
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn le_format_du_nom_est_verifie_et_le_nom_se_range_en_minuscules() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let vingt_cinq = "a".repeat(25);
    for mauvais in [
        "ab",
        vingt_cinq.as_str(),
        ".ab",
        "ab-",
        "a..b",
        "é-lise",
        "a b",
        "admin",
        "Survol-fan",
        "dashu2",
    ] {
        let page = nommer(&mut alice, mauvais).await;
        assert!(page.contains(&html(REFUS)), "{mauvais} : accepté ou muet");
        assert_eq!(username(&app, ALICE).await, None, "{mauvais}");
    }
    // Rien de tapé : son propre message, pas celui d'un nom pris.
    for rien in ["", "  ", "@"] {
        let page = nommer(&mut alice, rien).await;
        assert!(page.contains(&html(VIDE)), "{rien:?}");
        assert!(!page.contains(&html(REFUS)), "{rien:?}");
        assert_eq!(username(&app, ALICE).await, None, "{rien:?}");
    }
    // Le bon nom : minuscules, `@` initial ôté.
    let page = nommer(&mut alice, " @Alice.Martin ").await;
    assert!(page.contains("@alice.martin"), "{page}");
    assert_eq!(username(&app, ALICE).await.as_deref(), Some("alice.martin"));
    // La base garde aussi le format, même si le code l'oubliait.
    let direct = sqlx::query("UPDATE users SET username = 'Alice' WHERE email = ?")
        .bind(BOB)
        .execute(&app.state.db)
        .await;
    assert!(direct.is_err(), "majuscule acceptée par la base");
}

#[tokio::test]
async fn un_nom_pris_l_est_aussi_en_majuscules_et_le_refus_ne_dit_pas_pourquoi() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    nommer(&mut alice, "alice.m").await;
    for essai in ["alice.m", "ALICE.M", "@Alice.M"] {
        let page = nommer(&mut bob, essai).await;
        assert!(page.contains(&html(REFUS)), "{essai}");
        assert_eq!(username(&app, BOB).await, None);
    }
    // Le refus d'un nom réservé a le même texte que celui d'un nom pris.
    let reserve = nommer(&mut bob, "root").await;
    assert!(reserve.contains(&html(REFUS)));
}

#[tokio::test]
async fn un_nom_ne_change_qu_une_fois_tous_les_trente_jours() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    // Le premier choix est libre, le deuxième (une correction) passe, le
    // troisième attend.
    nommer(&mut alice, "alice.un").await;
    nommer(&mut alice, "alice.deux").await;
    assert_eq!(username(&app, ALICE).await.as_deref(), Some("alice.deux"));
    let page = nommer(&mut alice, "alice.trois").await;
    assert!(page.contains("moins de 30 jours"), "{page}");
    assert_eq!(username(&app, ALICE).await.as_deref(), Some("alice.deux"));
    // Vingt-neuf jours : toujours refusé ; trente et un : accepté.
    let il_y_a = |jours: i64| dashu::time::now() - jours * 86_400;
    for (jours, accepte) in [(29, false), (31, true)] {
        sqlx::query("UPDATE users SET username_change_le = ? WHERE email = ?")
            .bind(il_y_a(jours))
            .bind(ALICE)
            .execute(&app.state.db)
            .await
            .unwrap();
        nommer(&mut alice, "alice.trois").await;
        let attendu = if accepte { "alice.trois" } else { "alice.deux" };
        assert_eq!(
            username(&app, ALICE).await.as_deref(),
            Some(attendu),
            "{jours} jours"
        );
    }
    // Redire le même nom ne remet pas le délai à zéro.
    let avant: i64 = sqlx::query_scalar("SELECT username_change_le FROM users WHERE email = ?")
        .bind(ALICE)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET username_change_le = ? WHERE email = ?")
        .bind(avant - 100)
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    nommer(&mut alice, "alice.trois").await;
    let apres: i64 = sqlx::query_scalar("SELECT username_change_le FROM users WHERE email = ?")
        .bind(ALICE)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(apres, avant - 100);
}

#[tokio::test]
async fn la_recherche_reste_dans_l_ecole_et_ne_rend_que_des_noms() {
    let (app, _, _) = deux_ecoles().await;
    for (email, nom) in [
        (A1, "anna.un"),
        (A2, "anna.deux"),
        (A3, "anne-trois"),
        (B1, "anna.autre-ecole"),
        (ALICE, "anna.alice"),
    ] {
        fixer(&app, email, nom).await;
    }
    let mut a1 = app.logged_in(A1).await;

    // Préfixe dans l'école : A2 et A3 ; ni B1, ni Alice, ni soi-même.
    let page = chercher(&app, &mut a1, A1, "ann").await;
    assert!(
        page.contains("@anna.deux") && page.contains("@anne-trois"),
        "{page}"
    );
    for absent in ["anna.autre-ecole", "anna.alice", "anna.un"] {
        assert!(!page.contains(absent), "{absent} : {page}");
    }
    // Aucune adresse ni nom civil dans la réponse.
    for secret in [A2, A3, "@ecole-a.test", "Alice"] {
        assert!(!page.contains(secret), "{secret} : {page}");
    }
    // Le préfixe est littéral : `_` n'est pas un joker, `%` est refusé.
    assert!(
        !chercher(&app, &mut a1, A1, "anna_deux")
            .await
            .contains("anna.deux")
    );
    assert!(
        !chercher(&app, &mut a1, A1, "ann%25")
            .await
            .contains("anna.deux")
    );
    // Moins de 3 signes : rien, et rien n'est compté.
    assert_eq!(chercher(&app, &mut a1, A1, "an").await.trim(), "");
    assert_eq!(chercher(&app, &mut a1, A1, "").await.trim(), "");
    let comptees: i64 = sqlx::query_scalar("SELECT count(*) FROM recherches_tentees")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(comptees, 2);
    // Un compte qui ne veut pas être trouvé ne l'est pas ; un membre non plus.
    sqlx::query("UPDATE users SET trouvable = 0 WHERE email = ?")
        .bind(A3)
        .execute(&app.state.db)
        .await
        .unwrap();
    app.share_space(A1, "ecole", A2).await;
    let page = chercher(&app, &mut a1, A1, "ann").await;
    assert!(page.contains("Aucun résultat"), "{page}");

    // Une école fermée n'est pas devinée : B1 cherche « anna » chez lui.
    let mut b1 = app.logged_in(B1).await;
    let page = chercher(&app, &mut b1, B1, "anna").await;
    assert!(
        !page.contains("anna.un") && !page.contains("anna.deux"),
        "{page}"
    );
    let croises = dashu::organisations::croisements(&app.state.db)
        .await
        .unwrap();
    assert!(croises.is_empty(), "accès croisés : {croises:?}");
}

#[tokio::test]
async fn hors_d_une_ecole_seul_le_nom_exact_est_trouve() {
    let app = TestApp::new().await;
    fixer(&app, BOB, "bobby.tables").await;
    let mut alice = app.logged_in(ALICE).await;
    app.logged_in(BOB).await;
    // Un préfixe ne trouve rien : on ne liste pas les autres comptes.
    for partiel in ["bob", "bobby", "bobby.table"] {
        let page = chercher(&app, &mut alice, ALICE, partiel).await;
        assert!(!page.contains("bobby.tables"), "{partiel} : {page}");
    }
    let page = chercher(&app, &mut alice, ALICE, "bobby.tables").await;
    assert!(page.contains("@bobby.tables"), "{page}");
    assert!(!page.contains(BOB), "{page}");
}

#[tokio::test]
async fn soixante_recherches_par_heure_au_plus() {
    let (app, _, _) = deux_ecoles().await;
    fixer(&app, A2, "camille").await;
    let mut a1 = app.logged_in(A1).await;
    let id = app.user_id(A1).await;
    for n in 0..RECHERCHES_PAR_HEURE {
        let permise = dashu::noms::recherche_permise(&app.state.db, id)
            .await
            .unwrap();
        assert!(permise, "recherche {n}");
    }
    assert!(
        !dashu::noms::recherche_permise(&app.state.db, id)
            .await
            .unwrap()
    );
    let page = chercher(&app, &mut a1, A1, "camille").await;
    assert!(page.contains(&html(RECHERCHES_EPUISEES)), "{page}");
    assert!(!page.contains("camille"));
    // Une heure plus tard, le compteur repart.
    sqlx::query("UPDATE recherches_tentees SET at = at - 3601")
        .execute(&app.state.db)
        .await
        .unwrap();
    assert!(
        dashu::noms::recherche_permise(&app.state.db, id)
            .await
            .unwrap()
    );
    // Le compteur d'un compte n'use pas celui d'un autre.
    let autre = app.user_id(A2).await;
    assert!(
        dashu::noms::recherche_permise(&app.state.db, autre)
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn inviter_par_nom_donne_toujours_la_meme_reponse() {
    let (app, _, _) = deux_ecoles().await;
    for (email, nom) in [
        (A2, "camille"),
        (A3, "clara"),
        (B1, "camille.b"),
        (BOB, "bobby"),
        (A1, "a1x"),
    ] {
        fixer(&app, email, nom).await;
    }
    sqlx::query("UPDATE users SET trouvable = 0 WHERE email = ?")
        .bind(A3)
        .execute(&app.state.db)
        .await
        .unwrap();
    let mut a1 = app.logged_in(A1).await;
    let neutre = html(INVITATION_PAR_NOM);

    let (status, location, faite) = inviter(&app, &mut a1, A1, "@Camille").await;
    assert_eq!(invitations(&app).await, 1);
    assert!(faite.contains(&neutre), "{faite}");
    // Inconnu, non trouvable, autre école, compte sans organisation, déjà
    // invité, soi-même : la même réponse, rien de plus n'est créé.
    for refuse in [
        "@personne",
        "@clara",
        "@camille.b",
        "@bobby",
        "@camille",
        "@a1x",
    ] {
        let (s, l, page) = inviter(&app, &mut a1, A1, refuse).await;
        assert_eq!((s, &l), (status, &location), "{refuse}");
        assert!(page.contains(&neutre), "{refuse} : {page}");
        assert!(!page.contains("Aucun compte"), "{refuse}");
    }
    assert_eq!(invitations(&app).await, 1);
    // L'adresse reste permise (comme avant) dans la même école.
    let (_, _, page) = inviter(&app, &mut a1, A1, A3).await;
    assert!(page.contains(&html(dashu::organisations::INVITATION_NEUTRE)));
    assert_eq!(invitations(&app).await, 2);
}

#[tokio::test]
async fn un_nom_tape_sans_arobase_invite_comme_avec() {
    let (app, _, _) = deux_ecoles().await;
    fixer(&app, A2, "camille").await;
    let mut a1 = app.logged_in(A1).await;
    inviter(&app, &mut a1, A1, "Camille").await;
    assert_eq!(invitations(&app).await, 1);
}

#[tokio::test]
async fn l_adresse_d_un_membre_n_apparait_que_chez_lui() {
    let app = TestApp::with_emails(&["carole@example.test", "denis@example.test"]).await;
    fixer(&app, ALICE, "alice.m").await;
    fixer(&app, BOB, "bobby").await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    // Bob, avec un prénom : l'adresse n'est pas son nom affiché.
    let response = bob
        .post(
            "/settings/profile",
            &[("first_name", "Bob"), ("last_name", "Durand")],
        )
        .await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    app.share_space(ALICE, "ecole", BOB).await;
    let space = app.space_id(ALICE, "ecole").await;
    let url = format!("/settings/spaces/{space}/members");

    // Bob (membre) : le nom d'utilisateur d'Alice, jamais son adresse ; sa
    // propre adresse seulement chez lui.
    let page = bob.get(&url).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("@alice.m"), "{}", page.body);
    assert!(!page.body.contains(ALICE), "adresse d'Alice rendue à Bob");
    assert!(page.body.contains("Bob Durand") && page.body.contains(BOB));

    // Alice (propriétaire) : l'adresse de Bob n'est plus montrée, ni parmi les
    // membres ni parmi les invitations en attente (invitation par adresse :
    // le champ s'appelait `email`).
    let page = alice.get(&url).await;
    assert!(page.body.contains("@bobby") && page.body.contains(ALICE));
    assert!(!page.body.contains(BOB), "adresse de Bob rendue à Alice");
    let carole = "carole@example.test";
    app.add_user(carole).await;
    fixer(&app, carole, "carole").await;
    let envoi = alice
        .post(
            &format!("/settings/spaces/{space}/invitations"),
            &[("email", carole), ("nom", "BTS SIO 2")],
        )
        .await;
    assert_eq!(envoi.status, StatusCode::SEE_OTHER);
    // Le message qui suit l'envoi rappelle l'adresse que le propriétaire vient
    // de saisir lui-même ; la page, rechargée, ne la rend plus.
    alice.get(&url).await;
    let page = alice.get(&url).await;
    assert!(page.body.contains("Invitations en attente"));
    assert!(page.body.contains("@carole"), "{}", page.body);
    assert!(!page.body.contains(carole), "adresse de l'invitée rendue");

    // Sans prénom ni nom d'utilisateur : l'adresse qu'Alice a tapée, pour elle
    // seule, et jusqu'à ce que la personne choisisse un nom ou accepte.
    let denis = "denis@example.test";
    app.add_user(denis).await;
    alice
        .post(
            &format!("/settings/spaces/{space}/invitations"),
            &[("membre", denis), ("nom", "BTS SIO 2")],
        )
        .await;
    alice.get(&url).await;
    let page = alice.get(&url).await;
    assert!(page.body.contains(denis), "{}", page.body);
    assert!(!page.body.contains("Compte sans nom"), "{}", page.body);
    assert!(!bob.get(&url).await.body.contains(denis));
    fixer(&app, denis, "denis").await;
    let page = alice.get(&url).await;
    assert!(page.body.contains("@denis"), "{}", page.body);
    assert!(!page.body.contains(denis), "{}", page.body);
}

#[tokio::test]
async fn la_fenetre_demande_un_nom_tant_qu_il_n_y_en_a_pas() {
    let app = TestApp::new().await;
    // Visite guidée déjà faite : seule l'absence de nom ouvre la fenêtre.
    sqlx::query("UPDATE users SET visite_vue_le = 1")
        .execute(&app.state.db)
        .await
        .unwrap();
    let mut alice = app.logged_in(ALICE).await;
    let accueil = alice.get("/").await.body;
    assert!(accueil.contains("data-profil"), "{accueil}");
    nommer(&mut alice, "alice.m").await;
    let accueil = alice.get("/").await.body;
    assert!(!accueil.contains("data-profil"), "{accueil}");
}

#[tokio::test]
async fn changer_de_nom_compte_comme_une_recherche() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let id = app.user_id(ALICE).await;
    // Les essais refusés comptent aussi : 60 par heure, puis plus rien.
    for n in 0..RECHERCHES_PAR_HEURE {
        let page = nommer(&mut alice, "ab").await;
        assert!(page.contains(&html(REFUS)), "essai {n}");
    }
    let page = nommer(&mut alice, "alice.m").await;
    assert!(page.contains(&html(RECHERCHES_EPUISEES)), "{page}");
    assert_eq!(username(&app, ALICE).await, None);
    let comptees: i64 =
        sqlx::query_scalar("SELECT count(*) FROM recherches_tentees WHERE user_id = ?")
            .bind(id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(comptees, RECHERCHES_PAR_HEURE);
}

#[tokio::test]
async fn la_proposition_de_nom_ne_rend_jamais_un_nom_vide() {
    let app = TestApp::new().await;
    let db = &app.state.db;
    // Préfixe réservé ou signes seuls : repli sur « membre » ; trop court : un numéro.
    for (adresse, attendu) in [
        ("survol.fan@ecole.test", "membre"),
        ("dashu@ecole.test", "membre"),
        ("ab@ecole.test", "ab2"),
        ("...@ecole.test", "membre"),
        ("camille@ecole.test", "camille"),
    ] {
        let nom = dashu::noms::proposer(db, adresse).await.unwrap();
        assert_eq!(nom, attendu, "{adresse}");
        assert!(dashu::noms::permis(&nom).is_some(), "{adresse} : {nom}");
    }
    // `membre` pris : `membre2`.
    fixer(&app, ALICE, "membre").await;
    assert_eq!(
        dashu::noms::proposer(db, "survol.fan@ecole.test")
            .await
            .unwrap(),
        "membre2"
    );
    // Les 99 sont pris : rien à proposer, et la création refuse au lieu de
    // poser un nom vide (erreur 500 de la base).
    for n in 2..100 {
        sqlx::query("INSERT INTO users (email, created_at, username) VALUES (?, 0, ?)")
            .bind(format!("m{n}@example.test"))
            .bind(format!("membre{n}"))
            .execute(db)
            .await
            .unwrap();
    }
    assert_eq!(
        dashu::noms::proposer(db, "survol.fan@ecole.test")
            .await
            .unwrap(),
        ""
    );
    let refus = dashu::noms::a_la_creation(db, "", "survol.fan@ecole.test")
        .await
        .unwrap();
    assert_eq!(refus, Err(REFUS));
}

/// Un compte d'école reçoit `prenom.nom`, jamais la partie locale de son
/// adresse (un numéro d'élève deviendrait public dans l'annuaire).
#[tokio::test]
async fn la_proposition_d_un_compte_d_ecole_vient_du_prenom_et_du_nom() {
    let app = TestApp::new().await;
    let db = &app.state.db;
    for (prenom, nom, attendu) in [
        ("Hélène", "Müller", "helene.muller"),
        ("Marie Claire", "Durand", "marie-claire.durand"),
        ("Zoé", "", "zoe"),
        // Rien à proposer : vide, jamais « membre » (40 élèves ne se reconnaîtraient plus).
        ("", "", ""),
        ("Survol", "Fan", ""),
    ] {
        let propose = dashu::noms::proposer_ecole(db, prenom, nom).await.unwrap();
        assert_eq!(propose, attendu, "{prenom} {nom}");
    }
    // Pris : un numéro.
    fixer(&app, ALICE, "helene.muller").await;
    assert_eq!(
        dashu::noms::proposer_ecole(db, "Hélène", "Müller")
            .await
            .unwrap(),
        "helene.muller2"
    );
    // Saisie vide à la création : la proposition d'école, pas l'adresse.
    let nom = dashu::noms::a_la_creation_ecole(db, "", "Hélène", "Müller")
        .await
        .unwrap();
    assert_eq!(nom, Ok("helene.muller2".to_string()));
    // Saisie vide et rien à proposer : « à choisir », pas un nom refusé ni « membre ».
    for (saisie, prenom) in [("", ""), ("  ", ""), ("", "Survol")] {
        let nom = dashu::noms::a_la_creation_ecole(db, saisie, prenom, "")
            .await
            .unwrap();
        assert_eq!(nom, Err(dashu::noms::VIDE), "{saisie:?} {prenom:?}");
    }
    // Un nom pris reste un refus, au même texte qu'avant.
    let pris = dashu::noms::a_la_creation_ecole(db, "helene.muller", "", "")
        .await
        .unwrap();
    assert_eq!(pris, Err(dashu::noms::REFUS));
}
