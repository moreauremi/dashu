//! Inviter quelqu'un (src/parrainage.rs) : le courriel part par le faux serveur
//! SMTP, le lien crée un compte personnel lié au parrain, une seule fois et
//! pour la seule adresse invitée ; les plafonds ; la même réponse pour une
//! adresse déjà inscrite.

use axum::http::StatusCode;
use dashu::parrainage;

use crate::common::smtp::FauxSmtp;
use crate::common::{ALICE, BOB, Client, TestApp, TestResponse};
use crate::rejoindre::{attendre, csrf_de, jeton_du, pas_plus_de};

const NOUVEAU: &str = "nouvelle.personne@perso.test";
const MDP: &str = "un mot de passe assez long";
const BONS: [(&str, &str); 4] = [
    ("password", MDP),
    ("password2", MDP),
    ("adulte", "on"),
    ("cgu", "on"),
];
const NEUTRE: &str = "Si cette adresse peut être invitée, un e-mail vient de partir.";

struct Banc {
    app: TestApp,
    faux: FauxSmtp,
}

/// Installation par l'assistant (adresses en base), Alice et Bob, un faux relais.
async fn banc() -> Banc {
    let faux = FauxSmtp::demarrer().await;
    let app = TestApp::pilote(faux.config()).await;
    sqlx::query(
        "UPDATE users SET first_name = 'Alice', last_name = 'Martin', username = 'alice.m'
          WHERE email = ?",
    )
    .bind(ALICE)
    .execute(&app.state.db)
    .await
    .unwrap();
    Banc { app, faux }
}

