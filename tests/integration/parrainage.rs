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
const SANS_COUPON: &str = "Tes 3 coupons sont pris.";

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
        corps.contains("Alice Martin (@alice.m) t'offre une place sur Survol"),
        "{corps}"
    );
    assert!(
        corps.contains(&format!("Il commence toujours par {base}/")),
        "{corps}"
    );
    assert!(
        corps.contains(
            "Tu reçois ce message parce que @alice.m a saisi ton adresse. Sans réponse, elle est effacée dans 14 jours."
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
async fn l_invitation_en_exemple_ne_part_qu_a_l_administrateur_et_ne_cree_rien() {
    const EXEMPLE: &str = "/settings/instance/exemple-invitation";
    let banc = banc().await;

    // Un compte ordinaire : 404, rien ne part.
    let mut bob = banc.app.logged_in(BOB).await;
    assert_eq!(bob.post(EXEMPLE, &[]).await.status, StatusCode::NOT_FOUND);
    assert!(banc.faux.messages().is_empty());

    // Sans jeton CSRF (un autre site) : refusé, rien ne part.
    let mut alice = banc.app.logged_in(ALICE).await;
    let page = alice.get("/settings/instance").await;
    assert!(page.body.contains("M'envoyer l'invitation en exemple"));
    let sans = alice.post_without_csrf(EXEMPLE, &[]).await;
    assert_eq!(sans.status, StatusCode::FORBIDDEN);
    assert!(banc.faux.messages().is_empty());

    // L'administratrice : le message part à son adresse, jamais à celle
    // qu'une requête ajouterait.
    let envoi = alice
        .post(EXEMPLE, &[("email", "autre@example.test")])
        .await;
    assert_eq!(envoi.status, StatusCode::SEE_OTHER);
    assert_eq!(envoi.location(), "/settings/instance");
    let page = alice.get("/settings/instance").await;
    assert!(
        page.body
            .contains(&format!("Invitation en exemple envoyée à {ALICE}.")),
        "{}",
        page.body
    );
    let messages = banc.faux.messages();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].a, vec![ALICE.to_string()]);
    assert_eq!(
        messages[0].entete("reply-to").as_deref(),
        Some("support@survol.dev")
    );
    assert!(messages[0].objet().starts_with("Exemple : "));
    let corps = a_plat(&messages[0].corps());
    let base = &banc.app.state.config.base_url;
    assert!(corps.contains("Camille Durand (@camille.d) t'offre une place sur Survol"));
    assert!(corps.contains("Rémi, fondateur de Survol"));
    assert!(corps.contains(&format!("{base}/static/courrier/signature.png")));
    assert!(!corps.contains("ne pas y répondre"));
    // Le lien ne mène nulle part, et aucune invitation n'a été créée.
    let lien = format!("{base}/invitation/confirmer?t=exemple");
    assert!(corps.contains(&lien), "{corps}");
    assert_eq!(
        banc.app
            .client()
            .get("/invitation/confirmer?t=exemple")
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        nombre(&banc.app, "SELECT COUNT(*) FROM invitations").await,
        0
    );

    // Un second geste tout de suite : les plafonds des autres courriels
    // valent aussi ici, et la raison s'affiche.
    alice.post(EXEMPLE, &[]).await;
    let page = alice.get("/settings/instance").await;
    assert!(
        texte(&page).contains("L'envoi a échoué : un courriel vient déjà d'être envoyé"),
        "{}",
        page.body
    );
    assert_eq!(banc.faux.messages().len(), 1);
}

