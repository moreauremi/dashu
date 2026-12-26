//! « Ordinateur partagé » (src/auth/partage.rs) : le cookie sans durée, la fin
//! deux heures après le dernier geste, chaque chemin de connexion, et ce qui ne
//! passe pas à la connexion suivante. L'horloge n'attend pas : les tests
//! écrivent la fin de la session en base.

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use dashu::auth::google::GoogleOidc;
use dashu::config::{GoogleConfig, GoogleEndpoints};
use openidconnect::IssuerUrl;
use openidconnect::core::CoreProviderMetadata;
use tower_sessions::cookie::time::{Duration, OffsetDateTime};
use tower_sessions::{ExpiredDeletion, Session, SessionStore};

use crate::common::entra::{CLIENT_ID, CLIENT_SECRET, FauxEntra, Jeton};
use crate::common::smtp::FauxSmtp;
use crate::common::{
    ALICE, API_TOKEN, BOB, Client, PASSWORD, TestApp, TestResponse, captured_logs, device,
    fake_service, subscription,
};
use crate::microsoft::{creer_nom, csrf_de, depart_de, membre_a, pilote, revenir};
use crate::notes_direct::{note_in, open, recv, recv_type, send};
use crate::rejoindre::{attendre, jeton_du};
use crate::tableaux;

const TRENTE_JOURS: i64 = 30 * 24 * 60;

fn id(c: &Client) -> String {
    let cookie = c.session_cookie().expect("cookie de session");
    cookie[cookie.len() - 22..].to_string()
}

/// Minutes avant la fin de cette session, d'après la base ; `None` : fermée.
async fn reste(app: &TestApp, session: &str) -> Option<i64> {
    let fin: Option<OffsetDateTime> =
        sqlx::query_scalar("SELECT expiry_date FROM sessions WHERE id = ?")
            .bind(session)
            .fetch_optional(&app.state.db)
            .await
            .unwrap();
    fin.map(|fin| ((fin - OffsetDateTime::now_utc()).as_seconds_f64() / 60.0).round() as i64)
}

/// La fin de la session, dans `minutes` (négatif : passée).
pub(crate) async fn finir_dans(app: &TestApp, c: &Client, minutes: i64) {
    let fait = sqlx::query("UPDATE sessions SET expiry_date = ? WHERE id = ?")
        .bind(OffsetDateTime::now_utc() + Duration::minutes(minutes))
        .bind(id(c))
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(fait.rows_affected(), 1);
}

/// La page de connexion, la case ou non.
async fn envoyer(c: &mut Client, email: &str, partage: bool) -> TestResponse {
    let csrf = csrf_de(&c.get("/login").await);
    let mut form = vec![
        ("_csrf", csrf.as_str()),
        ("email", email),
        ("password", PASSWORD),
    ];
    if partage {
        form.push(("partage", "on"));
    }
    let reponse = c.post_without_csrf("/login", &form).await;
    assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{}", reponse.body);
    reponse
}

/// [`envoyer`], puis une page (pour le jeton CSRF).
pub(crate) async fn connecter(c: &mut Client, email: &str, partage: bool) -> TestResponse {
    let reponse = envoyer(c, email, partage).await;
    c.csrf = None;
    c.get("/plus").await;
    reponse
}

/// La réponse d'une connexion : cookie et fin de session, dans les deux cas.
pub(crate) async fn verifier(app: &TestApp, c: &Client, reponse: &TestResponse, partage: bool) {
    let cookie = reponse.header("set-cookie");
    assert!(cookie.starts_with("dashu="), "{cookie}");
    assert!(cookie.contains("HttpOnly"), "{cookie}");
    assert!(cookie.contains("SameSite=Lax"), "{cookie}");
    assert!(!cookie.contains("Expires="), "{cookie}");
    assert_eq!(cookie.contains("Max-Age="), !partage, "{cookie}");
    let attendu = if partage { 120 } else { TRENTE_JOURS };
    assert_eq!(reste(app, &id(c)).await, Some(attendu));
}

