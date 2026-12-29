//! Inscription par le lien d'une école (spec du pilote v3, § 8) : le courriel
//! de vérification part par le faux serveur SMTP, `GET` vérifie et `POST`
//! consomme, le compte naît comme `organisations::creer`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::http::StatusCode;
use dashu::organisations::{self, Refusees};

use crate::common::smtp::{FauxSmtp, Recu};
use crate::common::{ALICE, Client, TestApp, TestResponse, between};

const MDP: &str = "un mot de passe assez long";
const ADMIN_A: &str = "direction@ecole-a.test";
const ADMIN_B: &str = "direction@ecole-b.test";
/// Mot de passe et cases cochées.
const BONS: [(&str, &str); 3] = [("password", MDP), ("adulte", "on"), ("cgu", "on")];

struct Pilote {
    app: TestApp,
    faux: FauxSmtp,
    /// L'école A : son numéro et son lien (en clair).
    a: i64,
    lien_a: String,
}

/// Installation avec Alice (administratrice) et Bob, un faux relais SMTP, et
/// l'école A (domaine `ecole-a.test`) avec son lien.
async fn pilote() -> Pilote {
    let faux = FauxSmtp::demarrer().await;
    pilote_avec(faux, |_| {}).await
}

async fn pilote_avec(
    faux: FauxSmtp,
    reglage: impl FnOnce(&mut dashu::config::SmtpConfig),
) -> Pilote {
    let mut smtp = faux.config();
    reglage(&mut smtp);
    let app = TestApp::pilote(smtp).await;
    let (a, lien_a) = ecole(&app, "École A", "ecole-a.test", ADMIN_A).await;
    Pilote {
        app,
        faux,
        a,
        lien_a,
    }
}

/// Crée une école, son administrateur et son lien (60 jours, 150 par jour).
async fn ecole(app: &TestApp, nom: &str, domaine: &str, admin: &str) -> (i64, String) {
    let db = &app.state.db;
    let id = organisations::creer(db, nom, domaine, admin, &Refusees::default())
        .await
        .unwrap();
    let lien = organisations::lien_creer(db, id, 60, 150).await.unwrap();
    (id, lien)
}

pub(crate) fn csrf_de(page: &TestResponse) -> String {
    between(&page.body, "name=\"_csrf\" value=\"", "\"")
        .expect("jeton CSRF du formulaire")
        .to_string()
}

/// Ouvre la page du lien puis envoie le formulaire (un navigateur neuf à
/// chaque fois). Rend la page si elle n'est pas servie (404…).
async fn demander_avec(app: &TestApp, lien: &str, champs: &[(&str, &str)]) -> TestResponse {
    let mut navigateur = app.client();
    let chemin = format!("/rejoindre/{lien}");
    let page = navigateur.get(&chemin).await;
    if page.status != StatusCode::OK {
        return page;
    }
    let csrf = csrf_de(&page);
    let mut form = vec![("_csrf", csrf.as_str())];
    form.extend_from_slice(champs);
    navigateur.post_without_csrf(&chemin, &form).await
}

async fn demander(app: &TestApp, lien: &str, email: &str) -> TestResponse {
    demander_avec(app, lien, &[("email", email)]).await
}

/// Comme [`confirmer_brut`], avec un nom d'utilisateur différent à chaque
/// compte (il est obligatoire), sauf si `champs` en donne un.
async fn confirmer(navigateur: &mut Client, jeton: &str, champs: &[(&str, &str)]) -> TestResponse {
    static SUITE: AtomicUsize = AtomicUsize::new(0);
    let nom = format!("eleve.{}", SUITE.fetch_add(1, Ordering::Relaxed) + 1);
    let mut tous = champs.to_vec();
    if !tous.iter().any(|(champ, _)| *champ == "username") {
        tous.push(("username", nom.as_str()));
    }
    confirmer_brut(navigateur, jeton, &tous).await
}

/// Ouvre la page de confirmation puis envoie le mot de passe. Rend la page si
/// elle n'est pas servie.
async fn confirmer_brut(
    navigateur: &mut Client,
    jeton: &str,
    champs: &[(&str, &str)],
) -> TestResponse {
    let page = navigateur
        .get(&format!("/inscription/confirmer?t={jeton}"))
        .await;
    if page.status != StatusCode::OK {
        return page;
    }
    let csrf = csrf_de(&page);
    let mut form = vec![("_csrf", csrf.as_str()), ("t", jeton)];
    form.extend_from_slice(champs);
    navigateur
        .post_without_csrf("/inscription/confirmer", &form)
        .await
}