#[tokio::test]
async fn les_invitations_laissent_une_part_aux_mots_de_passe_oublies() {
    let banc = banc().await;
    let mut alice = banc.app.logged_in(ALICE).await;
    let remplir = async |n: i64| {
        sqlx::query(
            "WITH RECURSIVE t(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM t WHERE i < ?1)
             INSERT INTO courrier_envois (envoye_le, destinataire) SELECT ?2, 'x' FROM t",
        )
        .bind(n)
        .bind(dashu::time::now())
        .execute(&banc.app.state.db)
        .await
        .unwrap();
    };
    // 99 courriels partis sur 250 : la dernière invitation du jour passe.
    remplir(99).await;
    inviter(&mut alice, NOUVEAU).await;
    attendre(&banc.faux, 1).await;
    // Au centième, elles s'arrêtent, avec la même réponse à l'écran.
    let page = inviter(&mut alice, "une.autre@perso.test").await;
    assert!(page.body.contains(NEUTRE), "{}", page.body);
    pas_plus_de(&banc.faux, 1).await;
    // « Mot de passe oublié » va jusqu'à 150, pas plus loin.
    remplir(49).await;
    crate::reinit::demander(&banc.app, ALICE).await;
    assert_eq!(attendre(&banc.faux, 2).await[1].a, [ALICE]);
    crate::reinit::demander(&banc.app, BOB).await;
    pas_plus_de(&banc.faux, 2).await;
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

/// Quarante invités derrière une seule adresse IP confirment sans se bloquer ;
/// des jetons inventés à la chaîne finissent freinés.
#[tokio::test]
async fn une_classe_confirme_derriere_la_meme_adresse() {
    let banc = banc().await;
    let mut c = banc.app.client();
    let csrf = csrf_de(&c.get("/login").await);
    let mut statuts = Vec::new();
    for k in 0..400 {
        let jeton = format!("{k:064x}");
        let mut form = vec![("_csrf", csrf.as_str()), ("t", jeton.as_str())];
        form.extend_from_slice(&BONS);
        statuts.push(c.post_without_csrf("/invitation/confirmer", &form).await);
    }
    for r in &statuts[..40] {
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
    let frein = statuts
        .iter()
        .find(|r| r.status == StatusCode::TOO_MANY_REQUESTS)
        .expect("les jetons inventés doivent être freinés");
    assert!(frein.body.contains("Réessaie dans 1 seconde."));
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
async fn trois_coupons_par_personne_et_aucun_pour_l_administrateur() {
    let banc = banc().await;
    let mut bob = banc.app.logged_in(BOB).await;
    let page = texte(&bob.get("/inviter").await);
    assert!(page.contains("Il te reste 3 coupons"), "{page}");
    for n in 1..=3 {
        let page = inviter(&mut bob, &format!("ami{n}@perso.test")).await;
        assert!(page.body.contains(NEUTRE), "{n} : {}", page.body);
        assert_eq!(page.body.matches(">Coupon envoyé</li>").count(), n);
        assert_eq!(page.body.matches(">Coupon libre</li>").count(), 3 - n);
    }
    // Plus de coupon : le formulaire s'en va, et la demande est refusée.
    let page = inviter(&mut bob, "ami4@perso.test").await;
    assert!(texte(&page).contains(SANS_COUPON), "{}", page.body);
    assert!(!page.body.contains("Envoyer l'invitation"));
    let recus = attendre(&banc.faux, 3).await;
    pas_plus_de(&banc.faux, 3).await;

    // Un compte créé garde le coupon ; les deux autres reviennent après 14 jours.
    confirmer(&mut banc.app.client(), &jeton_du(&recus[0]), &BONS).await;
    sqlx::query("UPDATE invitations SET expires_at = 1")
        .execute(&banc.app.state.db)
        .await
        .unwrap();
    let page = bob.get("/inviter").await;
    assert!(texte(&page).contains("Il te reste 2 coupons"));
    assert_eq!(page.body.matches(">Coupon utilisé</li>").count(), 1);

    // Alice, l'administratrice, n'a pas de coupons : elle invite sans compter.
    let mut alice = banc.app.logged_in(ALICE).await;
    for n in 5..=9 {
        let page = inviter(&mut alice, &format!("ami{n}@perso.test")).await;
        assert!(page.body.contains(NEUTRE) && !page.body.contains("class=\"coupons\""));
    }
    attendre(&banc.faux, 8).await;
}

#[tokio::test]
async fn le_petit_mot_part_dans_l_e_mail_sans_lien_et_n_est_pas_garde() {
    let banc = banc().await;
    let mut bob = banc.app.logged_in(BOB).await;
    let long = "a".repeat(101);
    for refuse in ["va sur faux-survol.dev", "appelle le 08 99 12 34 56", &long] {
        bob.get("/inviter").await;
        bob.post("/inviter", &[("email", NOUVEAU), ("mot", refuse)])
            .await;
        let page = texte(&bob.get("/inviter").await);
        assert!(page.contains("Ton petit mot : 100 caractères au plus"));
        assert!(page.contains("Il te reste 3 coupons"), "{refuse}");
    }
    bob.post(
        "/inviter",
        &[("email", NOUVEAU), ("mot", "On révise\nensemble ? <b> »")],
    )
    .await;
    let recu = attendre(&banc.faux, 1).await[0].corps();
    pas_plus_de(&banc.faux, 1).await;
    let corps = a_plat(&recu);
    assert!(
        corps.contains("Son petit mot : « On révise ensemble ? <b> »"),
        "{corps}"
    );
    let rendu = dashu::courrier::gabarits::invitation("b", "i", None, "<b>", "c", "l", 0, false);
    assert!(!rendu.html.contains("«&nbsp;<b>"), "{}", rendu.html);
    // Sans mot, rien ne le dit.
    let rendu = dashu::courrier::gabarits::invitation("b", "i", None, "", "c", "l", 0, false);
    assert!(!rendu.texte.contains("petit mot") && !rendu.html.contains("petit mot"));
}

/// Une adresse sans compte, dans l'écran d'un groupe : le bouton offre un coupon
/// et garde le groupe.
#[tokio::test]
async fn le_bouton_du_groupe_offre_un_coupon_avec_ce_groupe() {
    let banc = banc().await;
    let groupe = asso(&banc.app).await;
    let mut alice = banc.app.logged_in(ALICE).await;
    let page = alice
        .post(
            &format!("/settings/spaces/{groupe}/invitations"),
            &[("membre", NOUVEAU)],
        )
        .await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body
            .contains(&format!("Offrir un coupon à {NOUVEAU}</button>")),
        "{}",
        page.body
    );
    assert!(
        page.body
            .contains(&format!("name=\"groupe\" value=\"{groupe}\""))
    );
    inviter_dans(&mut alice, NOUVEAU, &groupe.to_string()).await;
    let corps = a_plat(&attendre(&banc.faux, 1).await[0].corps());
    assert!(corps.contains("dans « Asso du quartier »"), "{corps}");
}

#[tokio::test]
async fn deux_demandes_de_suite_n_envoient_qu_un_courriel() {
    let banc = banc().await;
    let mut alice = banc.app.logged_in(ALICE).await;
    let mut bob = banc.app.logged_in(BOB).await;
    // Même réponse pour la première et pour la deuxième, quel que soit l'invitant.
    assert!(inviter(&mut alice, NOUVEAU).await.body.contains(NEUTRE));
    assert!(inviter(&mut bob, NOUVEAU).await.body.contains(NEUTRE));
    assert!(inviter(&mut alice, NOUVEAU).await.body.contains(NEUTRE));
    attendre(&banc.faux, 1).await;
    pas_plus_de(&banc.faux, 1).await;
    // Une seule vraie adresse ; les deux autres demandes ont laissé un leurre.
    une_seule_valable(&banc.app).await;
    assert_eq!(
        nombre(&banc.app, "SELECT COUNT(*) FROM invitations").await,
        3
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

/// Attend que les envois en tâche de fond aient laissé une seule invitation valable.
async fn une_seule_valable(app: &TestApp) {
    for _ in 0..100 {
        if nombre(app, "SELECT COUNT(*) FROM invitations WHERE email != ''").await == 1 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("il reste plusieurs invitations valables, ou aucune");
}

/// Les dix minutes entre deux courriels à la même adresse sont passées.
async fn dix_minutes_plus_tard(app: &TestApp) {
    sqlx::query("UPDATE courrier_envois SET envoye_le = envoye_le - 601")
        .execute(&app.state.db)
        .await
        .unwrap();
}

async fn statut_du_lien(app: &TestApp, jeton: &str) -> StatusCode {
    app.client()
        .get(&format!("/invitation/confirmer?t={jeton}"))
        .await
        .status
}

#[tokio::test]
async fn un_seul_renvoi_les_deux_liens_marchent_et_un_seul_sert() {
    for choisi in 0..2 {
        let banc = banc().await;
        let mut alice = banc.app.logged_in(ALICE).await;
        inviter(&mut alice, NOUVEAU).await;
        attendre(&banc.faux, 1).await;
        dix_minutes_plus_tard(&banc.app).await;
        assert!(inviter(&mut alice, NOUVEAU).await.body.contains(NEUTRE));
        let recus = attendre(&banc.faux, 2).await;
        let liens = [jeton_du(&recus[0]), jeton_du(&recus[1])];
        for lien in &liens {
            assert_eq!(statut_du_lien(&banc.app, lien).await, StatusCode::OK);
        }

        // Une troisième demande, ou celle d'un autre compte : même réponse, un
        // leurre, et rien ne part, même quand le courrier l'accepterait.
        let mut bob = banc.app.logged_in(BOB).await;
        for client in [&mut alice, &mut bob] {
            dix_minutes_plus_tard(&banc.app).await;
            assert!(inviter(client, NOUVEAU).await.body.contains(NEUTRE));
        }
        pas_plus_de(&banc.faux, 2).await;
        let toutes = "SELECT COUNT(*) FROM invitations";
        let valables = "SELECT COUNT(*) FROM invitations WHERE email != ''";
        assert_eq!(nombre(&banc.app, toutes).await, 4);
        assert_eq!(nombre(&banc.app, valables).await, 2);

        // L'inscription par l'un des deux efface l'adresse partout et coupe l'autre.
        let mut filleul = banc.app.client();
        let reponse = confirmer(&mut filleul, &liens[choisi], &BONS).await;
        assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{}", reponse.body);
        assert_eq!(nombre(&banc.app, valables).await, 0);
        assert_eq!(nombre(&banc.app, toutes).await, 2);
        assert_eq!(
            statut_du_lien(&banc.app, &liens[1 - choisi]).await,
            StatusCode::NOT_FOUND
        );
    }
}

#[tokio::test]
async fn un_renvoi_qui_ne_part_pas_garde_l_ancien_lien_et_compte_quand_meme() {
    let banc = banc().await;
    let mut bob = banc.app.logged_in(BOB).await;
    inviter(&mut bob, NOUVEAU).await;
    let jeton = jeton_du(&attendre(&banc.faux, 1).await[0]);
    // Moins de dix minutes après : le courrier refuse, la réponse ne le dit pas.
    for _ in 2..=3 {
        assert!(inviter(&mut bob, NOUVEAU).await.body.contains(NEUTRE));
    }
    let page = inviter(&mut bob, NOUVEAU).await;
    assert!(texte(&page).contains(SANS_COUPON));
    pas_plus_de(&banc.faux, 1).await;
    une_seule_valable(&banc.app).await;
    assert_eq!(statut_du_lien(&banc.app, &jeton).await, StatusCode::OK);
}

#[tokio::test]
async fn un_lien_mort_aide_une_personne_invitee_et_ramene_un_compte_a_l_accueil() {
    let banc = banc().await;
    let zero = "0".repeat(64);
    let mut alice = banc.app.logged_in(ALICE).await;
    inviter(&mut alice, NOUVEAU).await;
    let jeton = jeton_du(&attendre(&banc.faux, 1).await[0]);
    let mut filleul = banc.app.client();
    confirmer(&mut filleul, &jeton, &BONS).await;

    for chemin in [
        "/invitation/confirmer",
        "/inscription/confirmer",
        "/mot-de-passe/nouveau",
    ] {
        let inconnu = format!("{chemin}?t={zero}");
        let page = banc.app.client().get(&inconnu).await;
        assert_eq!(page.status, StatusCode::NOT_FOUND);
        assert!(page.body.contains("support@survol.dev"), "{}", page.body);
        assert!(page.body.contains("href=\"/login\""), "{}", page.body);
        let page = filleul.get(&inconnu).await;
        assert_eq!(page.status, StatusCode::NOT_FOUND);
        assert!(page.body.contains("Aller à l'Accueil"), "{}", page.body);
        assert!(!page.body.contains("href=\"/login\""), "{}", page.body);
    }
    // Un lien qui a servi et un lien inventé : la même page, avec ou sans session.
    let (servi, inconnu) = (
        format!("/invitation/confirmer?t={jeton}"),
        format!("/invitation/confirmer?t={zero}"),
    );
    assert_eq!(
        filleul.get(&servi).await.body,
        filleul.get(&inconnu).await.body
    );
    assert_eq!(
        banc.app.client().get(&servi).await.body,
        banc.app.client().get(&inconnu).await.body
    );
}

#[tokio::test]
async fn une_adresse_deja_inscrite_recoit_la_meme_reponse_et_aucun_courriel() {
    let banc = banc().await;
    let mut alice = banc.app.logged_in(ALICE).await;
    let inscrite = inviter(&mut alice, BOB).await;
    let nouvelle = inviter(&mut alice, NOUVEAU).await;
    // Aucune des deux ne dit autre chose que le message neutre.
    assert!(!inscrite.body.contains("alert-error") && !nouvelle.body.contains("alert-error"));
    // Un seul courriel (NOUVEAU) ; pour BOB, un leurre sans adresse.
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
    assert_eq!(
        nombre(
            &banc.app,
            "SELECT COUNT(*) FROM invitations WHERE email = ''"
        )
        .await,
        1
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
        // Un compte Survol, pas une place dans un espace : le libellé le dit.
        assert!(menu.contains("Inviter sur Survol") && !menu.contains("Inviter quelqu'un"));
    }
}

#[tokio::test]
async fn un_compte_d_ecole_n_invite_pas_sur_survol_pendant_le_pilote() {
    let banc = banc().await;
    sqlx::query("INSERT INTO organisations (id, nom, created_at) VALUES (9, 'Lycée test', 0)")
        .execute(&banc.app.state.db)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET organisation_id = 9 WHERE email = ?")
        .bind(BOB)
        .execute(&banc.app.state.db)
        .await
        .unwrap();
    let mut bob = banc.app.logged_in(BOB).await;
    // Ni l'entrée du menu, ni la page, ni l'envoi : et rien n'est créé ni envoyé.
    assert!(
        !bob.get("/settings")
            .await
            .body
            .contains("href=\"/inviter\"")
    );
    assert_eq!(bob.get("/inviter").await.status, StatusCode::NOT_FOUND);
    let envoi = bob.post("/inviter", &[("email", NOUVEAU)]).await;
    assert_eq!(envoi.status, StatusCode::NOT_FOUND);
    pas_plus_de(&banc.faux, 0).await;
    assert_eq!(
        nombre(&banc.app, "SELECT COUNT(*) FROM invitations").await,
        0
    );
    // Un compte personnel garde le sien.
    let mut alice = banc.app.logged_in(ALICE).await;
    assert!(
        alice
            .get("/settings")
            .await
            .body
            .contains("href=\"/inviter\"")
    );
    assert_eq!(alice.get("/inviter").await.status, StatusCode::OK);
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

/// « Invitations en attente : N », tel que la page le dit (0 si absent).
fn en_attente(page: &TestResponse) -> i64 {
    page.body
        .split("Invitations en attente\u{a0}: ")
        .nth(1)
        .and_then(|reste| reste.split('.').next())
        .map_or(0, |n| n.parse().unwrap())
}

#[tokio::test]
async fn le_compteur_en_attente_ne_dit_pas_si_l_adresse_est_inscrite() {
    // Une adresse inscrite (Alice), une libre, la même encore : le même
    // compteur, un coupon pris à chaque fois, la même réponse.
    let banc = banc().await;
    let mut bob = banc.app.logged_in(BOB).await;
    for (n, adresse) in [(1, ALICE), (2, NOUVEAU), (3, NOUVEAU)] {
        let page = inviter(&mut bob, adresse).await;
        assert!(page.body.contains(NEUTRE), "{adresse}");
        assert_eq!(
            page.body.matches(">Coupon envoyé</li>").count(),
            n,
            "{adresse}"
        );
        if n < 3 {
            assert_eq!(en_attente(&page), n as i64, "{adresse}");
        }
    }
    for adresse in [ALICE, "b@perso.test"] {
        let page = inviter(&mut bob, adresse).await;
        assert!(texte(&page).contains(SANS_COUPON), "{adresse}");
    }
    attendre(&banc.faux, 1).await;
    pas_plus_de(&banc.faux, 1).await;
}

#[tokio::test]
async fn l_adresse_d_une_ecole_n_est_pas_invitee() {
    let banc = banc().await;
    sqlx::query("INSERT INTO organisations (id, nom, created_at) VALUES (9, 'Lycée test', 0)")
        .execute(&banc.app.state.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO organisation_domaines VALUES (9, 'lycee.test')")
        .execute(&banc.app.state.db)
        .await
        .unwrap();
    let mut alice = banc.app.logged_in(ALICE).await;
    let page = inviter(&mut alice, "Eleve@Lycee.test").await;
    // Même réponse qu'une adresse libre, rien ne part, le compteur monte.
    assert!(page.body.contains(NEUTRE), "{}", page.body);
    assert_eq!(en_attente(&page), 1);
    pas_plus_de(&banc.faux, 0).await;
    assert_eq!(
        nombre(
            &banc.app,
            "SELECT COUNT(*) FROM invitations WHERE email != ''"
        )
        .await,
        0
    );
    // Une invitation lancée avant que le domaine soit celui d'une école ne
    // crée pas de compte personnel (il bloquerait /rejoindre et Microsoft).
    inviter(&mut alice, "autre@college.test").await;
    let jeton = jeton_du(&attendre(&banc.faux, 1).await[0]);
    sqlx::query("INSERT INTO organisation_domaines VALUES (9, 'college.test')")
        .execute(&banc.app.state.db)
        .await
        .unwrap();
    assert_eq!(
        confirmer(&mut banc.app.client(), &jeton, &BONS)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        nombre(
            &banc.app,
            "SELECT COUNT(*) FROM users WHERE email = 'autre@college.test'"
        )
        .await,
        0
    );
}

/// Un compte né d'une invitation, connecté, et son jeton d'API.
async fn filleul(banc: &Banc) -> (Client, String) {
    let mut alice = banc.app.logged_in(ALICE).await;
    inviter(&mut alice, NOUVEAU).await;
    let jeton = jeton_du(&attendre(&banc.faux, 1).await[0]);
    let mut filleul = banc.app.client();
    let reponse = confirmer(&mut filleul, &jeton, &BONS).await;
    assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{}", reponse.body);
    filleul.get("/settings/connexions").await;
    let api = crate::mcp::create_token(&mut filleul, "essai").await;
    (filleul, api)
}

/// Le serveur redémarre paiement allumé ; le filleul garde son connecteur
/// (autorisé à la main), pour essayer l'API en lecture seule.
async fn allumer_le_paiement(mut banc: Banc, filleul: &mut Client) -> Banc {
    banc.app = banc.app.avec_paiement().await;
    filleul.suivre(&banc.app);
    dashu::registry::grant(&banc.app.state.db, NOUVEAU, "api")
        .await
        .unwrap();
    banc
}

async fn finir_l_essai(banc: &Banc) {
    sqlx::query("UPDATE users SET essai_jusqu_au = ? WHERE email = ?")
        .bind(dashu::time::now() - 1)
        .bind(NOUVEAU)
        .execute(&banc.app.state.db)
        .await
        .unwrap();
}

#[tokio::test]
async fn l_essai_dure_30_jours_et_ne_touche_que_les_comptes_invites() {
    let banc = banc().await;
    let (mut filleul, _) = filleul(&banc).await;
    let now = dashu::time::now();
    let fin: i64 = sqlx::query_scalar("SELECT essai_jusqu_au FROM users WHERE email = ?")
        .bind(NOUVEAU)
        .fetch_one(&banc.app.state.db)
        .await
        .unwrap();
    assert!((fin - now - 30 * 86_400).abs() < 60, "{fin} {now}");
    // 2 Go, comme tout le monde ; en cours d'essai, on écrit et pas de bandeau.
    let page = filleul.get("/files?dossier=espace").await.body;
    assert!(page.contains("0 o / 2 Go"), "{page}");
    assert!(!page.contains("lecture seule"));
    assert_eq!(
        filleul.post("/notes", &[]).await.status,
        StatusCode::SEE_OTHER
    );
    // Les comptes d'avant n'ont pas de date d'essai.
    assert_eq!(
        nombre(
            &banc.app,
            "SELECT COUNT(*) FROM users WHERE essai_jusqu_au IS NOT NULL"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn un_compte_invite_invite_a_son_tour_tant_que_le_paiement_est_ferme() {
    let banc = banc().await;
    let (mut filleul, _) = filleul(&banc).await;
    let page = inviter(&mut filleul, "suivante@perso.test").await;
    assert!(page.body.contains(NEUTRE), "{}", page.body);
    assert!(texte(&page).contains("Il te reste 2 coupons"));
    let jeton = jeton_du(&attendre(&banc.faux, 2).await[1]);
    confirmer(&mut banc.app.client(), &jeton, &BONS).await;
    let chaine = "SELECT COUNT(*) FROM users c JOIN users b ON c.parraine_par = b.id
                   JOIN users a ON b.parraine_par = a.id";
    assert_eq!(nombre(&banc.app, chaine).await, 1);

    // Paiement allumé : le même refus, adresse inscrite ou libre ; rien ne part.
    let banc = allumer_le_paiement(banc, &mut filleul).await;
    let refus = "Tu pourras inviter quelqu'un une fois abonné.";
    let page = filleul.get("/inviter").await;
    assert!(texte(&page).contains(refus), "{}", page.body);
    assert!(!page.body.contains("Envoyer l'invitation"));
    for adresse in [ALICE, "libre@perso.test"] {
        let page = inviter(&mut filleul, adresse).await;
        assert!(texte(&page).contains(refus), "{adresse}");
    }
    assert_eq!(
        nombre(&banc.app, "SELECT COUNT(*) FROM invitations").await,
        0
    );
    pas_plus_de(&banc.faux, 2).await;
}

#[tokio::test]
async fn l_essai_fini_le_compte_est_en_lecture_seule_mais_l_export_reste() {
    let banc = banc().await;
    let (mut filleul, api) = filleul(&banc).await;
    // Avant la fin : une note et une tâche s'écrivent.
    assert_eq!(
        filleul.post("/notes", &[]).await.status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        filleul.post("/tasks", &[("title", "Avant")]).await.status,
        StatusCode::OK
    );
    let banc = allumer_le_paiement(banc, &mut filleul).await;
    finir_l_essai(&banc).await;

    // Le bandeau, sur toute page.
    let page = filleul.get("/").await;
    assert!(
        page.body.contains(
            "Ton essai est terminé : ton compte est en lecture seule. Tu peux exporter tes données."
        ),
        "{}",
        page.body
    );
    // Lire reste possible.
    assert_eq!(
        filleul.get("/files?type=notes").await.status,
        StatusCode::OK
    );
    // Toute écriture est refusée côté serveur : site, API, connecteur.
    let avant = nombre(&banc.app, "SELECT COUNT(*) FROM notes").await;
    for (chemin, champs) in [
        ("/notes", vec![]),
        ("/tasks", vec![("title", "Après")]),
        ("/inviter", vec![("email", "x@perso.test")]),
        ("/settings/spaces", vec![("name", "Autre")]),
    ] {
        let reponse = filleul.post(chemin, &champs).await;
        assert_eq!(reponse.status, StatusCode::FORBIDDEN, "{chemin}");
        assert!(reponse.body.contains("lecture seule"), "{chemin}");
    }
    assert_eq!(nombre(&banc.app, "SELECT COUNT(*) FROM notes").await, avant);
    assert_eq!(
        nombre(
            &banc.app,
            "SELECT COUNT(*) FROM tasks WHERE title = 'Après'"
        )
        .await,
        0
    );
    let (statut, corps) = banc
        .app
        .api(
            axum::http::Method::POST,
            "/api/v1/tasks",
            Some(serde_json::json!({"title": "Par l'API", "space": "perso"})),
            Some(&api),
        )
        .await;
    assert_eq!(statut, StatusCode::FORBIDDEN, "{corps}");
    let (statut, _) = banc
        .app
        .api(axum::http::Method::GET, "/api/v1/tasks", None, Some(&api))
        .await;
    assert_eq!(statut, StatusCode::OK);
    let outil = crate::mcp::call(
        &banc.app,
        &api,
        "creer_tache",
        serde_json::json!({"title": "Par le connecteur", "space": "perso"}),
    )
    .await;
    assert_eq!(outil["isError"], true, "{outil}");
    assert!(
        outil["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("lecture seule")
    );
    assert_eq!(
        nombre(
            &banc.app,
            "SELECT COUNT(*) FROM tasks WHERE title LIKE 'Par l%'"
        )
        .await,
        0
    );
    let lecture = crate::mcp::call(&banc.app, &api, "lister_taches", serde_json::json!({})).await;
    assert_eq!(lecture["isError"], false, "{lecture}");

    // Les GET qui écrivent sont refusés aussi : le lien de Google Agenda.
    assert_eq!(
        filleul
            .get("/settings/google-calendar/connect")
            .await
            .status,
        StatusCode::FORBIDDEN
    );

    // L'export, le mot de passe et la suppression du compte restent ouverts.
    assert_eq!(
        filleul.get("/settings/donnees/export.zip").await.status,
        StatusCode::OK
    );
    let mdp = filleul
        .post(
            "/settings/password",
            &[
                ("current", MDP),
                ("password", "un autre mot de passe long"),
                ("password2", "un autre mot de passe long"),
            ],
        )
        .await;
    assert_ne!(mdp.status, StatusCode::FORBIDDEN, "{}", mdp.body);
    // Rien n'a été supprimé.
    assert_eq!(
        nombre(
            &banc.app,
            "SELECT COUNT(*) FROM users WHERE email = 'nouvelle.personne@perso.test'"
        )
        .await,
        1
    );
}

/// Paiement fermé : 31 jours après, la personne invitée écrit encore partout,
/// et rien ne lui parle d'essai. À l'ouverture, elle a 30 jours.
#[tokio::test]
async fn paiement_ferme_l_essai_ne_finit_pas_et_l_ouverture_donne_30_jours() {
    let banc = banc().await;
    let (mut filleul, api) = filleul(&banc).await;
    sqlx::query("UPDATE users SET essai_jusqu_au = ? WHERE email = ?")
        .bind(dashu::time::now() - 86_400)
        .bind(NOUVEAU)
        .execute(&banc.app.state.db)
        .await
        .unwrap();
    assert_eq!(
        filleul.post("/notes", &[]).await.status,
        StatusCode::SEE_OTHER
    );
    let (statut, corps) = banc
        .app
        .api(
            axum::http::Method::POST,
            "/api/v1/tasks",
            Some(serde_json::json!({"title": "Par l'API", "space": "perso"})),
            Some(&api),
        )
        .await;
    assert_eq!(statut, StatusCode::CREATED, "{corps}");
    let (_, moi) = banc
        .app
        .api(axum::http::Method::GET, "/api/v1/moi", None, Some(&api))
        .await;
    assert_eq!(moi["lecture_seule"], false, "{moi}");
    assert_eq!(moi["message"], serde_json::Value::Null, "{moi}");
    let outil = crate::mcp::call(
        &banc.app,
        &api,
        "creer_tache",
        serde_json::json!({"title": "Par le connecteur", "space": "perso"}),
    )
    .await;
    assert_eq!(outil["isError"], false, "{outil}");
    assert_ne!(
        filleul
            .get("/settings/google-calendar/connect")
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let accueil = filleul.get("/").await.body;
    assert!(!accueil.contains("ro-banner"), "{accueil}");
    let page = filleul.get("/settings/abonnement").await.body;
    assert!(page.contains(dashu::essai::GRATUIT), "{page}");
    assert!(!page.contains("Essai gratuit") && !page.contains("lecture seule"));

    // Le paiement s'ouvre : au moins 30 jours, dits à la personne.
    let banc = allumer_le_paiement(banc, &mut filleul).await;
    let fin = dashu::time::now() + 30 * 86_400;
    let ecart = nombre(
        &banc.app,
        &format!("SELECT abs(essai_jusqu_au - {fin}) FROM users WHERE email = '{NOUVEAU}'"),
    )
    .await;
    assert!(ecart < 60, "{ecart}");
    assert_eq!(
        filleul.post("/notes", &[]).await.status,
        StatusCode::SEE_OTHER
    );
    let page = filleul.get("/settings/abonnement").await.body;
    assert!(page.contains("Essai gratuit") && !page.contains(dashu::essai::GRATUIT));
}

/// Le courriel (texte et HTML) et la page du lien : ni 30 jours d'essai ni
/// lecture seule paiement fermé ; les phrases d'avant paiement allumé.
#[tokio::test]
async fn le_courriel_et_la_page_disent_gratuit_tant_que_le_paiement_est_ferme() {
    for paiement in [false, true] {
        let mut banc = banc().await;
        if paiement {
            banc.app = banc.app.avec_paiement().await;
        }
        let mut alice = banc.app.logged_in(ALICE).await;
        inviter(&mut alice, NOUVEAU).await;
        let jeton = jeton_du(&attendre(&banc.faux, 1).await[0]);
        let page = banc
            .app
            .client()
            .get(&format!("/invitation/confirmer?t={jeton}"))
            .await;
        let rendu =
            dashu::courrier::gabarits::invitation("b", "i", None, "", "c", "l", 0, paiement);
        for corps in [&page.body, &rendu.texte, &rendu.html] {
            assert_eq!(corps.contains(dashu::essai::GRATUIT), !paiement, "{corps}");
            assert_eq!(corps.contains("Essai gratuit de 30"), paiement, "{corps}");
            assert_eq!(corps.contains("puis lecture seule"), paiement, "{corps}");
        }
        // Le courriel parti suit la même règle.
        let parti = a_plat(&attendre(&banc.faux, 1).await[0].corps());
        assert_eq!(parti.contains("puis lecture seule"), paiement, "{parti}");
        // La phrase garde ses lignes vides autour, dans le texte brut.
        let phrase = if paiement {
            "tant que tu ne t'abonnes pas."
        } else {
            dashu::essai::GRATUIT
        };
        assert!(
            rendu
                .texte
                .contains(&format!("{phrase}\n\nPour créer ton compte")),
            "{}",
            rendu.texte
        );
    }
}

#[tokio::test]
async fn les_comptes_existants_ne_sont_jamais_en_lecture_seule() {
    let banc = banc().await;
    let mut alice = banc.app.logged_in(ALICE).await;
    let page = alice.get("/").await;
    assert!(!page.body.contains("lecture seule"));
    assert_eq!(
        alice.post("/notes", &[]).await.status,
        StatusCode::SEE_OTHER
    );
    // Même une date d'essai passée posée ailleurs ne touche que son compte.
    finir_l_essai(&banc).await;
    assert_eq!(
        alice.post("/notes", &[]).await.status,
        StatusCode::SEE_OTHER
    );
}

#[tokio::test]
async fn une_adresse_suspendue_puis_supprimee_n_accepte_pas_d_invitation() {
    let mut b = banc().await;
    b.app = b.app.avec_signalement();
    let (suspendue, autre) = ("ancien@example.test", "autre@example.test");
    crate::empreintes::suspendu_puis_parti(&b.app, suspendue, None).await;
    let mut alice = b.app.logged_in(ALICE).await;
    // Qui invite n'apprend rien.
    for adresse in [suspendue, autre] {
        assert!(texte(&inviter(&mut alice, adresse).await).contains(NEUTRE));
    }
    let messages = attendre(&b.faux, 2).await;
    let jeton = |a: &str| jeton_du(messages.iter().find(|m| m.a == [a]).unwrap());
    let comptes = "SELECT count(*) FROM users WHERE email = 'ancien@example.test'";
    let mut c = b.app.client();
    let reponse = confirmer(&mut c, &jeton(suspendue), &BONS).await;
    assert!(
        reponse
            .body
            .contains("Cette adresse ne peut pas ouvrir de compte pour le moment"),
        "{}",
        reponse.body
    );
    // La même invitation, prise avec Google.
    let db = &b.app.state.db;
    let cree = parrainage::inscrire_google(db, false, &jeton(suspendue), suspendue, "g1").await;
    assert!(!cree.unwrap());
    assert_eq!(nombre(&b.app, comptes).await, 0);
    let page = b.app.client().get("/login?e=adresse").await;
    assert!(
        page.body
            .contains("Cette adresse ne peut pas ouvrir de compte pour le moment")
    );
    let cree = parrainage::inscrire_google(db, false, &jeton(autre), autre, "g2").await;
    assert!(cree.unwrap());
}

#[tokio::test]
async fn l_invitation_acceptee_sur_un_ordinateur_partage() {
    let banc = banc().await;
    let mut alice = banc.app.logged_in(ALICE).await;
    inviter(&mut alice, NOUVEAU).await;
    let jeton = jeton_du(&attendre(&banc.faux, 1).await[0]);
    let mut c = banc.app.client();
    let champs = [&BONS[..], &[("partage", "on")]].concat();
    let reponse = confirmer(&mut c, &jeton, &champs).await;
    assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{}", reponse.body);
    crate::ordinateur_partage::verifier(&banc.app, &c, &reponse, true).await;
}

// ------------------------------------------------- « L'inviter aussi dans »

const CARTES: &str = "SELECT COUNT(*) FROM space_invitations";

/// L'« École » d'Alice, renommée : un groupe où elle peut inviter.
async fn asso(app: &TestApp) -> i64 {
    // Les espaces d'un compte naissent à sa première connexion.
    app.logged_in(ALICE).await;
    let id = app.space_id(ALICE, "ecole").await;
    sqlx::query("UPDATE spaces SET name = 'Asso du quartier' WHERE id = ?")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    id
}

async fn inviter_dans(client: &mut Client, email: &str, groupe: &str) -> TestResponse {
    client.get("/inviter").await;
    let envoi = client
        .post("/inviter", &[("email", email), ("groupe", groupe)])
        .await;
    assert_eq!(envoi.status, StatusCode::SEE_OTHER, "{}", envoi.body);
    client.get("/inviter").await
}

#[tokio::test]
async fn le_groupe_choisi_attend_sur_le_premier_accueil_sans_membre_d_office() {
    let banc = banc().await;
    let mut alice = banc.app.logged_in(ALICE).await;
    // Rien à proposer : Perso reste privé, École et Entreprise n'ont pas de vrai nom.
    let page = alice.get("/inviter").await.body;
    assert!(!page.contains("name=\"groupe\""), "{page}");
    let groupe = asso(&banc.app).await;
    let page = alice.get("/inviter").await.body;
    assert!(page.contains(&format!(
        "<option value=\"{groupe}\">Asso du quartier</option>"
    )));
    assert_eq!(page.matches("<option").count(), 2, "{page}");

    assert!(
        inviter_dans(&mut alice, NOUVEAU, &groupe.to_string())
            .await
            .body
            .contains(NEUTRE)
    );
    let recu = attendre(&banc.faux, 1).await.remove(0);
    let corps = a_plat(&recu.corps());
    assert!(
        corps.contains(
            "Alice Martin (@alice.m) t'offre une place sur Survol, dans « Asso du quartier ». Survol est un espace de travail"
        ),
        "{corps}"
    );
    assert_eq!(nombre(&banc.app, CARTES).await, 0);

    let mut filleul = banc.app.client();
    let reponse = confirmer(&mut filleul, &jeton_du(&recu), &BONS).await;
    assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{}", reponse.body);
    // Les guillemets de la carte portent des espaces insécables.
    let accueil = a_plat(&texte(&filleul.get("/").await));
    assert!(
        accueil.contains("Alice Martin t'invite dans « Asso du quartier »"),
        "{accueil}"
    );
    let membres = "SELECT COUNT(*) FROM space_members";
    assert_eq!(nombre(&banc.app, membres).await, 0);
    let carte = nombre(&banc.app, "SELECT id FROM space_invitations").await;
    filleul
        .post(&format!("/settings/invitations/{carte}/accept?next=/"), &[])
        .await;
    assert_eq!(nombre(&banc.app, membres).await, 1);
}

#[tokio::test]
async fn sans_groupe_l_e_mail_et_le_compte_ne_changent_pas() {
    let banc = banc().await;
    asso(&banc.app).await;
    let mut alice = banc.app.logged_in(ALICE).await;
    inviter_dans(&mut alice, NOUVEAU, "").await;
    let recu = attendre(&banc.faux, 1).await.remove(0);
    let corps = a_plat(&recu.corps());
    assert!(
        corps.contains("t'offre une place sur Survol, un espace de travail tout-en-un"),
        "{corps}"
    );
    assert!(!corps.contains("Asso du quartier"));
    confirmer(&mut banc.app.client(), &jeton_du(&recu), &BONS).await;
    assert_eq!(nombre(&banc.app, CARTES).await, 0);
}

/// Le droit d'inviter, perdu entre l'envoi et la création : le compte naît
/// normalement, sans la carte.
#[tokio::test]
async fn un_droit_perdu_entre_temps_cree_le_compte_sans_la_carte() {
    for perte in [
        "UPDATE spaces SET archived_at = 1 WHERE name = 'Asso du quartier'",
        "UPDATE spaces SET deleted_at = 1 WHERE name = 'Asso du quartier'",
        "DELETE FROM spaces WHERE name = 'Asso du quartier'",
        // Le groupe est passé à quelqu'un d'autre ; Alice n'y est plus.
        "UPDATE spaces SET slug = 'asso', user_id = (SELECT id FROM users WHERE email = 'bob@example.test')
          WHERE name = 'Asso du quartier'",
        "UPDATE users SET suspended_at = 1 WHERE email = 'alice@example.test'",
        "DELETE FROM allowed_emails WHERE email = 'alice@example.test'",
        // Paiement ouvert, son abonnement est fini : elle n'invite plus sur Survol non plus.
        "UPDATE users SET essai_jusqu_au = 1 WHERE email = 'alice@example.test'",
    ] {
        let mut banc = banc().await;
        let groupe = asso(&banc.app).await;
        let mut alice = banc.app.logged_in(ALICE).await;
        inviter_dans(&mut alice, NOUVEAU, &groupe.to_string()).await;
        let jeton = jeton_du(&attendre(&banc.faux, 1).await[0]);
        let fait = sqlx::query(perte).execute(&banc.app.state.db).await;
        assert_eq!(fait.unwrap().rows_affected(), 1, "{perte}");
        if perte.contains("essai_jusqu_au") {
            banc.app = banc.app.avec_paiement().await;
        }

        let mut filleul = banc.app.client();
        let reponse = confirmer(&mut filleul, &jeton, &BONS).await;
        assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{perte}");
        assert_eq!(filleul.get("/").await.status, StatusCode::OK, "{perte}");
        assert_eq!(nombre(&banc.app, CARTES).await, 0, "{perte}");
    }
}

#[tokio::test]
async fn seuls_les_groupes_ou_l_on_peut_inviter_sont_acceptes() {
    let banc = banc().await;
    let app = &banc.app;
    let mut alice = app.logged_in(ALICE).await;
    app.logged_in(BOB).await;
    // Celui de Bob, qu'elle a rejoint : seul son propriétaire y invite.
    app.share_space(BOB, "ecole", ALICE).await;
    let archive = asso(app).await;
    sqlx::query("UPDATE spaces SET archived_at = 1 WHERE id = ?")
        .bind(archive)
        .execute(&app.state.db)
        .await
        .unwrap();
    for groupe in [
        app.space_id(BOB, "ecole").await.to_string(),
        app.space_id(BOB, "entreprise").await.to_string(),
        app.space_id(ALICE, "perso").await.to_string(),
        app.space_id(ALICE, "entreprise").await.to_string(),
        archive.to_string(),
        "999999".into(),
        "x".into(),
    ] {
        // Le refus ne dépend pas de l'adresse.
        for email in [NOUVEAU, BOB] {
            let page = texte(&inviter_dans(&mut alice, email, &groupe).await);
            assert!(
                page.contains("Tu ne peux pas inviter dans ce groupe"),
                "{groupe} {email}"
            );
        }
    }
    assert_eq!(nombre(app, "SELECT COUNT(*) FROM invitations").await, 0);
    pas_plus_de(&banc.faux, 0).await;
}

#[tokio::test]
async fn avec_un_groupe_la_reponse_ne_dit_toujours_pas_qui_a_un_compte() {
    let banc = banc().await;
    let groupe = asso(&banc.app).await.to_string();
    let mut alice = banc.app.logged_in(ALICE).await;
    let membres = format!("/settings/spaces/{groupe}/members");
    let sans_jeton = |page: TestResponse| {
        let csrf = csrf_de(&page);
        page.body.replace(&csrf, "")
    };
    let avant = sans_jeton(alice.get(&membres).await);
    for email in [BOB, NOUVEAU] {
        let page = inviter_dans(&mut alice, email, &groupe).await;
        assert!(page.body.contains(NEUTRE) && !page.body.contains("alert-error"));
        // La page du groupe ne bouge pas non plus.
        assert_eq!(sans_jeton(alice.get(&membres).await), avant, "{email}");
    }
    let recus = attendre(&banc.faux, 1).await;
    pas_plus_de(&banc.faux, 1).await;
    assert_eq!(recus[0].a, [NOUVEAU]);
    assert_eq!(nombre(&banc.app, CARTES).await, 0);

    // Chacune a compté dans le plafond des invitations à un groupe ; atteint,
    // il se dit de la même façon pour les deux adresses.
    let essais = "SELECT COUNT(*) FROM recherches_tentees";
    assert_eq!(nombre(&banc.app, essais).await, 2);
    sqlx::query(
        "WITH RECURSIVE t(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM t WHERE i < 58)
         INSERT INTO recherches_tentees (user_id, at) SELECT ?, ? FROM t",
    )
    .bind(banc.app.user_id(ALICE).await)
    .bind(dashu::time::now())
    .execute(&banc.app.state.db)
    .await
    .unwrap();
    for email in [BOB, "une.autre@perso.test"] {
        let page = texte(&inviter_dans(&mut alice, email, &groupe).await);
        assert!(page.contains("Beaucoup de recherches"), "{email}");
    }
    let lignes = "SELECT COUNT(*) FROM invitations";
    assert_eq!(nombre(&banc.app, lignes).await, 2);
}

#[tokio::test]
async fn un_renvoi_garde_le_groupe_tant_qu_on_peut_y_inviter() {
    for (choisi, archive) in [(0, false), (1, false), (1, true)] {
        let banc = banc().await;
        let groupe = asso(&banc.app).await;
        let mut alice = banc.app.logged_in(ALICE).await;
        inviter_dans(&mut alice, NOUVEAU, &groupe.to_string()).await;
        attendre(&banc.faux, 1).await;
        dix_minutes_plus_tard(&banc.app).await;
        if archive {
            sqlx::query("UPDATE spaces SET archived_at = 1 WHERE id = ?")
                .bind(groupe)
                .execute(&banc.app.state.db)
                .await
                .unwrap();
        }
        assert!(inviter(&mut alice, NOUVEAU).await.body.contains(NEUTRE));
        let recus = attendre(&banc.faux, 2).await;
        assert_eq!(
            a_plat(&recus[1].corps()).contains("dans « Asso du quartier »"),
            !archive
        );
        let jeton = jeton_du(&recus[choisi]);
        let reponse = confirmer(&mut banc.app.client(), &jeton, &BONS).await;
        assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{}", reponse.body);
        assert_eq!(nombre(&banc.app, CARTES).await, i64::from(!archive));
    }
}

#[tokio::test]
async fn avec_google_la_carte_suit_la_seule_adresse_invitee() {
    let banc = banc().await;
    let groupe = asso(&banc.app).await;
    let mut alice = banc.app.logged_in(ALICE).await;
    inviter_dans(&mut alice, NOUVEAU, &groupe.to_string()).await;
    let jeton = jeton_du(&attendre(&banc.faux, 1).await[0]);
    let db = &banc.app.state.db;
    let autre = parrainage::inscrire_google(db, false, &jeton, "autre@perso.test", "g1").await;
    assert!(!autre.unwrap());
    assert_eq!(nombre(&banc.app, CARTES).await, 0);
    let bonne = parrainage::inscrire_google(db, false, &jeton, NOUVEAU, "g2").await;
    assert!(bonne.unwrap());
    let carte: (i64, i64, i64) =
        sqlx::query_as("SELECT space_id, user_id, invited_by FROM space_invitations")
            .fetch_one(db)
            .await
            .unwrap();
    let (user, alice) = (
        banc.app.user_id(NOUVEAU).await,
        banc.app.user_id(ALICE).await,
    );
    assert_eq!(carte, (groupe, user, alice));
}

#[tokio::test]
async fn un_renvoi_vers_un_autre_groupe_change_les_deux_liens() {
    for choisi in 0..2 {
        let banc = banc().await;
        let premier = asso(&banc.app).await;
        let second = banc.app.space_id(ALICE, "entreprise").await;
        sqlx::query("UPDATE spaces SET name = 'Fanfare' WHERE id = ?")
            .bind(second)
            .execute(&banc.app.state.db)
            .await
            .unwrap();
        let mut alice = banc.app.logged_in(ALICE).await;
        // Une autre personne, invitée dans le premier : la sienne ne bouge pas.
        inviter_dans(&mut alice, "ami@perso.test", &premier.to_string()).await;
        attendre(&banc.faux, 1).await;
        inviter_dans(&mut alice, NOUVEAU, &premier.to_string()).await;
        attendre(&banc.faux, 2).await;
        dix_minutes_plus_tard(&banc.app).await;
        inviter_dans(&mut alice, NOUVEAU, &second.to_string()).await;
        let recus = attendre(&banc.faux, 3).await;
        assert!(a_plat(&recus[2].corps()).contains("dans « Fanfare »"));
        let jeton = jeton_du(&recus[1 + choisi]);
        let reponse = confirmer(&mut banc.app.client(), &jeton, &BONS).await;
        assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{}", reponse.body);
        assert_eq!(nombre(&banc.app, CARTES).await, 1);
        let groupe = nombre(&banc.app, "SELECT space_id FROM space_invitations").await;
        assert_eq!(groupe, second);
        // L'inscription efface aussi le groupe de l'autre lien.
        let restes = "SELECT COUNT(*) FROM invitations WHERE space_id IS NOT NULL";
        assert_eq!(nombre(&banc.app, restes).await, 1);
        let reste = nombre(
            &banc.app,
            "SELECT space_id FROM invitations WHERE email = 'ami@perso.test'",
        )
        .await;
        assert_eq!(reste, premier);
    }
}

#[tokio::test]
async fn deux_inscriptions_simultanees_font_un_compte_et_une_carte() {
    let banc = banc().await;
    let groupe = asso(&banc.app).await;
    let mut alice = banc.app.logged_in(ALICE).await;
    inviter_dans(&mut alice, NOUVEAU, &groupe.to_string()).await;
    let jeton = jeton_du(&attendre(&banc.faux, 1).await[0]);
    let (mut a, mut b) = (banc.app.client(), banc.app.client());
    let (a, b) = tokio::join!(
        confirmer(&mut a, &jeton, &BONS),
        confirmer(&mut b, &jeton, &BONS)
    );
    let creees = [&a, &b]
        .iter()
        .filter(|r| r.status == StatusCode::SEE_OTHER)
        .count();
    assert_eq!(creees, 1, "{} {}", a.status, b.status);
    assert_eq!(nombre(&banc.app, CARTES).await, 1);
    let comptes = "SELECT COUNT(*) FROM users WHERE email = 'nouvelle.personne@perso.test'";
    assert_eq!(nombre(&banc.app, comptes).await, 1);
}

#[tokio::test]
async fn une_adresse_inscrite_autrement_avant_le_lien_n_a_pas_de_carte() {
    let banc = banc().await;
    let groupe = asso(&banc.app).await;
    let mut alice = banc.app.logged_in(ALICE).await;
    inviter_dans(&mut alice, NOUVEAU, &groupe.to_string()).await;
    let jeton = jeton_du(&attendre(&banc.faux, 1).await[0]);
    banc.app.add_user(NOUVEAU).await;
    let reponse = confirmer(&mut banc.app.client(), &jeton, &BONS).await;
    assert!(
        texte(&reponse).contains("Ce compte existe déjà"),
        "{}",
        reponse.body
    );
    let db = &banc.app.state.db;
    let google = parrainage::inscrire_google(db, false, &jeton, NOUVEAU, "g1").await;
    assert!(!google.unwrap());
    assert_eq!(nombre(&banc.app, CARTES).await, 0);
    // Le ménage efface l'adresse et le groupe ; le lien meurt.
    parrainage::purger(db, dashu::time::now()).await.unwrap();
    let vides = "SELECT COUNT(*) FROM invitations WHERE email = '' AND space_id IS NULL";
    assert_eq!(nombre(&banc.app, vides).await, 1);
    assert_eq!(
        statut_du_lien(&banc.app, &jeton).await,
        StatusCode::NOT_FOUND
    );
}

/// Une carte déjà posée suit la règle de toutes les invitations à un espace :
/// l'archivage ou la suspension ne la retirent pas, et n'enlèvent rien au compte.
#[tokio::test]
async fn un_droit_perdu_apres_la_creation_ne_touche_pas_le_compte() {
    for perte in [
        "UPDATE spaces SET archived_at = 1 WHERE name = 'Asso du quartier'",
        "UPDATE users SET suspended_at = 1 WHERE email = 'alice@example.test'",
    ] {
        let banc = banc().await;
        let groupe = asso(&banc.app).await;
        let mut alice = banc.app.logged_in(ALICE).await;
        inviter_dans(&mut alice, NOUVEAU, &groupe.to_string()).await;
        let jeton = jeton_du(&attendre(&banc.faux, 1).await[0]);
        let mut filleul = banc.app.client();
        confirmer(&mut filleul, &jeton, &BONS).await;
        let fait = sqlx::query(perte).execute(&banc.app.state.db).await;
        assert_eq!(fait.unwrap().rows_affected(), 1, "{perte}");
        assert_eq!(filleul.get("/").await.status, StatusCode::OK, "{perte}");
        assert_eq!(nombre(&banc.app, CARTES).await, 1, "{perte}");
        let membres = "SELECT COUNT(*) FROM space_members";
        assert_eq!(nombre(&banc.app, membres).await, 0, "{perte}");
        // Refuser marche toujours.
        let carte = nombre(&banc.app, "SELECT id FROM space_invitations").await;
        filleul
            .post(
                &format!("/settings/invitations/{carte}/decline?next=/"),
                &[],
            )
            .await;
        assert_eq!(nombre(&banc.app, CARTES).await, 0, "{perte}");
    }
}