#[tokio::test]
async fn la_case_change_le_cookie_et_la_duree() {
    let app = TestApp::new().await;
    let mut c = app.client();
    let page = c.get("/login").await;
    assert!(page.body.contains("Ordinateur partagé"));
    assert!(!page.body.contains(" checked"), "décochée d'office");

    // Décochée : comme avant.
    let reponse = connecter(&mut c, ALICE, false).await;
    verifier(&app, &c, &reponse, false).await;
    let page = c.get("/plus").await;
    assert!(!page.body.contains("data-partage"));
    assert_ne!(page.header("cache-control"), "no-store");

    // Un mot de passe refusé garde la case cochée.
    let mut c = app.client();
    let csrf = csrf_de(&c.get("/login").await);
    let refus = c
        .post_without_csrf(
            "/login",
            &[
                ("_csrf", &csrf),
                ("email", ALICE),
                ("password", "pas le bon mot de passe"),
                ("partage", "on"),
            ],
        )
        .await;
    assert_eq!(refus.status, StatusCode::UNAUTHORIZED);
    assert!(refus.body.contains(" checked"), "{}", refus.body);

    // Cochée.
    let anonyme = id(&c);
    let reponse = connecter(&mut c, ALICE, true).await;
    verifier(&app, &c, &reponse, true).await;
    assert_ne!(id(&c), anonyme, "l'identifiant change à la connexion");
    let page = c.get("/plus").await;
    assert!(page.body.contains("data-partage"));
    assert!(page.body.contains("<small>Ordinateur partagé</small>"));
    assert_eq!(page.header("cache-control"), "no-store");
    let cookie = page.header("set-cookie");
    assert!(cookie.starts_with("dashu="), "{cookie}");
    assert!(!cookie.contains("Max-Age="), "{cookie}");
}

#[tokio::test]
async fn seul_un_geste_repousse_la_fin() {
    let app = TestApp::new().await;
    let mut c = app.client();
    connecter(&mut c, ALICE, true).await;
    finir_dans(&app, &c, 30).await;

    // Pages, fragments, veille de la page, flux : la page seule ne tient rien.
    for page in ["/", "/plus", "/files?dossier=espace"] {
        assert_eq!(c.get(page).await.status, StatusCode::OK, "{page}");
        assert_eq!(reste(&app, &id(&c)).await, Some(30), "{page}");
    }
    c.get_fragment("/notes").await;
    assert_eq!(c.get("/session").await.status, StatusCode::NO_CONTENT);
    // Une session modifiée (message flash, espace actif) non plus.
    c.post("/visite", &[]).await;
    assert_eq!(reste(&app, &id(&c)).await, Some(30));

    // Un geste sans le jeton de la page : refusé, sans effet.
    let refus = c.post_without_csrf("/session", &[]).await;
    assert_eq!(refus.status, StatusCode::FORBIDDEN);
    assert_eq!(reste(&app, &id(&c)).await, Some(30));

    assert_eq!(c.post("/session", &[]).await.status, StatusCode::NO_CONTENT);
    assert_eq!(reste(&app, &id(&c)).await, Some(120));

    // Passée, la fin ne se repousse plus, et plus rien ne s'ouvre.
    finir_dans(&app, &c, -1).await;
    let session = id(&c);
    assert_ne!(c.post("/session", &[]).await.status, StatusCode::NO_CONTENT);
    assert_eq!(reste(&app, &session).await, Some(-1));
    assert_eq!(c.get("/notes").await.location(), "/login");
}

#[tokio::test]
async fn un_geste_ne_change_rien_a_une_session_ordinaire() {
    let app = TestApp::new().await;
    let mut c = app.client();
    connecter(&mut c, ALICE, false).await;
    finir_dans(&app, &c, 600).await;
    assert_eq!(c.post("/session", &[]).await.status, StatusCode::NO_CONTENT);
    assert_eq!(reste(&app, &id(&c)).await, Some(600));
    // Une page, elle, la repousse : 30 jours glissants, comme avant.
    c.get("/plus").await;
    assert_eq!(reste(&app, &id(&c)).await, Some(TRENTE_JOURS));
}