async fn nombre(app: &TestApp, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Le formulaire « Inviter quelqu'un », puis la page où atterrit la réponse
/// (le message est dans la page, pas dans le statut).
async fn inviter(client: &mut Client, email: &str) -> TestResponse {
    client.get("/inviter").await;
    let envoi = client.post("/inviter", &[("email", email)]).await;
    assert_eq!(envoi.status, StatusCode::SEE_OTHER, "{}", envoi.body);
    assert_eq!(envoi.location(), "/inviter");
    client.get("/inviter").await
}

/// Le texte d'une page : l'apostrophe y est échappée (`&#39;`) par le gabarit.
fn texte(page: &TestResponse) -> String {
    page.body.replace("&#39;", "'")
}

/// Le texte d'un message sur une seule ligne (les retours à la ligne du texte
/// brut ne comptent pas).
fn a_plat(texte: &str) -> String {
    texte.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Ouvre la page du lien puis envoie le formulaire (un navigateur neuf).
async fn confirmer(navigateur: &mut Client, jeton: &str, champs: &[(&str, &str)]) -> TestResponse {
    let page = navigateur
        .get(&format!("/invitation/confirmer?t={jeton}"))
        .await;
    if page.status != StatusCode::OK {
        return page;
    }
    let csrf = csrf_de(&page);
    let mut form = vec![("_csrf", csrf.as_str()), ("t", jeton)];
    form.extend_from_slice(champs);
    navigateur
        .post_without_csrf("/invitation/confirmer", &form)
        .await
}

#[tokio::test]
async fn l_envoi_part_vers_la_bonne_adresse_avec_le_lien() {
    let banc = banc().await;
    let mut alice = banc.app.logged_in(ALICE).await;
    let page = inviter(&mut alice, "Nouvelle.Personne+pub@perso.test").await;
    assert!(page.body.contains(NEUTRE), "{}", page.body);

    let messages = attendre(&banc.faux, 1).await;
    // L'adresse est celle de la saisie, sans alias, en minuscules.
    assert_eq!(messages[0].a, vec![NOUVEAU.to_string()]);
    let corps = a_plat(&messages[0].corps());
    let jeton = jeton_du(&messages[0]);
    let base = &banc.app.state.config.base_url;
    assert!(
        corps.contains(&format!("{base}/invitation/confirmer?t={jeton}")),
        "{corps}"
    );
    assert!(
        corps.contains("Alice Martin (@alice.m) t'invite sur Survol"),
        "{corps}"
    );
    assert!(
        corps.contains(&format!("Il commence toujours par {base}/")),
        "{corps}"
    );
    assert!(
        corps.contains(
            "Tu reçois ce message une seule fois parce que @alice.m a saisi ton adresse. Sans réponse, elle est effacée dans 14 jours."
        ),
        "{corps}"
    );
    // Le jeton n'est pas en base : seulement son empreinte.
    assert_eq!(
        nombre(
            &banc.app,
            &format!("SELECT COUNT(*) FROM invitations WHERE token_hash = '{jeton}'")
        )
        .await,
        0
    );
    assert_eq!(
        nombre(&banc.app, "SELECT COUNT(*) FROM invitations").await,
        1
    );
}

#[tokio::test]
async fn le_lien_cree_un_compte_personnel_lie_au_parrain_et_le_compteur_suit() {
    let banc = banc().await;
    let mut alice = banc.app.logged_in(ALICE).await;
    // Rien n'est affiché tant que personne n'a accepté.
    assert!(
        !alice
            .get("/settings/compte")
            .await
            .body
            .contains("Tu as parrainé")
    );

    inviter(&mut alice, NOUVEAU).await;
    let jeton = jeton_du(&attendre(&banc.faux, 1).await[0]);

    // Même si l'adresse n'était pas autorisée avant : le jeton l'autorise.
    assert_eq!(
        nombre(
            &banc.app,
            "SELECT COUNT(*) FROM allowed_emails WHERE email = 'nouvelle.personne@perso.test'"
        )
        .await,
        0
    );
    let mut filleul = banc.app.client();
    let reponse = confirmer(&mut filleul, &jeton, &BONS).await;
    assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{}", reponse.body);

    let (organisation, parrain): (Option<i64>, Option<i64>) =
        sqlx::query_as("SELECT organisation_id, parraine_par FROM users WHERE email = ?")
            .bind(NOUVEAU)
            .fetch_one(&banc.app.state.db)
            .await
            .unwrap();
    assert_eq!(
        organisation, None,
        "un compte personnel, pas un compte d'école"
    );
    assert_eq!(parrain, Some(banc.app.user_id(ALICE).await));
    // La ligne de l'invitation disparaît avec l'usage, adresse comprise.
    assert_eq!(
        nombre(&banc.app, "SELECT COUNT(*) FROM invitations").await,
        0
    );
    // Le compte se connecte ensuite avec son mot de passe.
    let mut retour = banc.app.client();
    assert_eq!(
        retour.login(NOUVEAU, MDP).await.status,
        StatusCode::SEE_OTHER
    );

    // Alice, et elle seule, voit le compteur.
    let profil = alice.get("/settings/compte").await.body;
    assert!(profil.contains("Tu as parrainé 1 personne."), "{profil}");
    let mut bob = banc.app.logged_in(BOB).await;
    assert!(
        !bob.get("/settings/compte")
            .await
            .body
            .contains("Tu as parrainé")
    );
    assert!(!bob.get("/settings").await.body.contains("alice.m"));
}

#[tokio::test]
async fn le_lien_ne_marche_qu_une_fois_et_que_pour_son_adresse() {
    let banc = banc().await;
    let mut alice = banc.app.logged_in(ALICE).await;
    inviter(&mut alice, NOUVEAU).await;
    let jeton = jeton_du(&attendre(&banc.faux, 1).await[0]);

    // Une autre adresse dans le formulaire ne change rien : le compte naît à
    // l'adresse de l'invitation.
    let mut a = banc.app.client();
    let reponse = confirmer(
        &mut a,
        &jeton,
        &[
            BONS[0],
            BONS[1],
            BONS[2],
            BONS[3],
            ("email", "pirate@perso.test"),
        ],
    )
    .await;
    assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{}", reponse.body);
    assert_eq!(
        nombre(
            &banc.app,
            "SELECT COUNT(*) FROM users WHERE email = 'pirate@perso.test'"
        )
        .await,
        0
    );
    assert_eq!(
        nombre(
            &banc.app,
            "SELECT COUNT(*) FROM users WHERE email = 'nouvelle.personne@perso.test'"
        )
        .await,
        1
    );

    // Deuxième usage : la page et l'envoi donnent la même 404.
    let mut b = banc.app.client();
    assert_eq!(
        confirmer(&mut b, &jeton, &BONS).await.status,
        StatusCode::NOT_FOUND
    );
    let mut c = banc.app.client();
    let csrf = csrf_de(&c.get("/login").await);
    let mut form = vec![("_csrf", csrf.as_str()), ("t", jeton.as_str())];
    form.extend_from_slice(&BONS);
    assert_eq!(
        c.post_without_csrf("/invitation/confirmer", &form)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    // Un jeton inventé : la même 404.
    assert_eq!(
        banc.app
            .client()
            .get(&format!("/invitation/confirmer?t={}", "0".repeat(64)))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn le_lien_expire_et_le_menage_efface_l_adresse() {
    let banc = banc().await;
    let mut alice = banc.app.logged_in(ALICE).await;
    inviter(&mut alice, NOUVEAU).await;
    let jeton = jeton_du(&attendre(&banc.faux, 1).await[0]);

    // Valable avant 14 jours, mort après.
    let now = dashu::time::now();
    let page = banc
        .app
        .client()
        .get(&format!("/invitation/confirmer?t={jeton}"))
        .await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains(NOUVEAU));
    sqlx::query("UPDATE invitations SET expires_at = ?")
        .bind(now - 1)
        .execute(&banc.app.state.db)
        .await
        .unwrap();
    assert_eq!(
        banc.app
            .client()
            .get(&format!("/invitation/confirmer?t={jeton}"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let mut b = banc.app.client();
    assert_eq!(
        confirmer(&mut b, &jeton, &BONS).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        nombre(
            &banc.app,
            "SELECT COUNT(*) FROM users WHERE email = 'nouvelle.personne@perso.test'"
        )
        .await,
        0
    );
    // Le ménage horaire efface la ligne, donc l'adresse.
    assert_eq!(
        parrainage::purger(&banc.app.state.db, now).await.unwrap(),
        1
    );
    assert_eq!(
        nombre(&banc.app, "SELECT COUNT(*) FROM invitations").await,
        0
    );
}

#[tokio::test]
async fn cinq_par_jour_et_vingt_en_attente() {
    let banc = banc().await;
    let mut alice = banc.app.logged_in(ALICE).await;
    for n in 1..=5 {
        let page = inviter(&mut alice, &format!("ami{n}@perso.test")).await;
        assert!(page.body.contains(NEUTRE), "{n} : {}", page.body);
    }
    let page = inviter(&mut alice, "ami6@perso.test").await;
    assert!(texte(&page).contains("Tu as déjà lancé 5 invitations aujourd'hui"));
    attendre(&banc.faux, 5).await;
    pas_plus_de(&banc.faux, 5).await;

    // Vingt en attente : les anciennes ne comptent plus dans « par jour »,
    // mais attendent encore. Alice a déjà 5 lignes ; on en ajoute 15 anciennes.
    let now = dashu::time::now();
    let id = banc.app.user_id(ALICE).await;
    for n in 0..15 {
        sqlx::query(
            "INSERT INTO invitations (token_hash, invitant_id, email, created_at, expires_at)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(format!("{n:064}"))
        .bind(id)
        .bind(format!("ancien{n}@perso.test"))
        .bind(now - 3 * 86_400)
        .bind(now + 11 * 86_400)
        .execute(&banc.app.state.db)
        .await
        .unwrap();
    }
    sqlx::query("UPDATE invitations SET created_at = ? WHERE email LIKE 'ami%'")
        .bind(now - 2 * 86_400)
        .execute(&banc.app.state.db)
        .await
        .unwrap();
    let page = inviter(&mut alice, "ami7@perso.test").await;
    assert!(
        page.body
            .contains("Tu as 20 invitations qui attendent une réponse"),
        "{}",
        page.body
    );
    // Les plafonds sont ceux d'un compte : Bob invite sans gêne.
    let mut bob = banc.app.logged_in(BOB).await;
    assert!(
        inviter(&mut bob, "ami7@perso.test")
            .await
            .body
            .contains(NEUTRE)
    );
}

#[tokio::test]
async fn jamais_deux_invitations_a_la_meme_adresse_en_14_jours() {
    let banc = banc().await;
    let mut alice = banc.app.logged_in(ALICE).await;
    let mut bob = banc.app.logged_in(BOB).await;
    // Même réponse pour la première et pour la deuxième, quel que soit l'invitant.
    assert!(inviter(&mut alice, NOUVEAU).await.body.contains(NEUTRE));
    assert!(inviter(&mut bob, NOUVEAU).await.body.contains(NEUTRE));
    assert!(inviter(&mut alice, NOUVEAU).await.body.contains(NEUTRE));
    attendre(&banc.faux, 1).await;
    pas_plus_de(&banc.faux, 1).await;
    assert_eq!(
        nombre(&banc.app, "SELECT COUNT(*) FROM invitations").await,
        1
    );

    // Passés les 14 jours (la ligne est expirée), on peut réinviter.
    sqlx::query("UPDATE invitations SET expires_at = 1, created_at = 1")
        .execute(&banc.app.state.db)
        .await
        .unwrap();
    // Le plafond d'envoi par adresse (1 par 10 minutes) est celui du courrier.
    sqlx::query("DELETE FROM courrier_envois")
        .execute(&banc.app.state.db)
        .await
        .unwrap();
    assert!(inviter(&mut bob, NOUVEAU).await.body.contains(NEUTRE));
    attendre(&banc.faux, 2).await;
}

#[tokio::test]
async fn une_adresse_deja_inscrite_recoit_la_meme_reponse_et_aucun_courriel() {
    let banc = banc().await;
    let mut alice = banc.app.logged_in(ALICE).await;
    let inscrite = inviter(&mut alice, BOB).await;
    let nouvelle = inviter(&mut alice, NOUVEAU).await;
    // Aucune des deux ne dit autre chose que le message neutre.
    assert!(!inscrite.body.contains("alert-error") && !nouvelle.body.contains("alert-error"));
    // Un seul courriel (NOUVEAU), aucune ligne pour BOB.
    let messages = attendre(&banc.faux, 1).await;
    pas_plus_de(&banc.faux, 1).await;
    assert_eq!(messages[0].a, vec![NOUVEAU.to_string()]);
    assert_eq!(
        nombre(
            &banc.app,
            "SELECT COUNT(*) FROM invitations WHERE email = 'bob@example.test'"
        )
        .await,
        0
    );
    // Une adresse invalide se dit : elle ne dépend pas de ce que sait le serveur.
    let page = inviter(&mut alice, "pas une adresse").await;
    assert!(texte(&page).contains("Cette adresse e-mail n'est pas valable."));
}

#[tokio::test]
async fn la_page_est_refusee_sans_session_et_le_csrf_est_exige() {
    let banc = banc().await;
    let mut anonyme = banc.app.client();
    assert_ne!(anonyme.get("/inviter").await.status, StatusCode::OK);
    anonyme.post("/inviter", &[("email", NOUVEAU)]).await;
    assert_eq!(
        nombre(&banc.app, "SELECT COUNT(*) FROM invitations").await,
        0
    );
    pas_plus_de(&banc.faux, 0).await;

    // Connecté, sans jeton CSRF : refusé, et rien ne part.
    let mut alice = banc.app.logged_in(ALICE).await;
    alice.get("/inviter").await;
    let reponse = alice
        .post_without_csrf("/inviter", &[("email", NOUVEAU)])
        .await;
    assert_eq!(reponse.status, StatusCode::FORBIDDEN);
    pas_plus_de(&banc.faux, 0).await;
    assert_eq!(
        nombre(&banc.app, "SELECT COUNT(*) FROM invitations").await,
        0
    );
    // Le formulaire porte son jeton.
    let page = alice.get("/inviter").await;
    assert!(page.body.contains("name=\"_csrf\""));
    assert!(page.body.contains("Envoyer l'invitation"));
}

#[tokio::test]
async fn l_entree_est_dans_le_menu_de_tout_le_monde() {
    let banc = banc().await;
    for email in [ALICE, BOB] {
        let mut client = banc.app.logged_in(email).await;
        let menu = client.get("/settings").await.body;
        assert!(menu.contains("href=\"/inviter\""), "{email}");
        assert!(menu.contains("Inviter quelqu'un"));
    }
}

#[tokio::test]
async fn si_le_parrain_supprime_son_compte_le_filleul_garde_le_sien() {
    let banc = banc().await;
    let mut alice = banc.app.logged_in(ALICE).await;
    inviter(&mut alice, NOUVEAU).await;
    let jeton = jeton_du(&attendre(&banc.faux, 1).await[0]);
    let mut filleul = banc.app.client();
    confirmer(&mut filleul, &jeton, &BONS).await;
    inviter(&mut alice, "autre@perso.test").await;

    let id = banc.app.user_id(ALICE).await;
    sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(id)
        .execute(&banc.app.state.db)
        .await
        .unwrap();
    let parrain: Option<i64> = sqlx::query_scalar("SELECT parraine_par FROM users WHERE email = ?")
        .bind(NOUVEAU)
        .fetch_one(&banc.app.state.db)
        .await
        .unwrap();
    assert_eq!(parrain, None);
    // Ses invitations en attente partent avec lui.
    assert_eq!(
        nombre(&banc.app, "SELECT COUNT(*) FROM invitations").await,
        0
    );
}

#[tokio::test]
async fn une_liste_d_adresses_fixee_par_l_environnement_ferme_les_invitations() {
    // `TestApp::new` : ALLOWED_EMAILS vient de l'environnement, le compte créé
    // ne pourrait pas se connecter (comme pour le lien d'une école).
    let faux = FauxSmtp::demarrer().await;
    let app = TestApp::with_smtp(faux.config()).await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/inviter").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body
            .contains("Les inscriptions ne sont pas ouvertes sur ce serveur.")
    );
    assert!(!page.body.contains("Envoyer l'invitation"));
    alice.post("/inviter", &[("email", NOUVEAU)]).await;
    pas_plus_de(&faux, 0).await;
    assert_eq!(nombre(&app, "SELECT COUNT(*) FROM invitations").await, 0);
}