/// Les messages partis : le courriel part après la réponse, en tâche de fond.
pub(crate) async fn attendre(faux: &FauxSmtp, n: usize) -> Vec<Recu> {
    for _ in 0..100 {
        if faux.messages().len() >= n {
            return faux.messages();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!(
        "{} message(s) reçu(s) au lieu de {n}",
        faux.messages().len()
    );
}

/// Rien d'autre n'est parti (laisse le temps à une tâche de fond fautive).
pub(crate) async fn pas_plus_de(faux: &FauxSmtp, n: usize) {
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(faux.messages().len(), n);
}

/// Le jeton en clair du lien d'un message : 64 hexadécimaux après `?t=`.
pub(crate) fn jeton_du(recu: &Recu) -> String {
    let corps = recu.corps();
    let debut = corps.find("?t=").expect("lien du message") + 3;
    corps[debut..debut + 64].to_string()
}

async fn nombre(app: &TestApp, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

// ---------------------------------------------------------------------
// Le parcours complet
// ---------------------------------------------------------------------

#[tokio::test]
async fn inscription_complete_par_le_faux_smtp() {
    let p = pilote().await;
    let mut navigateur = p.app.client();
    let chemin = format!("/rejoindre/{}", p.lien_a);

    // La page publique : l'adresse seulement, rien de mis en cache.
    let page = navigateur.get(&chemin).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("École A"));
    assert!(page.body.contains("name=\"email\""));
    assert!(!page.body.contains("name=\"password\""), "{}", page.body);
    assert_eq!(page.header("cache-control"), "no-store");
    assert_eq!(page.header("x-robots-tag"), "noindex");
    assert_eq!(page.header("referrer-policy"), "no-referrer");

    // Un alias +tag, des majuscules : le courriel va à l'adresse canonique.
    let reponse = demander(&p.app, &p.lien_a, " Camille+tp@Ecole-A.test ").await;
    assert_eq!(reponse.status, StatusCode::OK);
    let messages = attendre(&p.faux, 1).await;
    assert_eq!(messages[0].a, ["camille@ecole-a.test"]);
    assert!(messages[0].corps().contains("École A"));
    let jeton = jeton_du(&messages[0]);

    // `GET` vérifie sans consommer, autant de fois qu'on veut.
    let mut c = p.app.client();
    for _ in 0..2 {
        let page = c.get(&format!("/inscription/confirmer?t={jeton}")).await;
        assert_eq!(page.status, StatusCode::OK);
        assert!(page.body.contains("camille@ecole-a.test"));
        assert!(page.body.contains("name=\"password\""));
        assert!(page.body.contains("class=\"erreur-ciel\" data-ciel=\""));
        assert!(page.body.contains("Si ton école ouvre l'annuaire, ses inscrits y verront ton prénom, ton nom et ton @nom, jamais ton adresse ni ta photo sans ton accord."));
        // Deux liens distincts : la note d'information et les CGU.
        assert!(
            page.body
                .contains("href=\"/confidentialite#ecole\">note d'information</a>")
        );
        assert!(page.body.contains("href=\"/cgu\">CGU de Survol</a>"));
        assert_eq!(page.header("cache-control"), "no-store");
        assert_eq!(page.header("referrer-policy"), "no-referrer");
    }
    assert_eq!(
        nombre(
            &p.app,
            "SELECT count(*) FROM users WHERE email = 'camille@ecole-a.test'"
        )
        .await,
        0
    );

    // Cases non cochées, mot de passe court : rien n'est écrit
    // et le jeton reste valable.
    let mauvais: [&[(&str, &str)]; 2] = [
        &[("password", MDP), ("adulte", "on")],
        &[("password", "onzecarac11"), ("adulte", "on"), ("cgu", "on")],
    ];
    for champs in mauvais {
        let refus = confirmer(&mut c, &jeton, champs).await;
        assert_eq!(refus.status, StatusCode::BAD_REQUEST, "{}", refus.body);
        assert!(refus.body.contains("alert-error"));
    }
    assert_eq!(
        nombre(
            &p.app,
            "SELECT count(*) FROM users WHERE email = 'camille@ecole-a.test'"
        )
        .await,
        0
    );
    assert_eq!(
        nombre(
            &p.app,
            "SELECT count(*) FROM email_tokens WHERE used_at IS NOT NULL"
        )
        .await,
        0
    );

    // `POST` : le compte naît dans l'école du jeton, comme `organisations::creer`.
    let fait = confirmer(&mut c, &jeton, &BONS).await;
    assert_eq!(fait.status, StatusCode::SEE_OTHER, "{}", fait.body);
    assert_eq!(fait.location(), "/");
    let (org, quota, adulte, cgu, hash): (i64, i64, Option<i64>, Option<i64>, String) =
        sqlx::query_as(
            "SELECT organisation_id, quota_bytes, adult_confirmed_at, terms_accepted_at, password_hash
             FROM users WHERE email = 'camille@ecole-a.test'",
        )
        .fetch_one(&p.app.state.db)
        .await
        .unwrap();
    assert_eq!(org, p.a);
    assert_eq!(quota, organisations::QUOTA_OCTETS);
    assert!(adulte.is_some() && cgu.is_some());
    assert!(hash.starts_with("$argon2id$"));
    assert_eq!(
        nombre(
            &p.app,
            "SELECT count(*) FROM allowed_emails WHERE email = 'camille@ecole-a.test'"
        )
        .await,
        1
    );
    assert_eq!(
        nombre(
            &p.app,
            "SELECT count(*) FROM quota_changes WHERE email = 'camille@ecole-a.test'"
        )
        .await,
        1
    );
    // Et la session est ouverte.
    assert_eq!(c.get("/").await.status, StatusCode::OK);
    assert_eq!(
        nombre(
            &p.app,
            "SELECT is_admin + org_admin FROM users WHERE email = 'camille@ecole-a.test'"
        )
        .await,
        0
    );
    let croises = organisations::croisements(&p.app.state.db).await.unwrap();
    assert!(croises.is_empty(), "{croises:?}");
}

#[tokio::test]
async fn un_compte_cree_par_le_lien_se_connecte_sans_redemarrage() {
    let p = pilote().await;
    let email = "lea@ecole-a.test";
    assert!(!p.app.state.is_allowed(email).await.unwrap());

    demander(&p.app, &p.lien_a, email).await;
    let jeton = jeton_du(&attendre(&p.faux, 1).await[0]);
    let mut c = p.app.client();
    assert_eq!(
        confirmer(&mut c, &jeton, &BONS).await.status,
        StatusCode::SEE_OTHER
    );

    // La liste des adresses est lue en base : pas de relance entre-temps.
    assert!(p.app.state.is_allowed("LEA@ecole-a.test").await.unwrap());
    let mut autre = p.app.client();
    assert_eq!(autre.login(email, MDP).await.status, StatusCode::SEE_OTHER);
    assert_eq!(autre.get("/").await.status, StatusCode::OK);

    // Dans l'autre sens aussi : une adresse retirée perd l'accès tout de suite.
    dashu::instance::disallow(&p.app.state.db, email)
        .await
        .unwrap();
    assert_eq!(autre.get("/").await.status, StatusCode::SEE_OTHER);
    assert_eq!(
        p.app.client().login(email, MDP).await.status,
        StatusCode::UNAUTHORIZED
    );
    // L'installation de départ, elle, n'a pas bougé.
    assert!(p.app.state.is_allowed(ALICE).await.unwrap());
}

// ---------------------------------------------------------------------
// Une seule réponse
// ---------------------------------------------------------------------

#[tokio::test]
async fn domaine_refuse_compte_existant_piege_ou_adresse_invalide_repondent_pareil() {
    let p = pilote().await;
    // La référence : une adresse acceptée.
    let attendue = demander(&p.app, &p.lien_a, "nouvelle@ecole-a.test").await;
    assert_eq!(attendue.status, StatusCode::OK);
    attendre(&p.faux, 1).await;

    let cas: [(&str, Vec<(&str, &str)>); 9] = [
        (
            "domaine d'une autre école",
            vec![("email", "x@ecole-b.test")],
        ),
        (
            "domaine suivi d'un autre",
            vec![("email", "x@ecole-a.test.pirate.com")],
        ),
        (
            "domaine qui le contient",
            vec![("email", "x@mon-ecole-a.test")],
        ),
        ("sous-domaine", vec![("email", "x@mail.ecole-a.test")]),
        (
            "deux arobases",
            vec![("email", "x@pirate.com@ecole-a.test")],
        ),
        ("compte existant", vec![("email", ADMIN_A)]),
        (
            "compte existant, alias",
            vec![("email", "direction+2@ecole-a.test")],
        ),
        ("pas une adresse", vec![("email", "pas une adresse")]),
        (
            "champ piège",
            vec![("email", "autre@ecole-a.test"), ("site", "http://spam")],
        ),
    ];
    for (nom, champs) in cas {
        let reponse = demander_avec(&p.app, &p.lien_a, &champs).await;
        assert_eq!(reponse.status, attendue.status, "{nom}");
        assert_eq!(reponse.body, attendue.body, "{nom}");
    }
    // Une adresse déjà servie : le plafond de 10 minutes dit non, en silence.
    let deja = demander(&p.app, &p.lien_a, "nouvelle@ecole-a.test").await;
    assert_eq!((deja.status, &deja.body), (attendue.status, &attendue.body));

    // Rien n'est parti ni écrit pour tous ces cas : un seul jeton, un seul courriel.
    pas_plus_de(&p.faux, 1).await;
    assert_eq!(nombre(&p.app, "SELECT count(*) FROM email_tokens").await, 1);
    // La réponse ne contient ni formulaire ni jeton de session : identique pour tous.
    assert!(!attendue.body.contains("_csrf"));
}

#[tokio::test]
async fn alias_plus_tag_est_la_meme_boite() {
    assert_eq!(
        organisations::adresse_canonique(" Prenom+Tp+2@Ecole.TEST ").as_deref(),
        Some("prenom@ecole.test")
    );
    assert_eq!(organisations::adresse_canonique("+x@ecole.test"), None);
    assert_eq!(organisations::adresse_canonique("pas une adresse"), None);
    assert_eq!(organisations::adresse_canonique("a@b@ecole.test"), None);
    // Non-ASCII refusé avant la mise en minuscules : « K » Kelvin (U+212A)
    // deviendrait `k` et désignerait la boîte d'un autre.
    assert_eq!(
        organisations::adresse_canonique("\u{212A}arim@ecole.test"),
        None
    );
    assert_eq!(
        organisations::adresse_canonique("karim@\u{212A}ecole.test"),
        None
    );

    let p = pilote().await;
    // Deux alias de la même personne : un seul courriel (plafond de l'adresse
    // canonique), un seul jeton.
    demander(&p.app, &p.lien_a, "prenom+1@ecole-a.test").await;
    demander(&p.app, &p.lien_a, "prenom+2@ecole-a.test").await;
    let messages = attendre(&p.faux, 1).await;
    assert_eq!(messages[0].a, ["prenom@ecole-a.test"]);
    pas_plus_de(&p.faux, 1).await;
    assert_eq!(nombre(&p.app, "SELECT count(*) FROM email_tokens").await, 1);

    // Le compte créé, un alias ne donne pas un deuxième compte.
    let mut c = p.app.client();
    let fait = confirmer(&mut c, &jeton_du(&messages[0]), &BONS).await;
    assert_eq!(fait.status, StatusCode::SEE_OTHER);
    demander(&p.app, &p.lien_a, "prenom+3@ecole-a.test").await;
    pas_plus_de(&p.faux, 1).await;
    assert_eq!(
        nombre(
            &p.app,
            "SELECT count(*) FROM users WHERE email LIKE 'prenom%'"
        )
        .await,
        1
    );
}

// ---------------------------------------------------------------------
// Jeton et lien
// ---------------------------------------------------------------------

#[tokio::test]
async fn un_jeton_ne_sert_qu_une_fois() {
    let p = pilote().await;
    demander(&p.app, &p.lien_a, "moi@ecole-a.test").await;
    let jeton = jeton_du(&attendre(&p.faux, 1).await[0]);
    let mut c = p.app.client();
    assert_eq!(
        confirmer(&mut c, &jeton, &BONS).await.status,
        StatusCode::SEE_OTHER
    );

    // Rejoué, par la page comme par le formulaire : même 404 qu'un jeton inconnu.
    let inconnu = p
        .app
        .client()
        .get(&format!("/inscription/confirmer?t={}", "0".repeat(64)))
        .await;
    assert_eq!(inconnu.status, StatusCode::NOT_FOUND);
    assert!(
        inconnu.body.contains("Ce lien ne marche plus"),
        "{}",
        inconnu.body
    );
    let mut autre = p.app.client();
    let rejoue = confirmer(&mut autre, &jeton, &BONS).await;
    assert_eq!(rejoue.status, StatusCode::NOT_FOUND);
    assert_eq!(rejoue.body, inconnu.body);
    // Un POST sans passer par la page (jeton d'une session de l'attaquant) : pareil.
    let mut direct = p.app.client();
    let page = direct.get(&format!("/rejoindre/{}", p.lien_a)).await;
    let csrf = csrf_de(&page);
    let refus = direct
        .post_without_csrf(
            "/inscription/confirmer",
            &[
                ("_csrf", csrf.as_str()),
                ("t", jeton.as_str()),
                ("password", MDP),
                ("adulte", "on"),
                ("cgu", "on"),
            ],
        )
        .await;
    assert_eq!(refus.status, StatusCode::NOT_FOUND);
    assert_eq!(
        nombre(
            &p.app,
            "SELECT count(*) FROM users WHERE email = 'moi@ecole-a.test'"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn un_jeton_expire_apres_24_heures() {
    let p = pilote().await;
    demander(&p.app, &p.lien_a, "tard@ecole-a.test").await;
    let jeton = jeton_du(&attendre(&p.faux, 1).await[0]);
    // Le jeton n'est valable que 24 h : on le fait expirer.
    sqlx::query("UPDATE email_tokens SET expires_at = ?")
        .bind(dashu::time::now() - 1)
        .execute(&p.app.state.db)
        .await
        .unwrap();
    let mut c = p.app.client();
    assert_eq!(
        confirmer(&mut c, &jeton, &BONS).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn lien_revoque_expire_inconnu_ou_ecole_fermee_donnent_le_meme_404() {
    let p = pilote().await;
    let inconnu = p
        .app
        .client()
        .get(&format!("/rejoindre/{}", "a".repeat(64)))
        .await;
    assert_eq!(inconnu.status, StatusCode::NOT_FOUND);
    let forme = p.app.client().get("/rejoindre/abc").await;
    assert_eq!((forme.status, &forme.body), (inconnu.status, &inconnu.body));

    // Rotation : un nouveau lien révoque l'ancien.
    let nouveau = organisations::lien_creer(&p.app.state.db, p.a, 60, 150)
        .await
        .unwrap();
    let get = p
        .app
        .client()
        .get(&format!("/rejoindre/{}", p.lien_a))
        .await;
    assert_eq!(
        (get.status, &get.body),
        (inconnu.status, &inconnu.body),
        "révoqué"
    );
    let post = demander(&p.app, &p.lien_a, "x@ecole-a.test").await;
    assert_eq!(post.status, StatusCode::NOT_FOUND);
    assert_eq!(
        p.app
            .client()
            .get(&format!("/rejoindre/{nouveau}"))
            .await
            .status,
        StatusCode::OK
    );

    // Révoqué à la main.
    assert_eq!(
        organisations::lien_revoquer(&p.app.state.db, p.a)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        organisations::lien_revoquer(&p.app.state.db, p.a)
            .await
            .unwrap(),
        0
    );
    let get = p.app.client().get(&format!("/rejoindre/{nouveau}")).await;
    assert_eq!((get.status, &get.body), (inconnu.status, &inconnu.body));

    // Expiré.
    let court = organisations::lien_creer(&p.app.state.db, p.a, 1, 150)
        .await
        .unwrap();
    assert_eq!(
        p.app
            .client()
            .get(&format!("/rejoindre/{court}"))
            .await
            .status,
        StatusCode::OK
    );
    sqlx::query("UPDATE organisation_liens SET expires_at = ? WHERE revoked_at IS NULL")
        .bind(dashu::time::now() - 1)
        .execute(&p.app.state.db)
        .await
        .unwrap();
    let get = p.app.client().get(&format!("/rejoindre/{court}")).await;
    assert_eq!((get.status, &get.body), (inconnu.status, &inconnu.body));

    // École fermée : le lien et le jeton déjà envoyé ne servent plus.
    let ouvert = organisations::lien_creer(&p.app.state.db, p.a, 60, 150)
        .await
        .unwrap();
    demander(&p.app, &ouvert, "dernier@ecole-a.test").await;
    let jeton = jeton_du(&attendre(&p.faux, 1).await[0]);
    sqlx::query("UPDATE organisations SET closed_at = 1 WHERE id = ?")
        .bind(p.a)
        .execute(&p.app.state.db)
        .await
        .unwrap();
    let get = p.app.client().get(&format!("/rejoindre/{ouvert}")).await;
    assert_eq!((get.status, &get.body), (inconnu.status, &inconnu.body));
    let mut c = p.app.client();
    assert_eq!(
        confirmer(&mut c, &jeton, &BONS).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        nombre(
            &p.app,
            "SELECT count(*) FROM users WHERE email = 'dernier@ecole-a.test'"
        )
        .await,
        0
    );
}

// ---------------------------------------------------------------------
// Plafonds
// ---------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn max_comptes_atteint_a_la_demande_et_a_la_confirmation() {
    let p = pilote().await;
    let db = &p.app.state.db;
    // Un compte (l'administrateur) : plafond 3, deux demandes passent.
    organisations::plafond(db, p.a, 3).await.unwrap();
    demander(&p.app, &p.lien_a, "un@ecole-a.test").await;
    demander(&p.app, &p.lien_a, "deux@ecole-a.test").await;
    let messages = attendre(&p.faux, 2).await;
    let jeton_un = jeton_du(
        messages
            .iter()
            .find(|m| m.a == ["un@ecole-a.test"])
            .unwrap(),
    );
    let jeton_deux = jeton_du(
        messages
            .iter()
            .find(|m| m.a == ["deux@ecole-a.test"])
            .unwrap(),
    );

    // Seuls les comptes remplissent le plafond, pas les jetons en attente (A3) :
    // avec 2 jetons en attente et 1 compte, une 3e demande passe ; quand les
    // comptes atteignent le plafond, elle est refusée honnêtement (la réponse
    // ne dépend pas de l'adresse), rien ne part.
    organisations::plafond(db, p.a, 1).await.unwrap();
    let complet = demander(&p.app, &p.lien_a, "trois@ecole-a.test").await;
    assert_eq!(complet.status, StatusCode::OK);
    assert!(
        complet.body.contains("nombre de comptes"),
        "{}",
        complet.body
    );
    let complet_autre = demander(&p.app, &p.lien_a, "x@pirate.com").await;
    assert_eq!(complet_autre.body, complet.body);
    pas_plus_de(&p.faux, 2).await;
    organisations::plafond(db, p.a, 3).await.unwrap();
    demander(&p.app, &p.lien_a, "trois@ecole-a.test").await;
    attendre(&p.faux, 3).await;
    sqlx::query("DELETE FROM email_tokens WHERE email = 'trois@ecole-a.test'")
        .execute(db)
        .await
        .unwrap();

    // Le plafond baisse avant les confirmations : une seule réussit, même
    // simultanées. L'autre garde son jeton.
    organisations::plafond(db, p.a, 2).await.unwrap();
    let (mut c1, mut c2) = (p.app.client(), p.app.client());
    let (r1, r2) = tokio::join!(
        confirmer(&mut c1, &jeton_un, &BONS),
        confirmer(&mut c2, &jeton_deux, &BONS)
    );
    let mut statuts = [r1.status, r2.status];
    statuts.sort();
    assert_eq!(
        statuts,
        [StatusCode::OK, StatusCode::SEE_OTHER],
        "{} / {}",
        r1.body,
        r2.body
    );
    let perdant = if r1.status == StatusCode::OK {
        &r1
    } else {
        &r2
    };
    assert!(
        perdant.body.contains("nombre de comptes"),
        "{}",
        perdant.body
    );
    assert_eq!(
        nombre(
            &p.app,
            "SELECT count(*) FROM users WHERE organisation_id IS NOT NULL"
        )
        .await,
        2
    );
    // Le jeton du perdant n'est pas consommé : une place libérée le sert.
    assert_eq!(
        nombre(
            &p.app,
            "SELECT count(*) FROM email_tokens WHERE used_at IS NULL"
        )
        .await,
        1
    );
    organisations::plafond(db, p.a, 3).await.unwrap();
    let restant = if r1.status == StatusCode::OK {
        &jeton_un
    } else {
        &jeton_deux
    };
    let mut c = p.app.client();
    assert_eq!(
        confirmer(&mut c, restant, &BONS).await.status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        nombre(
            &p.app,
            "SELECT count(*) FROM users WHERE organisation_id IS NOT NULL"
        )
        .await,
        3
    );
}

/// A3 : le plafond du lien est compté dans la requête qui crée le jeton, pas
/// avant : une rafale simultanée ne le dépasse pas.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rafale_sur_un_lien_ne_depasse_pas_son_plafond() {
    use dashu::courrier::jetons::{self, Genre, Origine};
    let p = pilote().await;
    let db = &p.app.state.db;
    let lien = organisations::lien_creer(db, p.a, 60, 5).await.unwrap();
    let now = 1_000_000;
    let lien_id = sqlx::query_scalar::<_, i64>(
        "SELECT id FROM organisation_liens WHERE organisation_id = ? AND max_par_jour = 5",
    )
    .bind(p.a)
    .fetch_one(db)
    .await
    .unwrap();
    assert!(!lien.is_empty());
    let origine = Origine {
        organisation_id: p.a,
        lien_id,
    };
    let taches: Vec<_> = (0..40)
        .map(|i| {
            let db = db.clone();
            tokio::spawn(async move {
                let email = format!("x{i}@ecole-a.test");
                jetons::creer(&db, Genre::InscriptionOrg, &email, None, Some(origine), now).await
            })
        })
        .collect();
    let mut passes = 0;
    for tache in taches {
        match tache.await.unwrap() {
            Ok(_) => passes += 1,
            Err(dashu::courrier::Echec::PlafondLien) => {}
            Err(autre) => panic!("{autre}"),
        }
    }
    assert_eq!(passes, 5);
    assert_eq!(
        nombre(
            &p.app,
            &format!("SELECT count(*) FROM email_tokens WHERE lien_id = {lien_id}")
        )
        .await,
        5
    );
}

#[tokio::test]
async fn plafonds_par_lien_et_global() {
    // Par lien : 2 demandes par jour.
    let p = pilote().await;
    let lien = organisations::lien_creer(&p.app.state.db, p.a, 60, 2)
        .await
        .unwrap();
    demander(&p.app, &lien, "a@ecole-a.test").await;
    demander(&p.app, &lien, "b@ecole-a.test").await;
    attendre(&p.faux, 2).await;
    let refus = demander(&p.app, &lien, "c@ecole-a.test").await;
    assert_eq!(refus.status, StatusCode::OK);
    assert!(refus.body.contains("un peu plus tard"), "{}", refus.body);
    pas_plus_de(&p.faux, 2).await;
    // Un jour plus tard : les demandes d'hier ne comptent plus.
    sqlx::query("UPDATE email_tokens SET created_at = created_at - 90000")
        .execute(&p.app.state.db)
        .await
        .unwrap();
    demander(&p.app, &lien, "c@ecole-a.test").await;
    attendre(&p.faux, 3).await;

    // Global : `SMTP_MAX_PER_DAY` (ici 1). La personne reçoit la réponse
    // neutre, aucun courriel ne part, et aucune adresse n'est révélée.
    let faux = FauxSmtp::demarrer().await;
    let p = pilote_avec(faux, |smtp| smtp.max_per_day = 1).await;
    let premiere = demander(&p.app, &p.lien_a, "a@ecole-a.test").await;
    attendre(&p.faux, 1).await;
    let seconde = demander(&p.app, &p.lien_a, "b@ecole-a.test").await;
    assert_eq!(
        (seconde.status, &seconde.body),
        (premiere.status, &premiere.body)
    );
    pas_plus_de(&p.faux, 1).await;
}

#[tokio::test]
async fn la_part_des_inscriptions_reste_quand_les_autres_courriels_sont_refuses() {
    crate::common::captured_logs();
    // Plafond 10 : 6 places pour les autres, 4 gardées aux inscriptions.
    let faux = FauxSmtp::demarrer().await;
    let p = pilote_avec(faux, |smtp| smtp.max_per_day = 10).await;
    for i in 0..6 {
        sqlx::query("INSERT INTO courrier_envois (envoye_le, destinataire) VALUES (?, ?)")
            .bind(dashu::time::now())
            .bind(format!("autre-{i}"))
            .execute(&p.app.state.db)
            .await
            .unwrap();
    }
    // « Mot de passe oublié » : refusé en silence, la réponse est la même pour
    // un compte qui existe et pour un qui n'existe pas.
    let inconnu = "reserve-inconnu@example.test";
    let pour_connu = crate::reinit::demander(&p.app, ALICE).await;
    let pour_inconnu = crate::reinit::demander(&p.app, inconnu).await;
    assert_eq!(
        (pour_connu.status, &pour_connu.body),
        (pour_inconnu.status, &pour_inconnu.body)
    );
    pas_plus_de(&p.faux, 0).await;
    // Aucun jeton non plus : la demande refusée ne laisse rien derrière elle.
    assert_eq!(nombre(&p.app, "SELECT count(*) FROM email_tokens").await, 0);
    // Le refus s'écrit depuis la tâche de fond : sous charge, il peut tarder.
    // Les journaux sont ceux de tous les tests : on ne lit que les lignes du refus.
    let lignes_du_refus = || -> Vec<String> {
        let logs = crate::common::captured_logs();
        let sortie = logs.0.lock().unwrap();
        String::from_utf8_lossy(&sortie)
            .lines()
            .filter(|l| l.contains("mot de passe oublié") && l.contains("plafond-reserve"))
            .map(str::to_owned)
            .collect()
    };
    for _ in 0..40 {
        if !lignes_du_refus().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let refus = lignes_du_refus();
    assert!(!refus.is_empty(), "le refus n'est pas au journal");
    // L'inscription d'une élève part toujours.
    let eleve = "reserve-eleve@ecole-a.test";
    let reponse = demander(&p.app, &p.lien_a, eleve).await;
    assert_eq!(reponse.status, StatusCode::OK);
    let messages = attendre(&p.faux, 1).await;
    assert_eq!(messages[0].a, [eleve]);
    // Aucune adresse dans les journaux : ni dans le refus, ni (pour celles
    // qui n'ont servi qu'ici) nulle part.
    for ligne in refus {
        assert!(
            !ligne.contains(ALICE) && !ligne.contains(inconnu),
            "{ligne}"
        );
    }
    let logs = crate::common::captured_logs();
    let sortie = logs.0.lock().unwrap();
    let sortie = String::from_utf8_lossy(&sortie);
    for adresse in [inconnu, eleve] {
        assert!(!sortie.contains(adresse), "{adresse} dans les journaux");
    }
}

// ---------------------------------------------------------------------
// Deux écoles
// ---------------------------------------------------------------------

#[tokio::test]
async fn deux_ecoles_aucun_croisement() {
    let p = pilote().await;
    let (b, lien_b) = ecole(&p.app, "École B", "ecole-b.test", ADMIN_B).await;

    // Le lien d'une école n'accepte que ses domaines : réponse neutre, rien ne part.
    let neutre = demander(&p.app, &p.lien_a, "eleve@ecole-b.test").await;
    let autre = demander(&p.app, &lien_b, "eleve@ecole-a.test").await;
    assert_eq!((autre.status, &autre.body), (neutre.status, &neutre.body));
    pas_plus_de(&p.faux, 0).await;
    assert_eq!(nombre(&p.app, "SELECT count(*) FROM email_tokens").await, 0);

    // Une inscription par école. Le formulaire de confirmation a beau
    // annoncer l'école B : le compte va dans l'école du jeton.
    demander(&p.app, &p.lien_a, "eleve@ecole-a.test").await;
    demander(&p.app, &lien_b, "eleve@ecole-b.test").await;
    let messages = attendre(&p.faux, 2).await;
    let jeton_a = jeton_du(
        messages
            .iter()
            .find(|m| m.a == ["eleve@ecole-a.test"])
            .unwrap(),
    );
    let jeton_b = jeton_du(
        messages
            .iter()
            .find(|m| m.a == ["eleve@ecole-b.test"])
            .unwrap(),
    );
    let b_id = b.to_string();
    let mut champs = BONS.to_vec();
    champs.extend([
        ("organisation_id", b_id.as_str()),
        ("email", "eleve@ecole-b.test"),
    ]);
    let mut ca = p.app.client();
    assert_eq!(
        confirmer(&mut ca, &jeton_a, &champs).await.status,
        StatusCode::SEE_OTHER
    );
    let mut cb = p.app.client();
    assert_eq!(
        confirmer(&mut cb, &jeton_b, &BONS).await.status,
        StatusCode::SEE_OTHER
    );

    let ecole_de = |email: &'static str| {
        sqlx::query_scalar::<_, i64>("SELECT organisation_id FROM users WHERE email = ?")
            .bind(email)
            .fetch_one(&p.app.state.db)
    };
    assert_eq!(ecole_de("eleve@ecole-a.test").await.unwrap(), p.a);
    assert_eq!(ecole_de("eleve@ecole-b.test").await.unwrap(), b);
    let croises = organisations::croisements(&p.app.state.db).await.unwrap();
    assert!(croises.is_empty(), "{croises:?}");
    // Un jeton de A porte l'organisation A, un jeton de B l'organisation B.
    assert_eq!(
        nombre(
            &p.app,
            "SELECT count(*) FROM email_tokens t JOIN organisation_liens l ON l.id = t.lien_id
              WHERE t.organisation_id != l.organisation_id"
        )
        .await,
        0
    );
}

// ---------------------------------------------------------------------
// Console
// ---------------------------------------------------------------------

#[tokio::test]
async fn console_lien_creer_lister_revoquer_et_plafond() {
    let p = pilote().await;
    let a = p.a.to_string();

    let (ok, out, err) = p.app.run_binary(&[
        "organisation",
        "lien",
        "creer",
        &a,
        "--jours",
        "10",
        "--par-jour",
        "5",
    ]);
    assert!(ok, "{err}");
    assert!(
        out.contains("10 jours") && out.contains("5 demandes par jour"),
        "{out}"
    );
    let jeton = out
        .split("/rejoindre/")
        .nth(1)
        .and_then(|rest| rest.get(..64))
        .expect("le lien est affiché")
        .to_string();
    // Le lien marche, l'ancien (celui du test) a été révoqué.
    assert_eq!(
        p.app
            .client()
            .get(&format!("/rejoindre/{jeton}"))
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        p.app
            .client()
            .get(&format!("/rejoindre/{}", p.lien_a))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    // Seule l'empreinte est en base.
    assert_eq!(
        nombre(
            &p.app,
            &format!("SELECT count(*) FROM organisation_liens WHERE token_hash LIKE '%{jeton}%'")
        )
        .await,
        0
    );

    let (ok, out, _) = p.app.run_binary(&["organisation", "lien", "lister"]);
    assert!(ok);
    assert!(
        out.contains("École A") && out.contains("actif jusqu'au") && out.contains("révoqué le"),
        "{out}"
    );

    let (ok, out, err) = p.app.run_binary(&["organisation", "plafond", &a, "250"]);
    assert!(ok, "{err}");
    assert!(out.contains("250"), "{out}");
    assert_eq!(
        nombre(
            &p.app,
            &format!("SELECT max_comptes FROM organisations WHERE id = {a}")
        )
        .await,
        250
    );

    let (ok, out, _) = p.app.run_binary(&["organisation", "lien", "revoquer", &a]);
    assert!(ok);
    assert!(out.contains("révoqué"), "{out}");
    assert_eq!(
        p.app
            .client()
            .get(&format!("/rejoindre/{jeton}"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // Refus : école inconnue, option inconnue.
    let (ok, _, err) = p.app.run_binary(&["organisation", "lien", "creer", "99"]);
    assert!(!ok);
    assert!(err.contains("aucune organisation"), "{err}");
    let (ok, _, err) = p
        .app
        .run_binary(&["organisation", "lien", "creer", &a, "--partout", "1"]);
    assert!(!ok);
    assert!(err.contains("option inconnue"), "{err}");
}

#[tokio::test]
async fn lien_creer_refuse_une_liste_d_adresses_fixee_par_l_environnement() {
    let p = pilote().await;
    let a = p.a.to_string();
    let sortie = std::process::Command::new(env!("CARGO_BIN_EXE_dashu"))
        .args(["organisation", "lien", "creer", &a])
        .env("DATABASE_URL", p.app.database_url())
        .env("ALLOWED_EMAILS", ALICE)
        .current_dir(std::env::temp_dir())
        .output()
        .expect("lancement du binaire");
    assert!(!sortie.status.success());
    assert!(String::from_utf8_lossy(&sortie.stderr).contains("ALLOWED_EMAILS"));
}

#[tokio::test]
async fn le_nom_d_utilisateur_se_choisit_a_la_creation() {
    let p = pilote().await;
    let jeton_pour = |n: usize, adresse: &'static str| {
        let p = &p;
        async move {
            demander(&p.app, &p.lien_a, adresse).await;
            jeton_du(&attendre(&p.faux, n).await[n - 1])
        }
    };
    let nom = |adresse: &'static str| {
        let p = &p;
        async move {
            sqlx::query_scalar::<_, Option<String>>("SELECT username FROM users WHERE email = ?")
                .bind(adresse)
                .fetch_optional(&p.app.state.db)
                .await
                .unwrap()
                .flatten()
        }
    };

    // Le champ est vide : jamais prérempli, ni « membre », ni la partie locale
    // de l'adresse (un numéro d'élève deviendrait public dans l'annuaire).
    // La page donne un exemple inventé.
    let jeton = jeton_pour(1, "xk42@ecole-a.test").await;
    let page = p
        .app
        .client()
        .get(&format!("/inscription/confirmer?t={jeton}"))
        .await;
    let champ = between(&page.body, "<input type=\"text\" name=\"username\"", ">").unwrap();
    assert!(
        champ.contains("value=\"\"") && !page.body.contains("xk42\""),
        "{champ}"
    );
    assert!(!page.body.contains("value=\"membre"), "{}", page.body);
    assert!(page.body.contains("mia.lune"), "{}", page.body);

    // Vide, ou seulement des espaces : refusé par le serveur, avec
    // son propre message (pas celui d'un nom pris), rien n'est créé et le
    // jeton reste valable. Le message ne dit rien d'un nom pris.
    let vide = dashu::noms::VIDE.replace('\'', "&#39;");
    for rien in ["", "   "] {
        let mut champs = BONS.to_vec();
        champs.push(("username", rien));
        let reponse = confirmer_brut(&mut p.app.client(), &jeton, &champs).await;
        assert_eq!(reponse.status, StatusCode::BAD_REQUEST, "{rien:?}");
        assert!(reponse.body.contains(&vide), "{rien:?}");
        assert!(
            !reponse
                .body
                .contains(&dashu::noms::REFUS.replace('\'', "&#39;"))
        );
        assert_eq!(nom("xk42@ecole-a.test").await, None, "{rien:?}");
    }
    // Sans le champ du tout : de même.
    let reponse = confirmer_brut(&mut p.app.client(), &jeton, &BONS).await;
    assert_eq!(reponse.status, StatusCode::BAD_REQUEST);
    assert!(reponse.body.contains(&vide));
    // Une erreur garde ce qui a été tapé.
    let champs = [
        ("password", "trop court"),
        ("adulte", "on"),
        ("cgu", "on"),
        ("username", "Mia.Lune"),
    ];
    let reponse = confirmer_brut(&mut p.app.client(), &jeton, &champs).await;
    assert_eq!(reponse.status, StatusCode::BAD_REQUEST);
    assert!(
        reponse.body.contains("value=\"Mia.Lune\""),
        "{}",
        reponse.body
    );
    assert_eq!(nom("xk42@ecole-a.test").await, None);
    // Le nom choisi : rangé en minuscules.
    let mut champs = BONS.to_vec();
    champs.push(("username", "Mia.Lune"));
    let reponse = confirmer_brut(&mut p.app.client(), &jeton, &champs).await;
    assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{}", reponse.body);
    assert_eq!(nom("xk42@ecole-a.test").await.as_deref(), Some("mia.lune"));

    // Un nom pris (même en majuscules), réservé ou trop court : refus, rien
    // n'est créé et le jeton reste valable.
    let jeton = jeton_pour(2, "lea@ecole-a.test").await;
    for refuse in ["MIA.lune", "admin", "x"] {
        let mut champs = BONS.to_vec();
        champs.push(("username", refuse));
        let reponse = confirmer(&mut p.app.client(), &jeton, &champs).await;
        assert_eq!(reponse.status, StatusCode::BAD_REQUEST, "{refuse}");
        assert!(
            reponse
                .body
                .contains(&dashu::noms::REFUS.replace('\'', "&#39;")),
            "{refuse}"
        );
        assert_eq!(nom("lea@ecole-a.test").await, None, "{refuse}");
    }
    let mut champs = BONS.to_vec();
    champs.push(("username", "Léa.D"));
    assert_eq!(
        confirmer(&mut p.app.client(), &jeton, &champs).await.status,
        StatusCode::BAD_REQUEST,
        "accent"
    );
    let mut champs = BONS.to_vec();
    champs.push(("username", "Lea.D"));
    let reponse = confirmer(&mut p.app.client(), &jeton, &champs).await;
    assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{}", reponse.body);
    assert_eq!(nom("lea@ecole-a.test").await.as_deref(), Some("lea.d"));
}

#[tokio::test]
async fn une_adresse_suspendue_puis_supprimee_ne_se_reinscrit_pas() {
    let mut p = pilote().await;
    p.app = p.app.avec_signalement();
    let eleve = "eleve@ecole-a.test";
    crate::empreintes::suspendu_puis_parti(&p.app, eleve, Some(p.a)).await;
    // La demande ne dit rien : même réponse que pour une autre adresse.
    let refusee = demander(&p.app, &p.lien_a, "eleve+2@ecole-a.test").await;
    let autre = demander(&p.app, &p.lien_a, "autre@ecole-a.test").await;
    assert_eq!((refusee.status, &refusee.body), (autre.status, &autre.body));
    let messages = attendre(&p.faux, 2).await;
    let jeton = |a: &str| jeton_du(messages.iter().find(|m| m.a == [a]).unwrap());
    let mut c = p.app.client();
    let reponse = confirmer(&mut c, &jeton(eleve), &BONS).await;
    assert!(
        reponse
            .body
            .contains("Cette adresse ne peut pas ouvrir de compte pour le moment"),
        "{}",
        reponse.body
    );
    let comptes = "SELECT count(*) FROM users WHERE email = 'eleve@ecole-a.test'";
    assert_eq!(nombre(&p.app, comptes).await, 0);
    let mut c = p.app.client();
    let reponse = confirmer(&mut c, &jeton("autre@ecole-a.test"), &BONS).await;
    assert_eq!(reponse.location(), "/", "{}", reponse.body);
    // Levée : le même jeton, non consommé, ouvre le compte.
    assert!(
        dashu::empreintes::lever(&p.app.state.db, eleve)
            .await
            .unwrap()
    );
    let mut c = p.app.client();
    let reponse = confirmer(&mut c, &jeton(eleve), &BONS).await;
    assert_eq!(reponse.location(), "/", "{}", reponse.body);
}

#[tokio::test]
async fn l_inscription_sur_un_ordinateur_partage() {
    let p = pilote().await;
    demander(&p.app, &p.lien_a, "eleve@ecole-a.test").await;
    let jeton = jeton_du(&attendre(&p.faux, 1).await[0]);
    let mut c = p.app.client();
    let champs = [&BONS[..], &[("partage", "on")]].concat();
    let reponse = confirmer(&mut c, &jeton, &champs).await;
    assert_eq!(reponse.location(), "/", "{}", reponse.body);
    crate::ordinateur_partage::verifier(&p.app, &c, &reponse, true).await;
}

/// Le compte neuf est dans le groupe de sa classe, avec son emploi du temps,
/// sans lien à coller ni invitation à accepter.
#[tokio::test]
async fn le_compte_neuf_entre_dans_le_groupe_de_sa_classe() {
    let p = pilote().await;
    let db = &p.app.state.db;
    let camille = async |adresse: &str, deja: usize| {
        let mut c = p.app.client();
        demander(&p.app, &p.lien_a, adresse).await;
        let recus = attendre(&p.faux, deja + 1).await;
        let jeton = jeton_du(recus.last().unwrap());
        let page = c.get(&format!("/inscription/confirmer?t={jeton}")).await;
        (c, jeton, page.body)
    };
    // Une déléguée, inscrite avant que le groupe existe.
    let (mut deleguee, jeton, page) = camille("deleguee@ecole-a.test", 0).await;
    assert!(!page.contains("Tu entres aussi"));
    confirmer(&mut deleguee, &jeton, &BONS).await;
    let numero = p.app.user_id("deleguee@ecole-a.test").await;
    let groupe: i64 = sqlx::query_scalar(
        "INSERT INTO spaces (user_id, slug, name, color, icon, position)
         VALUES (?, 'b3', 'B3 Dev', 'blue', 'school', 9) RETURNING id",
    )
    .bind(numero)
    .fetch_one(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO calendar_sources (user_id, space_id, name, ical_url, created_at, partagee)
         VALUES (?, ?, 'Cours', 'https://exemple.test/a.ics', 0, 1)",
    )
    .bind(numero)
    .bind(groupe)
    .execute(db)
    .await
    .unwrap();

    // Refusés : une autre école, l'administrateur d'école, Perso, un inconnu.
    let espace = async |adresse: &str, slug: &str| -> i64 {
        sqlx::query_scalar(
            "SELECT s.id FROM spaces s JOIN users u ON u.id = s.user_id WHERE u.email = ? AND s.slug = ?",
        )
        .bind(adresse)
        .bind(slug)
        .fetch_one(db)
        .await
        .unwrap()
    };
    let (autre, _) = ecole(&p.app, "École B", "ecole-b.test", ADMIN_B).await;
    p.app.add_user(ADMIN_A).await;
    assert!(
        organisations::groupe_regler(db, autre, Some(groupe))
            .await
            .is_err()
    );
    let a_l_admin: i64 = sqlx::query_scalar(
        "INSERT INTO spaces (user_id, slug, name, color, icon, position)
         SELECT id, 'adm', 'Admin', 'blue', 'school', 9 FROM users WHERE email = ? RETURNING id",
    )
    .bind(ADMIN_A)
    .fetch_one(db)
    .await
    .unwrap();
    let perso = espace("deleguee@ecole-a.test", "perso").await;
    for refuse in [a_l_admin, perso, 987_654] {
        assert!(
            organisations::groupe_regler(db, p.a, Some(refuse))
                .await
                .is_err(),
            "{refuse}"
        );
    }
    let (ok, _, err) = p.app.run_binary(&[
        "organisation",
        "groupe",
        &p.a.to_string(),
        &groupe.to_string(),
    ]);
    assert!(ok, "{err}");

    // La page le dit avant ; le compte y est après, sans invitation en attente.
    let (mut c, jeton, page) = camille("camille@ecole-a.test", 1).await;
    assert!(
        page.contains("Tu entres aussi dans le groupe « B3 Dev »"),
        "{page}"
    );
    assert_eq!(confirmer(&mut c, &jeton, &BONS).await.location(), "/");
    let compte = p.app.user_id("camille@ecole-a.test").await;
    for (quoi, attendu) in [
        (
            format!(
                "SELECT count(*) FROM space_members WHERE user_id = {compte} AND space_id = {groupe}"
            ),
            1,
        ),
        (
            format!("SELECT count(*) FROM agendas_vus WHERE user_id = {compte}"),
            1,
        ),
        ("SELECT count(*) FROM space_invitations".to_string(), 0),
    ] {
        assert_eq!(nombre(&p.app, &quoi).await, attendu, "{quoi}");
    }
    // Il arrive chez lui, dans Perso, pas au milieu du groupe.
    let accueil = c.get("/").await.body;
    assert!(
        accueil.contains("<title>Accueil · Survol</title>")
            || accueil.contains("<title>Accueil · Perso"),
        "{accueil}"
    );
    assert!(!accueil.contains("Ajoute ton agenda"), "{accueil}");
    assert!(accueil.contains("data-rappel data-key="), "{accueil}");

    // Archivé, le groupe n'est plus ni promis ni rejoint ; le compte naît quand même.
    sqlx::query("UPDATE spaces SET archived_at = 1 WHERE id = ?")
        .bind(groupe)
        .execute(db)
        .await
        .unwrap();
    let (mut c, jeton, page) = camille("noa@ecole-a.test", 2).await;
    assert!(!page.contains("Tu entres aussi"));
    assert_eq!(confirmer(&mut c, &jeton, &BONS).await.location(), "/");
    assert_eq!(
        nombre(
            &p.app,
            &format!("SELECT count(*) FROM space_members WHERE space_id = {groupe}")
        )
        .await,
        1
    );
    assert!(organisations::croisements(db).await.unwrap().is_empty());
}

/// Prénom et nom suffisent : le nom d'utilisateur en vient, sans accents ni
/// doublon, et l'Accueil ne redemande rien.
#[tokio::test]
async fn le_nom_d_utilisateur_vient_du_prenom_et_du_nom() {
    let p = pilote().await;
    for (n, attendu) in ["leo.dupre", "leo.dupre2"].into_iter().enumerate() {
        let adresse = format!("xk{n}@ecole-a.test");
        demander(&p.app, &p.lien_a, &adresse).await;
        let jeton = jeton_du(attendre(&p.faux, n + 1).await.last().unwrap());
        let mut c = p.app.client();
        let mut champs = BONS.to_vec();
        champs.extend([
            ("first_name", " Léo "),
            ("last_name", "Dupré"),
            ("username", ""),
        ]);
        // Un prénom refusé ne crée rien, et la page garde le reste.
        let long = "a".repeat(200);
        let mut trop = champs.clone();
        trop[3].1 = &long;
        let refus = confirmer_brut(&mut c, &jeton, &trop).await;
        assert_eq!(refus.status, StatusCode::BAD_REQUEST);
        assert!(refus.body.contains("value=\"Dupré\""), "{}", refus.body);

        let reponse = confirmer_brut(&mut c, &jeton, &champs).await;
        assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{}", reponse.body);
        let garde: (String, String, String) =
            sqlx::query_as("SELECT first_name, last_name, username FROM users WHERE email = ?")
                .bind(&adresse)
                .fetch_one(&p.app.state.db)
                .await
                .unwrap();
        assert_eq!(garde, ("Léo".into(), "Dupré".into(), attendu.into()));
        assert!(!c.get("/").await.body.contains("id=\"profil\""));
    }
}