#[tokio::test]
async fn la_deconnexion_ne_laisse_ni_session_ni_choix() {
    let app = TestApp::new().await;
    let mut c = app.client();
    connecter(&mut c, ALICE, true).await;
    let (session, cookie, csrf) = (id(&c), c.session_cookie().unwrap().clone(), c.csrf.clone());
    let sortie = c.post("/logout", &[]).await;
    assert_eq!(sortie.location(), "/login?compte=sorti");
    assert_eq!(reste(&app, &session).await, None);
    let page = c.get("/login?compte=sorti").await;
    assert!(page.body.contains("Tu es déconnecté de Survol."));
    assert!(!page.body.contains(" checked"));

    // Un geste arrivé après coup ne compte plus.
    c.set_session_cookie(&cookie);
    c.csrf = csrf;
    assert_ne!(c.post("/session", &[]).await.status, StatusCode::NO_CONTENT);
    assert_eq!(reste(&app, &session).await, None);

    // La connexion suivante repart sans la case, après une déconnexion…
    let mut c = app.client();
    connecter(&mut c, ALICE, true).await;
    c.post("/logout", &[]).await;
    let reponse = connecter(&mut c, BOB, false).await;
    verifier(&app, &c, &reponse, false).await;
    assert!(!c.get("/plus").await.body.contains("data-partage"));
    assert_eq!(c.post("/logout", &[]).await.location(), "/login");
}

#[tokio::test]
async fn les_notifications_ne_restent_pas_sur_un_ordinateur_partage() {
    let app = TestApp::new().await;
    let (service, _) = fake_service(&app).await;
    let mut c = app.client();
    let abonnes = async || -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM push_subscriptions")
            .fetch_one(&app.state.db)
            .await
            .unwrap()
    };
    let appareil = device();
    let demande = subscription(&format!("{service}/a"), &appareil);
    let chemin = "/settings/notifications/abonnement";
    const DUREE: &str = "pendant 30 jours, cet appareil est déconnecté";

    // Le même navigateur, abonné par une session ordinaire puis repris en
    // partagé sans déconnexion : l'abonnement part avec l'ancienne session.
    connecter(&mut c, ALICE, false).await;
    let reponse = c.post_json(chemin, &demande).await;
    assert_eq!(reponse.status, StatusCode::NO_CONTENT, "{}", reponse.body);
    assert_eq!(abonnes().await, 1);
    assert!(c.get("/settings/notifications").await.body.contains(DUREE));
    let csrf = c.csrf.clone().unwrap();
    let reponse = c
        .post_without_csrf(
            "/login",
            &[
                ("_csrf", &csrf),
                ("email", ALICE),
                ("password", PASSWORD),
                ("partage", "on"),
            ],
        )
        .await;
    assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{}", reponse.body);
    assert_eq!(abonnes().await, 0);

    c.csrf = None;
    c.get("/plus").await;
    let refus = c.post_json(chemin, &demande).await;
    assert_eq!(refus.status, StatusCode::BAD_REQUEST);
    assert_eq!(abonnes().await, 0);
    assert!(!c.get("/settings/notifications").await.body.contains(DUREE));
}

#[tokio::test]
async fn un_canal_ouvert_se_ferme_a_l_echeance() {
    let app = TestApp::new().await;
    let addr = app.serve().await;
    let mut c = app.client();
    connecter(&mut c, ALICE, true).await;
    let note = note_in(&app, ALICE, "perso", "texte").await;
    let mut ws = open(addr, &c, note, None).await.expect("canal ouvert");
    assert!(!recv_type(&mut ws, "init").await.is_null());
    finir_dans(&app, &c, 30).await;
    // Le canal ne repousse pas la fin.
    send(
        &mut ws,
        serde_json::json!({ "type": "title", "title": "a" }),
    )
    .await;
    assert_eq!(reste(&app, &id(&c)).await, Some(30));

    finir_dans(&app, &c, -1).await;
    send(
        &mut ws,
        serde_json::json!({ "type": "title", "title": "a" }),
    )
    .await;
    for _ in 0..10 {
        if recv(&mut ws).await.is_null() {
            return;
        }
    }
    panic!("le canal est resté ouvert");
}

/// Connexion, lien d'école et création de compte par Microsoft.
#[tokio::test]
async fn microsoft_garde_le_choix_pendant_l_aller_retour() {
    let p = pilote().await;
    for partage in [true, false] {
        let mut c = p.app.client();
        let csrf = csrf_de(&c.get("/login").await);
        let mut form = vec![("_csrf", csrf.as_str())];
        if partage {
            form.push(("partage", "on"));
        }
        let depart = depart_de(&c.post_without_csrf("/auth/microsoft", &form).await);
        let jeton = membre_a(&p, &depart, "oid-partage", "partage@ecole-a.test");
        let mut reponse = revenir(&p, &mut c, &depart, &jeton).await;
        if partage {
            // Le premier passage crée le compte : la page montre le choix, et
            // son envoi décide.
            assert_eq!(reponse.location(), "/auth/microsoft/creer");
            let page = c.get("/auth/microsoft/creer").await;
            assert!(
                page.body
                    .contains("aria-describedby=\"partage-aide\" checked")
            );
            reponse = creer_nom(&mut c, true, Some("eleve.partage")).await;
            // Le formulaire d'essai n'envoie pas la case : décochée à la main.
            assert_eq!(reponse.location(), "/", "{}", reponse.body);
            verifier(&p.app, &c, &reponse, false).await;

            // Le compte existe : le retour connecte tout de suite.
            let mut c = p.app.client();
            let csrf = csrf_de(&c.get("/login").await);
            let form = [("_csrf", csrf.as_str()), ("partage", "on")];
            let depart = depart_de(&c.post_without_csrf("/auth/microsoft", &form).await);
            let jeton = membre_a(&p, &depart, "oid-partage", "partage@ecole-a.test");
            let reponse = revenir(&p, &mut c, &depart, &jeton).await;
            assert_eq!(reponse.location(), "/", "{}", reponse.body);
            verifier(&p.app, &c, &reponse, true).await;
        } else {
            verifier(&p.app, &c, &reponse, false).await;
        }
    }
}

#[tokio::test]
async fn microsoft_par_le_lien_de_l_ecole_et_a_la_creation() {
    let p = pilote().await;
    let mut c = p.app.client();
    let chemin = format!("/rejoindre/{}", p.lien_a);
    let page = c.get(&chemin).await;
    assert!(page.body.contains("name=\"partage\""));
    let csrf = csrf_de(&page);
    let depart = depart_de(
        &c.post_without_csrf(
            &format!("{chemin}/microsoft"),
            &[("_csrf", &csrf), ("partage", "on")],
        )
        .await,
    );
    let jeton = membre_a(&p, &depart, "oid-lien-partage", "lien@ecole-a.test");
    revenir(&p, &mut c, &depart, &jeton).await;
    let page = c.get("/auth/microsoft/creer").await;
    assert!(
        page.body
            .contains("aria-describedby=\"partage-aide\" checked")
    );
    let csrf = csrf_de(&page);
    let reponse = c
        .post_without_csrf(
            "/auth/microsoft/creer",
            &[
                ("_csrf", csrf.as_str()),
                ("username", "lien.partage"),
                ("adulte", "on"),
                ("cgu", "on"),
                ("partage", "on"),
            ],
        )
        .await;
    assert_eq!(reponse.location(), "/", "{}", reponse.body);
    verifier(&p.app, &c, &reponse, true).await;
}

/// Alice et Bob, Google branché sur le faux émetteur, et l'adresse de celui-ci.
async fn avec_google() -> (TestApp, FauxEntra, String) {
    let faux = FauxEntra::demarrer().await;
    let mut app = TestApp::new().await;
    let google = GoogleOidc::new(
        &GoogleConfig {
            client_id: CLIENT_ID.into(),
            client_secret: CLIENT_SECRET.into(),
            endpoints: GoogleEndpoints::at(&faux.base),
        },
        &app.state.config.base_url,
    )
    .unwrap();
    let emetteur = format!("{}/google/v2.0", faux.base);
    google.metadonnees_d_essai(
        CoreProviderMetadata::discover_async(
            IssuerUrl::new(emetteur.clone()).unwrap(),
            &openidconnect::reqwest::Client::new(),
        )
        .await
        .unwrap(),
    );
    app.state.google = Some(google);
    app.refaire_le_routeur();
    (app, faux, emetteur)
}

/// Google entier : départ, échange, retour.
#[tokio::test]
async fn google_garde_le_choix_pendant_l_aller_retour() {
    let (app, faux, emetteur) = avec_google().await;
    let retour = format!("{}/auth/google/callback", app.state.config.base_url);

    // Le bouton de la connexion (POST), l'adresse que rend l'invitation (GET).
    for (partage, par_adresse) in [(true, false), (true, true), (false, false), (false, true)] {
        let mut c = app.client();
        let csrf = csrf_de(&c.get("/login").await);
        let mut form = vec![("_csrf", csrf.as_str()), ("email", ""), ("password", "")];
        if partage {
            form.push(("partage", "on"));
        }
        let depart = depart_de(&match (par_adresse, partage) {
            (true, true) => c.get("/auth/google?partage=on").await,
            (true, false) => c.get("/auth/google").await,
            (false, _) => c.post_without_csrf("/auth/google", &form).await,
        });
        // Google demande toujours quel compte ouvrir.
        assert_eq!(depart.param("prompt").as_deref(), Some("select_account"));
        let (state, nonce, challenge) = (
            depart.param("state").unwrap(),
            depart.param("nonce").unwrap(),
            depart.param("code_challenge").unwrap(),
        );
        let mut jeton = Jeton::membre(&faux.base, "google", &nonce, "sans-objet", ALICE);
        jeton.iss = emetteur.clone();
        jeton.email = Some(ALICE.into());
        let code = format!("code-{state}");
        faux.emettre(&code, &jeton, &challenge, &retour);
        let chemin = format!("/auth/google/callback?code={code}&state={state}");
        // Le choix ne se change pas au retour.
        let ajout = if partage { "&partage=" } else { "&partage=on" };
        let reponse = c.get(&format!("{chemin}{ajout}")).await;
        assert_eq!(reponse.location(), "/", "{}", reponse.body);
        verifier(&app, &c, &reponse, partage).await;
    }
}

#[tokio::test]
async fn nouveau_mot_de_passe_sur_un_ordinateur_partage() {
    let faux = FauxSmtp::demarrer().await;
    let app = TestApp::pilote(faux.config()).await;
    crate::reinit::demander(&app, ALICE).await;
    let jeton = jeton_du(&attendre(&faux, 1).await[0]);
    let mut c = app.client();
    let csrf = csrf_de(&c.get(&format!("/mot-de-passe/nouveau?t={jeton}")).await);
    let reponse = c
        .post_without_csrf(
            "/mot-de-passe/nouveau",
            &[
                ("_csrf", csrf.as_str()),
                ("t", &jeton),
                ("password", crate::reinit::NOUVEAU),
                ("password2", crate::reinit::NOUVEAU),
                ("partage", "on"),
            ],
        )
        .await;
    assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{}", reponse.body);
    verifier(&app, &c, &reponse, true).await;
}

const COCHEE: &str = "aria-describedby=\"partage-aide\" checked";

#[tokio::test]
async fn la_case_revient_cochee_apres_se_reconnecter_ou_un_retour_rate() {
    // « Se reconnecter » ferme la session ; la case suit, et reste décochable.
    let app = TestApp::new().await;
    for partage in [true, false] {
        let mut c = app.client();
        connecter(&mut c, ALICE, partage).await;
        let r = c
            .post("/settings/reconnexion", &[("page", "suppression")])
            .await;
        assert_eq!(r.location(), "/login", "{}", r.body);
        assert_eq!(c.get("/login").await.body.contains(COCHEE), partage);
        let reponse = envoyer(&mut c, ALICE, false).await;
        verifier(&app, &c, &reponse, false).await;
        // Le choix d'avant ne reste pas dans la session ouverte.
        c.csrf = None;
        c.get("/plus").await;
        c.post("/logout", &[]).await;
        assert!(!c.get("/login").await.body.contains(COCHEE));
    }

    // Google, puis Microsoft, reviennent sans code.
    let (app, _faux, _) = avec_google().await;
    let p = pilote().await;
    for (app, fournisseur) in [(&app, "google"), (&p.app, "microsoft")] {
        for partage in [true, false] {
            let mut c = app.client();
            let csrf = csrf_de(&c.get("/login").await);
            let mut form = vec![("_csrf", csrf.as_str())];
            if partage {
                form.push(("partage", "on"));
            }
            let depart = c
                .post_without_csrf(&format!("/auth/{fournisseur}"), &form)
                .await;
            let state = depart_de(&depart).param("state").unwrap();
            let r = c
                .get(&format!(
                    "/auth/{fournisseur}/callback?error=server_error&state={state}"
                ))
                .await;
            assert_eq!(r.location(), format!("/login?e={fournisseur}"));
            let page = c.get(r.location()).await;
            assert_eq!(page.body.contains(COCHEE), partage, "{fournisseur}");
        }
    }
}

/// Une page se prépare pendant que la session est effacée : elle le reste.
#[tokio::test]
async fn une_session_effacee_ne_revient_pas() {
    for partage in [false, true] {
        let app = TestApp::new().await;
        // Pendant la requête : la première page note l'appareil, et ce
        // déclencheur efface alors la session, déjà lue.
        let mut c = app.client();
        envoyer(&mut c, ALICE, partage).await;
        let session = id(&c);
        assert!(reste(&app, &session).await.is_some());
        sqlx::raw_sql(
            "CREATE TRIGGER deconnexion AFTER INSERT ON user_sessions
             BEGIN DELETE FROM sessions WHERE id = NEW.session_id; END",
        )
        .execute(&app.state.db)
        .await
        .unwrap();
        assert_eq!(c.get("/plus").await.status, StatusCode::OK);
        assert_eq!(reste(&app, &session).await, None, "partage : {partage}");
        assert_eq!(c.get("/plus").await.location(), "/login");
        sqlx::raw_sql("DROP TRIGGER deconnexion")
            .execute(&app.state.db)
            .await
            .unwrap();

        // Au dernier moment : la session est lue et changée, elle est effacée,
        // puis elle s'enregistre.
        for fin in ["déconnexion", "les autres appareils", "inactivité"] {
            let app = TestApp::new().await;
            let mut c = app.client();
            connecter(&mut c, ALICE, partage).await;
            let (session, cookie) = (id(&c), c.session_cookie().unwrap().clone());
            let magasin = Arc::new(dashu::db::Sessions::new(&app.state.db));
            let page = Session::new(Some(session.parse().unwrap()), magasin, None);
            page.insert("essai", 1).await.unwrap();
            match fin {
                "déconnexion" => {
                    c.post("/logout", &[]).await;
                }
                "les autres appareils" => {
                    let mut autre = app.logged_in(ALICE).await;
                    let r = autre.post("/settings/sessions/revoke-others", &[]).await;
                    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
                }
                _ => {
                    // Échue, puis le ménage de chaque heure.
                    finir_dans(&app, &c, -1).await;
                    dashu::db::session_store(&app.state.db)
                        .delete_expired()
                        .await
                        .unwrap();
                }
            }
            page.save().await.unwrap();
            assert_eq!(reste(&app, &session).await, None, "{fin}, {partage}");
            c.set_session_cookie(&cookie);
            assert_eq!(
                c.get("/plus").await.location(),
                "/login",
                "{fin}, {partage}"
            );
        }
    }
}

/// Une session échue mais pas encore effacée ne se rouvre pas.
#[tokio::test]
async fn une_session_echue_ne_se_prolonge_pas() {
    for partage in [false, true] {
        let app = TestApp::new().await;
        let mut c = app.client();
        connecter(&mut c, ALICE, partage).await;
        finir_dans(&app, &c, -1).await;
        let session = id(&c);
        assert_eq!(c.get("/plus").await.location(), "/login");
        assert_eq!(reste(&app, &session).await, Some(-1), "{partage}");
    }
}

/// Une session écrite par le magasin de la bibliothèque, celui d'avant
/// `db::Sessions` : elle reste ouverte, garde son identifiant et ses 30 jours,
/// et ce magasin la relit ensuite.
#[tokio::test]
async fn une_session_deja_ouverte_reste_ouverte_apres_la_mise_a_jour() {
    let app = TestApp::new().await;
    let mut c = app.client();
    connecter(&mut c, ALICE, false).await;
    let session = id(&c);
    let cle = session.parse().unwrap();
    let ancien = dashu::db::session_store(&app.state.db);
    let mut fiche = ancien.load(&cle).await.unwrap().unwrap();
    fiche.expiry_date = OffsetDateTime::now_utc() + Duration::days(12);
    ancien.save(&fiche).await.unwrap();
    assert_eq!(reste(&app, &session).await, Some(12 * 24 * 60));

    let page = c.get("/plus").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.body.contains("data-partage"));
    assert_eq!(id(&c), session);
    assert_eq!(reste(&app, &session).await, Some(TRENTE_JOURS));
    let relue = ancien.load(&cle).await.unwrap().unwrap();
    assert_eq!(relue.data, fiche.data);
}

#[tokio::test]
async fn la_page_demandee_avant_la_connexion() {
    let app = TestApp::new().await;
    // (case cochée, page de fin d'une session partagée vue, arrivée)
    for (partage, sortie, arrivee) in [
        (false, false, "/notes/34"),
        (true, false, "/"),
        (false, true, "/"),
    ] {
        let mut c = app.client();
        assert_eq!(c.get("/notes/34").await.location(), "/login");
        if sortie {
            c.get("/login?compte=sorti").await;
        }
        let reponse = envoyer(&mut c, BOB, partage).await;
        assert_eq!(reponse.location(), arrivee, "{partage} {sortie}");
    }
}

#[tokio::test]
async fn le_navigateur_ne_garde_ni_photo_ni_cache() {
    let app = TestApp::new().await;
    let mut png = Vec::new();
    image::DynamicImage::new_rgb8(8, 8)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let (statut, _, _) = app
        .api_bytes(
            Method::PUT,
            "/api/v1/settings/avatar",
            Some(png),
            Some(API_TOKEN),
        )
        .await;
    assert_eq!(statut, StatusCode::NO_CONTENT);
    for partage in [true, false] {
        let mut c = app.client();
        connecter(&mut c, ALICE, partage).await;
        let photo = c.get("/profile/avatar").await;
        assert_eq!(photo.status, StatusCode::OK);
        assert_eq!(photo.header("cache-control") == "no-store", partage);
        // « Se déconnecter » vide le cache dans les deux cas.
        let sortie = c.post("/logout", &[]).await;
        assert_eq!(sortie.status, StatusCode::SEE_OTHER);
        assert_eq!(sortie.header("clear-site-data"), "\"cache\"");
    }
}

#[tokio::test]
async fn le_depart_vers_google_exige_le_jeton_et_ne_garde_pas_la_saisie() {
    let journaux = captured_logs();
    let (app, _faux, _) = avec_google().await;
    let mut c = app.client();
    let csrf = csrf_de(&c.get("/login").await);
    let refus = c
        .post_without_csrf("/auth/google", &[("partage", "on")])
        .await;
    assert_eq!(refus.status, StatusCode::FORBIDDEN);

    let (adresse, secret) = ("saisie-google@example.test", "saisie-google-9f2c71");
    let depart = c
        .post_without_csrf(
            "/auth/google",
            &[("_csrf", &csrf), ("email", adresse), ("password", secret)],
        )
        .await;
    assert_eq!(depart.status, StatusCode::SEE_OTHER);
    assert!(!depart.location().contains("saisie-google"));
    let session: Vec<u8> = sqlx::query_scalar("SELECT data FROM sessions WHERE id = ?")
        .bind(id(&c))
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let journaux = journaux.0.lock().unwrap().clone();
    for texte in [session, journaux] {
        assert!(!String::from_utf8_lossy(&texte).contains("saisie-google"));
    }
}

#[tokio::test]
async fn le_canal_d_un_tableau_finit_avec_la_session() {
    let app = TestApp::new().await;
    let mut alice = tableaux::ouvrir(&app, ALICE).await;
    let espace = app.space_id(ALICE, "perso").await;
    let tableau = tableaux::creer(&mut alice, espace, "Plan").await;
    let addr = app.serve().await;
    let mut c = app.client();
    connecter(&mut c, ALICE, true).await;
    let (mut ws, _) = tableaux::canal(addr, &c, tableau).await;
    finir_dans(&app, &c, -1).await;
    tableaux::envoyer(&mut ws, 1, vec![tableaux::objet("a", 1, 1)]).await;
    tableaux::attendre_la_fin(&mut ws).await;
}
