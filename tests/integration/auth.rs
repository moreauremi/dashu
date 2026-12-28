//! Connexion, sessions, CSRF, anti-bruteforce, espaces.

use crate::app_connexion::{ecrire_session, executer, nombre};
use crate::common::{ALICE, BOB, Client, PASSWORD, TestApp};
use crate::microsoft;
use axum::http::StatusCode;

const BAD_CREDENTIALS: &str = "E-mail ou mot de passe incorrect.";

#[tokio::test]
async fn health_repond_sans_authentification() {
    let app = TestApp::new().await;
    let response = app.client().get("/health").await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.body, "ok");
}

#[tokio::test]
async fn la_page_confidentialite_est_publique() {
    let app = TestApp::new().await;
    let response = app.client().get("/confidentialite").await;
    assert_eq!(response.status, StatusCode::OK);
    assert!(response.body.contains("Confidentialité"));
    // Le lien de la page de connexion y mène.
    let login = app.client().get("/login").await;
    assert!(login.body.contains("href=\"/confidentialite\""));
}

#[tokio::test]
async fn la_page_cgu_est_publique() {
    let app = TestApp::new().await;
    let response = app.client().get("/cgu").await;
    assert_eq!(response.status, StatusCode::OK);
    assert!(response.body.contains("Conditions d'utilisation"));
    assert!(response.body.contains("mailto:support@survol.dev"));
    assert!(response.body.contains("au moins 15 jours avant"));
    assert!(
        response
            .body
            .contains("Revendre, louer ou prêter l'accès à ton compte.")
    );
    // Page ouverte par l'app iPhone : aucun abonnement (règle 3.1.1 d'Apple).
    assert!(!response.body.to_lowercase().contains("abonnement"));
    assert!(
        app.client()
            .get("/login")
            .await
            .body
            .contains("href=\"/cgu\"")
    );
    // Décision de Rémi (20 déc. 2026) : l'assistant de maintenance lit les
    // journaux épurés, sans numéro de compte (avis d'Antoine) ; la page le dit,
    // et dit ce qu'ils ne contiennent pas. Hermès (Venice) n'est plus utilisé.
    let confidentialite = app.client().get("/confidentialite").await.body;
    assert!(!confidentialite.contains("Aucune IA ne lit les journaux"));
    assert!(confidentialite.contains("Ils sont gardés 14 jours."));
    assert!(confidentialite.contains(
        "Ni ton nom, ni ton adresse e-mail, ni ton adresse IP, ni tes contenus, ni ton numéro de compte."
    ));
    assert!(confidentialite.contains("Aucune IA ne lit la base"));
    for retire in ["numéros internes", "Hermès", "Venice"] {
        assert!(!confidentialite.contains(retire), "{retire}");
    }
    assert!(confidentialite.contains("id=\"ecole\""));
}

#[tokio::test]
async fn la_page_mentions_legales_est_publique() {
    let app = TestApp::new().await;
    let response = app.client().get("/mentions-legales").await;
    assert_eq!(response.status, StatusCode::OK);
    assert!(response.body.contains("<h1>Mentions légales</h1>"));
    assert!(response.body.contains("mailto:support@survol.dev"));
    assert!(!response.body.contains("REMPLIR"));
    let login = app.client().get("/login").await.body;
    assert!(login.contains("href=\"/mentions-legales\""));
}

/// Une seule adresse de contact, `support@survol.dev` : aucune adresse Gmail
/// dans les gabarits.
#[test]
fn aucune_adresse_gmail_dans_les_gabarits() {
    fn parcourir(dossier: &std::path::Path) {
        for entree in std::fs::read_dir(dossier).unwrap() {
            let chemin = entree.unwrap().path();
            if chemin.is_dir() {
                parcourir(&chemin);
            } else {
                let texte = std::fs::read_to_string(&chemin).unwrap();
                assert!(!texte.contains("@gmail."), "{}", chemin.display());
            }
        }
    }
    parcourir(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("templates"));
}

#[tokio::test]
async fn pages_protegees_renvoient_vers_la_connexion() {
    let app = TestApp::new().await;
    let mut visitor = app.client();
    for path in [
        "/",
        "/notes",
        "/notes/new",
        "/notes/1",
        "/calendar",
        "/settings",
        "/plus",
        "/styleguide",
        "/widgets/tasks",
    ] {
        let response = visitor.get(path).await;
        assert_eq!(response.status, StatusCode::SEE_OTHER, "{path}");
        assert_eq!(response.location(), "/login", "{path}");
    }
    // Un fragment htmx reçoit un 401 et l'ordre de naviguer vers /login.
    let response = visitor.get_fragment("/widgets/tasks").await;
    assert_eq!(response.status, StatusCode::UNAUTHORIZED);
    assert_eq!(response.header("hx-redirect"), "/login");
}

#[tokio::test]
async fn connexion_par_identifiants() {
    let app = TestApp::new().await;
    let mut alice = app.client();

    let response = alice.login(ALICE, PASSWORD).await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    assert_eq!(response.location(), "/");

    // Le cookie de session est inaccessible au JavaScript et limité au site.
    let cookie = response.header("set-cookie");
    assert!(cookie.contains("HttpOnly"), "{cookie}");
    assert!(cookie.contains("SameSite=Lax"), "{cookie}");

    let dashboard = alice.get("/").await;
    assert_eq!(dashboard.status, StatusCode::OK);
    assert!(dashboard.body.contains(ALICE));
}

#[tokio::test]
async fn l_email_est_insensible_a_la_casse_et_aux_espaces() {
    let app = TestApp::new().await;
    let response = app.client().login("  Alice@Example.TEST ", PASSWORD).await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn meme_message_que_le_compte_existe_ou_non() {
    let app = TestApp::new().await;

    let wrong_password = app.client().login(ALICE, "pas le bon mot de passe").await;
    let unknown_email = app.client().login("personne@example.test", PASSWORD).await;

    for response in [&wrong_password, &unknown_email] {
        assert_eq!(response.status, StatusCode::UNAUTHORIZED);
        assert!(response.body.contains(BAD_CREDENTIALS));
    }
    // Les deux pages d'erreur sont identiques, au jeton CSRF près.
    let strip = |body: &str| {
        let token = crate::common::between(body, "name=\"_csrf\" value=\"", "\"")
            .unwrap_or("")
            .to_string();
        body.replace(&token, "")
            .replace("personne@example.test", "")
            .replace(ALICE, "")
    };
    assert_eq!(strip(&wrong_password.body), strip(&unknown_email.body));
}

#[tokio::test]
async fn email_hors_liste_refuse_meme_avec_le_bon_mot_de_passe() {
    let app = TestApp::new().await;
    // Le compte existe en base, mais son email n'est pas dans ALLOWED_EMAILS.
    app.add_user("intrus@example.test").await;

    let mut intrus = app.client();
    let response = intrus.login("intrus@example.test", PASSWORD).await;
    assert_eq!(response.status, StatusCode::UNAUTHORIZED);
    assert!(response.body.contains(BAD_CREDENTIALS));
    assert_eq!(intrus.get("/").await.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn compte_google_refuse_message_clair() {
    // Retour de Google pour un email hors de ALLOWED_EMAILS (src/auth/google.rs).
    let app = TestApp::new().await;
    let page = app.client().get("/login?e=refuse").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body
            .contains("Ce compte Google n&#39;a pas accès à Survol.")
    );
    assert!(!page.body.contains(BAD_CREDENTIALS));
}

#[tokio::test]
async fn sixieme_tentative_en_une_minute_bloquee() {
    let app = TestApp::new().await;
    let mut attacker = app.client();

    for attempt in 1..=5 {
        let response = attacker.login(ALICE, "mauvais mot de passe").await;
        assert_eq!(
            response.status,
            StatusCode::UNAUTHORIZED,
            "tentative {attempt}"
        );
    }
    let blocked = attacker.login(ALICE, "mauvais mot de passe").await;
    assert_eq!(blocked.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(blocked.body.contains("Trop de tentatives"));

    // Même le bon mot de passe est refusé pendant le blocage…
    assert_eq!(
        attacker.login(ALICE, PASSWORD).await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    // … mais le blocage vaut pour cette adresse IP : un autre visiteur n'est pas touché.
    assert_eq!(
        app.client().login(ALICE, PASSWORD).await.status,
        StatusCode::SEE_OTHER
    );
}

#[tokio::test]
async fn cf_connecting_ip_ignore_hors_relais_local() {
    let app = TestApp::new().await;

    // Accès direct au port : changer d'en-tête à chaque essai ne remet pas
    // le compteur à zéro, c'est l'adresse du pair qui compte.
    let mut attacker = app.client();
    attacker.peer = Some("198.51.100.7:40000".parse().unwrap());
    for attempt in 1..=5 {
        attacker.ip = format!("192.0.2.{attempt}");
        let response = attacker.login(ALICE, "mauvais mot de passe").await;
        assert_eq!(
            response.status,
            StatusCode::UNAUTHORIZED,
            "tentative {attempt}"
        );
    }
    attacker.ip = "192.0.2.99".into();
    let blocked = attacker.login(ALICE, "mauvais mot de passe").await;
    assert_eq!(blocked.status, StatusCode::TOO_MANY_REQUESTS);

    // Derrière un relais local (cloudflared), l'en-tête reste la clé.
    let mut relayed = app.client();
    relayed.peer = Some("127.0.0.1:40000".parse().unwrap());
    for attempt in 1..=6 {
        relayed.ip = format!("192.0.2.{}", 100 + attempt);
        assert_eq!(
            relayed.login(ALICE, "mauvais mot de passe").await.status,
            StatusCode::UNAUTHORIZED,
            "tentative {attempt}"
        );
    }
}

#[tokio::test]
async fn l_identifiant_de_session_change_a_la_connexion() {
    let app = TestApp::new().await;
    let mut alice = app.client();

    alice.get("/login").await;
    let before = alice.session_cookie().cloned().expect("session anonyme");
    alice.login(ALICE, PASSWORD).await;
    let after = alice.session_cookie().cloned().expect("session connectée");
    assert_ne!(before, after);

    // L'ancien identifiant (qu'un attaquant aurait pu fixer) ne donne accès à rien.
    let mut attacker = app.client();
    attacker.set_session_cookie(&before);
    assert_eq!(attacker.get("/").await.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn deconnexion() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let cookie = alice.session_cookie().cloned().unwrap();

    let response = alice.post("/logout", &[]).await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    assert_eq!(response.location(), "/login");
    assert_eq!(alice.get("/").await.status, StatusCode::SEE_OTHER);

    // La session est détruite côté serveur : rejouer l'ancien cookie ne marche pas.
    let mut replay = app.client();
    replay.set_session_cookie(&cookie);
    assert_eq!(replay.get("/").await.status, StatusCode::SEE_OTHER);
}

async fn demander(client: &mut Client, jeton: &str) -> StatusCode {
    client.csrf = Some(jeton.into());
    client.get_fragment("/session").await.status
}

/// `GET /session` (app.js, page revue par « précédent ») : oui pour la page de
/// la session en cours, et pour elle seule.
#[tokio::test]
async fn session_ne_reconnait_que_la_page_de_la_session_en_cours() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.get("/").await;
    let page_d_alice = alice.csrf.clone().expect("jeton de la page");
    assert_eq!(
        demander(&mut alice, &page_d_alice).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(demander(&mut alice, "").await, StatusCode::UNAUTHORIZED);

    // La page d'Alice, revue pendant la session de Bob.
    let mut bob = app.logged_in(BOB).await;
    assert_eq!(
        demander(&mut bob, &page_d_alice).await,
        StatusCode::UNAUTHORIZED
    );

    // Session coupée d'un autre appareil : le cookie est toujours là.
    sqlx::query("UPDATE users SET session_epoch = session_epoch + 1 WHERE email = ?")
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        demander(&mut alice, &page_d_alice).await,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn requete_modifiante_sans_jeton_csrf_refusee() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    // Sans jeton : ce qu'enverrait un formulaire hébergé sur un autre site.
    let response = alice.post_without_csrf("/notes", &[]).await;
    assert_eq!(response.status, StatusCode::FORBIDDEN);
    let response = alice
        .post_without_csrf("/tasks", &[("title", "injectée")])
        .await;
    assert_eq!(response.status, StatusCode::FORBIDDEN);

    // Avec un jeton inventé, dans l'en-tête ou dans le formulaire.
    let real = alice.csrf.replace("0".repeat(64));
    assert_eq!(
        alice.post("/notes", &[]).await.status,
        StatusCode::FORBIDDEN
    );
    let forged = "0".repeat(64);
    let response = alice
        .post_without_csrf("/notes", &[("_csrf", forged.as_str())])
        .await;
    assert_eq!(response.status, StatusCode::FORBIDDEN);

    // Avec le vrai jeton, la même requête passe.
    alice.csrf = real;
    assert_eq!(
        alice.post("/notes", &[]).await.status,
        StatusCode::SEE_OTHER
    );

    let tasks: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tasks")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        tasks, 0,
        "aucune tâche n'a été créée par les requêtes refusées"
    );
}

#[tokio::test]
async fn en_tetes_de_securite() {
    let app = TestApp::new().await;
    let response = app.client().get("/login").await;

    let csp = response.header("content-security-policy");
    assert!(csp.contains("default-src 'self'"), "{csp}");
    assert!(csp.contains("script-src 'self'"), "{csp}");
    assert!(csp.contains("frame-ancestors 'none'"), "{csp}");
    assert!(
        !csp.contains("unsafe-inline") && !csp.contains("unsafe-eval"),
        "{csp}"
    );
    assert_eq!(response.header("x-content-type-options"), "nosniff");
    assert_eq!(response.header("referrer-policy"), "same-origin");
    assert_eq!(response.header("x-frame-options"), "DENY");
}

#[tokio::test]
async fn fichiers_statiques_avec_empreinte_et_cache_d_un_an() {
    let app = TestApp::new().await;
    let mut visitor = app.client();
    let page = visitor.get("/login").await;

    let css = crate::common::between(&page.body, "rel=\"stylesheet\" href=\"", "\"")
        .expect("lien vers le CSS");
    assert!(
        css.starts_with("/static/css/app.") && css.ends_with(".css"),
        "{css}"
    );
    assert_ne!(
        css, "/static/css/app.css",
        "le nom doit contenir une empreinte"
    );

    let response = visitor.get(css).await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(
        response.header("cache-control"),
        "public, max-age=31536000, immutable"
    );
    assert!(response.header("content-type").starts_with("text/css"));
    // Les polices citées dans le CSS portent elles aussi une empreinte.
    assert!(!response.body.contains("/static/fonts/inter-latin.woff2"));
}

#[tokio::test]
async fn polices_atelier_servies_et_prechargees() {
    let app = TestApp::new().await;
    let mut visitor = app.client();
    let page = visitor.get("/login").await;
    let css = crate::common::between(&page.body, "rel=\"stylesheet\" href=\"", "\"")
        .expect("lien vers le CSS");
    let css = visitor.get(css).await.body;

    // Inter (un sous-ensemble) et IBM Plex Mono (deux graisses) : chacune
    // est citée dans le CSS avec son empreinte, et servie comme une police.
    for font in ["inter-latin", "ibm-plex-mono-400", "ibm-plex-mono-600"] {
        let from = css
            .find(&format!("/static/fonts/{font}."))
            .unwrap_or_else(|| panic!("{font} absente du CSS"));
        let url = &css[from..from + css[from..].find(')').unwrap()];
        let response = visitor.get(url).await;
        assert_eq!(response.status, StatusCode::OK, "{font}");
        assert_eq!(response.header("content-type"), "font/woff2", "{font}");
    }
    // Seule la police de l'interface est préchargée (celle qui sert partout).
    assert!(page.body.contains("fonts/inter-latin.") && page.body.contains("as=\"font\""));
    assert!(!page.body.contains("rethink-sans"));
}

#[tokio::test]
async fn manifeste_pour_l_ecran_d_accueil() {
    let app = TestApp::new().await;
    let mut visitor = app.client();
    let page = visitor.get("/login").await;

    let manifest = crate::common::between(&page.body, "rel=\"manifest\" href=\"", "\"")
        .expect("lien vers le manifeste");
    assert!(
        manifest.starts_with("/static/manifest.") && manifest != "/static/manifest.webmanifest",
        "{manifest}"
    );
    assert!(
        page.body
            .contains("name=\"format-detection\" content=\"telephone=no\"")
    );
    let icon = crate::common::between(&page.body, "rel=\"apple-touch-icon\" href=\"", "\"")
        .expect("icône pour iOS");
    assert_eq!(visitor.get(icon).await.header("content-type"), "image/png");

    let response = visitor.get(manifest).await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.header("content-type"), "application/manifest+json");
    let json: serde_json::Value = serde_json::from_str(&response.body).expect("JSON valide");
    assert_eq!(json["display"], "standalone");
    assert_eq!(json["start_url"], "/");
    assert_eq!(json["name"], "Survol");
    // Les icônes citées portent une empreinte et existent.
    for icon in json["icons"].as_array().expect("icônes") {
        let src = icon["src"].as_str().unwrap();
        assert!(
            !src.ends_with("icon-192.png") && !src.ends_with("icon-512.png"),
            "{src}"
        );
        assert_eq!(visitor.get(src).await.status, StatusCode::OK, "{src}");
    }
}

#[tokio::test]
async fn nom_et_logo_dashu() {
    // Le nom affiché est « Survol » et le logo vient de
    // static/logo.svg ; le code, lui, garde le nom dashu.
    let app = TestApp::new().await;
    let mut visitor = app.client();
    let page = visitor.get("/login").await;
    assert!(page.body.contains("<title>Connexion · Survol</title>"));
    assert!(!page.body.contains(">dashu<"));
    // Nom sous l'icône de l'écran d'accueil de l'iPhone.
    assert!(
        page.body
            .contains("<meta name=\"apple-mobile-web-app-title\" content=\"Survol\">")
    );

    // Les morceaux du logo viennent du même fichier, avec empreinte.
    let hash = page
        .body
        .split_once("#aile\"")
        .and_then(|(avant, _)| avant.rsplit_once("<use href=\"/static/logo."))
        .expect("logo sur la page de connexion")
        .1;
    let logo = format!("/static/logo.{hash}");
    assert!(
        logo.ends_with(".svg") && logo != "/static/logo.svg",
        "{logo}"
    );
    assert!(page.body.contains(&format!("{logo}#mot")));
    let response = visitor.get(&logo).await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.header("content-type"), "image/svg+xml");
    for id in ["id=\"aile\"", "id=\"mot\"", "id=\"symbole\""] {
        assert!(response.body.contains(id), "{id}");
    }

    // Une fois connecté : même nom dans l'onglet, logo nommé dans la barre latérale.
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/").await;
    assert!(
        page.body
            .contains("<title>Accueil · Perso · Survol</title>")
    );
    assert!(page.body.contains("role=\"img\" aria-label=\"Survol\""));
}

#[tokio::test]
async fn trois_espaces_des_la_premiere_connexion() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    let slugs: Vec<String> = sqlx::query_scalar(
        "SELECT s.slug FROM spaces s JOIN users u ON u.id = s.user_id WHERE u.email = ? ORDER BY s.position",
    )
    .bind(ALICE)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(slugs, ["perso", "ecole", "entreprise"]);

    let page = alice.get("/").await;
    for name in ["Perso", "École", "Entreprise"] {
        assert!(page.body.contains(name), "{name}");
    }
    // Bob ne s'est pas encore connecté : il n'a pas d'espace, et n'en reçoit pas d'Alice.
    let bob_spaces: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM spaces s JOIN users u ON u.id = s.user_id WHERE u.email = ?",
    )
    .bind(BOB)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(bob_spaces, 0);
}

#[tokio::test]
async fn le_changement_d_espace_filtre_le_contenu() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    // Une tâche et une note dans l'espace Perso (actif par défaut).
    alice
        .post("/tasks", &[("title", "Arroser les plantes")])
        .await;
    let created = alice.post("/notes", &[]).await;
    let id = crate::common::note_id(&created);
    alice
        .post(
            &format!("/notes/{id}"),
            &[("title", "Liste de courses"), ("body_md", "pain")],
        )
        .await;

    assert!(
        alice
            .get("/widgets/tasks")
            .await
            .body
            .contains("Arroser les plantes")
    );
    assert!(
        alice
            .get("/files?type=notes")
            .await
            .body
            .contains("Liste de courses")
    );
    assert!(
        alice
            .get("/widgets/notes")
            .await
            .body
            .contains("Liste de courses")
    );

    // Passage à l'espace École : la page revient où on était, sans ce contenu.
    let response = alice
        .post("/space", &[("slug", "ecole"), ("next", "/notes")])
        .await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    // L'adresse nomme désormais l'espace (/e/<slug>/…).
    assert_eq!(response.location(), "/e/ecole/notes");

    let notes = alice.get("/files?type=notes").await;
    assert!(notes.body.contains("data-accent=\"blue\""));
    assert!(!notes.body.contains("Liste de courses"));
    assert!(
        !alice
            .get("/widgets/tasks")
            .await
            .body
            .contains("Arroser les plantes")
    );
    assert!(
        !alice
            .get("/widgets/notes")
            .await
            .body
            .contains("Liste de courses")
    );

    // Retour à Perso : tout est là.
    alice.post("/space", &[("slug", "perso")]).await;
    assert!(
        alice
            .get("/files?type=notes")
            .await
            .body
            .contains("Liste de courses")
    );

    // Un espace inconnu est refusé, et l'URL de retour ne sort jamais du site.
    assert_eq!(
        alice.post("/space", &[("slug", "admin")]).await.status,
        StatusCode::NOT_FOUND
    );
    let response = alice
        .post(
            "/space",
            &[("slug", "entreprise"), ("next", "https://evil.example/")],
        )
        .await;
    assert_eq!(response.location(), "/e/entreprise/");
}

/// Le mot de passe actuel redemandé est limité comme la connexion : trop
/// d'essais, et même le bon mot de passe est refusé (le mot de passe ne change pas).
#[tokio::test]
async fn trop_d_essais_du_mot_de_passe_actuel_bloquent_le_changement() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let nouveau = "un nouveau mot de passe solide";
    let formulaire =
        |actuel: &'static str| [("current", actuel), ("new", nouveau), ("confirm", nouveau)];
    let mut bloque = false;
    for _ in 0..6 {
        let r = alice.post("/settings/password", &formulaire("faux")).await;
        if r.status == StatusCode::TOO_MANY_REQUESTS {
            assert!(r.body.contains("Trop de tentatives"));
            bloque = true;
            break;
        }
    }
    assert!(bloque);
    let r = alice
        .post("/settings/password", &formulaire(PASSWORD))
        .await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    // Le mot de passe n'a pas changé : l'ancien marche encore (autre adresse).
    let hash: Option<String> =
        sqlx::query_scalar("SELECT password_hash FROM users WHERE email = ?")
            .bind(ALICE)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert!(dashu::auth::password::verify(PASSWORD.to_string(), hash).await);
}

const SANS_MOT_DE_PASSE: &str = "SELECT count(*) FROM users WHERE password_hash IS NULL";

/// Un premier mot de passe demande une connexion récente, comme la suppression.
#[tokio::test]
async fn un_premier_mot_de_passe_demande_une_connexion_recente() {
    let app = TestApp::new().await;
    let mut autre = app.logged_in(BOB).await;
    let mut bob = app.logged_in(BOB).await;
    executer(
        &app,
        &format!("UPDATE users SET password_hash = NULL WHERE email = '{BOB}'"),
    )
    .await;
    let nouveau = "un nouveau mot de passe solide";
    let formulaire = [("new", nouveau), ("confirm", nouveau)];

    let il_y_a_onze_minutes = dashu::time::now() - 660;
    ecrire_session(&app, &bob, "signed_in_at", il_y_a_onze_minutes).await;
    let r = bob.post("/settings/password", &formulaire).await;
    let page = bob.follow(r).await;
    assert!(page.body.contains("Reconnecte-toi"), "{}", page.body);
    assert_eq!(nombre(&app, SANS_MOT_DE_PASSE).await, 1);
    let page = autre.get("/settings/compte").await;
    assert_eq!(page.status, StatusCode::OK);

    ecrire_session(&app, &bob, "signed_in_at", dashu::time::now()).await;
    let r = bob.post("/settings/password", &formulaire).await;
    let page = bob.follow(r).await;
    assert!(page.body.contains("Mot de passe enregistré"));
    assert_eq!(nombre(&app, SANS_MOT_DE_PASSE).await, 0);
    let page = autre.get("/settings/compte").await;
    assert_eq!(page.location(), "/login");
}

/// « Se reconnecter », sur les deux pages qui veulent une connexion récente :
/// Microsoft redemande le mot de passe, et on revient à la même page.
#[tokio::test]
async fn se_reconnecter_ramene_a_la_page_de_depart() {
    const BOUTON: &str = "action=\"/settings/reconnexion\"";
    const ELEVE: &str = "eleve@ecole-a.test";
    let p = microsoft::pilote().await;
    let app = &p.app;
    microsoft::inscrire(&p, "oid-2", "voisin@ecole-a.test").await;
    let mut eleve = microsoft::inscrire(&p, "oid-1", ELEVE).await;
    let maintenant = dashu::time::now();
    for (page, chemin) in [
        ("suppression", "/settings/donnees/supprimer"),
        ("mot-de-passe", "/settings/compte"),
    ] {
        assert!(!eleve.get(chemin).await.body.contains(BOUTON), "{chemin}");
        // L'heure donnée par Microsoft : ancienne, neuve, puis absente.
        for (auth_time, encore) in [
            (Some(maintenant - 4 * 3600), true),
            (Some(maintenant), false),
            (None, false),
        ] {
            ecrire_session(app, &eleve, "signed_in_at", maintenant - 660).await;
            let vue = eleve.get(chemin).await;
            assert!(vue.body.contains(BOUTON), "{}", vue.body);
            // Sans le jeton CSRF : rien ne se ferme.
            let r = eleve
                .post_without_csrf("/settings/reconnexion", &[("page", page)])
                .await;
            assert_eq!(r.status, StatusCode::FORBIDDEN);
            assert_eq!(eleve.get(chemin).await.status, StatusCode::OK);

            let r = eleve.post("/settings/reconnexion", &[("page", page)]).await;
            assert_eq!(r.location(), "/login", "{}", r.body);
            let depart = microsoft::partir(&mut eleve).await;
            assert_eq!(depart.param("prompt").as_deref(), Some("login"));
            assert_eq!(depart.param("max_age").as_deref(), Some("0"));
            let mut identite = microsoft::membre_a(&p, &depart, "oid-1", ELEVE);
            identite.auth_time = auth_time;
            let r = microsoft::revenir(&p, &mut eleve, &depart, &identite).await;
            assert_eq!(r.location(), chemin, "{}", r.body);
            let vue = eleve.get(chemin).await;
            assert_eq!(vue.body.contains(BOUTON), encore, "{auth_time:?}");
        }
    }

    // Une page inconnue : refus, la session reste.
    let r = eleve
        .post(
            "/settings/reconnexion",
            &[("page", "https://ailleurs.test")],
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(eleve.get("/settings/compte").await.status, StatusCode::OK);
    // Reconnecté avec un autre compte : pas sur la page de suppression.
    eleve
        .post("/settings/reconnexion", &[("page", "suppression")])
        .await;
    let depart = microsoft::partir(&mut eleve).await;
    let identite = microsoft::membre_a(&p, &depart, "oid-2", "voisin@ecole-a.test");
    let r = microsoft::revenir(&p, &mut eleve, &depart, &identite).await;
    assert_eq!(r.location(), "/", "{}", r.body);
}

/// Compte suspendu ou en lecture seule : il peut encore se supprimer, donc se
/// reconnecter pour le confirmer.
#[tokio::test]
async fn se_reconnecter_reste_permis_a_un_compte_ferme() {
    for etat in ["suspended_at = 1", "essai_jusqu_au = 1"] {
        let app = TestApp::new().await.avec_paiement().await;
        let mut bob = app.logged_in(BOB).await;
        executer(
            &app,
            &format!("UPDATE users SET password_hash = NULL, {etat} WHERE email = '{BOB}'"),
        )
        .await;
        ecrire_session(&app, &bob, "signed_in_at", dashu::time::now() - 660).await;
        let page = bob.get("/settings/donnees/supprimer").await;
        assert!(page.body.contains("Se reconnecter"), "{etat} {}", page.body);
        let r = bob
            .post("/settings/reconnexion", &[("page", "suppression")])
            .await;
        assert_eq!(r.location(), "/login", "{etat} {}", r.body);
    }
}

/// École « Microsoft seul », compte lié : ni carte, ni premier mot de passe.
#[tokio::test]
async fn microsoft_seul_ne_pose_pas_de_mot_de_passe() {
    const CARTE: &str = "action=\"/settings/password\"";
    let p = microsoft::pilote().await;
    let mut eleve = microsoft::inscrire(&p, "oid-1", "eleve@ecole-a.test").await;
    let page = eleve.get("/settings/compte").await;
    assert!(page.body.contains(CARTE), "{}", page.body);

    dashu::organisations::microsoft_seul(&p.app.state.db, p.a, true)
        .await
        .unwrap();
    let page = eleve.get("/settings/compte").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.body.contains(CARTE));
    let avant = nombre(&p.app, SANS_MOT_DE_PASSE).await;
    let nouveau = "un nouveau mot de passe solide";
    let r = eleve
        .post(
            "/settings/password",
            &[("new", nouveau), ("confirm", nouveau)],
        )
        .await;
    assert_eq!(r.location(), "/settings/compte", "{}", r.body);
    assert_eq!(nombre(&p.app, SANS_MOT_DE_PASSE).await, avant);
}

#[tokio::test]
async fn changement_de_mot_de_passe() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let new_password = "un nouveau mot de passe solide";

    // Mauvais mot de passe actuel, puis nouveau trop court : rien ne change.
    alice
        .post(
            "/settings/password",
            &[
                ("current", "faux"),
                ("new", new_password),
                ("confirm", new_password),
            ],
        )
        .await;
    alice
        .post(
            "/settings/password",
            &[
                ("current", PASSWORD),
                ("new", "court"),
                ("confirm", "court"),
            ],
        )
        .await;
    assert_eq!(
        app.client().login(ALICE, PASSWORD).await.status,
        StatusCode::SEE_OTHER
    );

    let response = alice
        .post(
            "/settings/password",
            &[
                ("current", PASSWORD),
                ("new", new_password),
                ("confirm", new_password),
            ],
        )
        .await;
    assert!(
        alice
            .follow(response)
            .await
            .body
            .contains("Mot de passe enregistré ; les autres appareils sont déconnectés, et les applications autorisées")
    );

    assert_eq!(
        app.client().login(ALICE, PASSWORD).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.client().login(ALICE, new_password).await.status,
        StatusCode::SEE_OTHER
    );
}

#[tokio::test]
async fn theme_enregistre_par_utilisateur() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;

    // Par défaut : pas de thème forcé, le navigateur suit le système.
    assert!(alice.get("/").await.body.contains("<html lang=\"fr\">"));

    alice
        .post("/settings/theme", &[("theme", "light"), ("next", "/")])
        .await;
    assert!(
        alice
            .get("/")
            .await
            .body
            .contains("<html lang=\"fr\" data-theme=\"light\">")
    );

    // Le réglage est lié au compte : il est là sur un autre navigateur.
    let mut elsewhere = app.logged_in(ALICE).await;
    assert!(
        elsewhere
            .get("/")
            .await
            .body
            .contains("data-theme=\"light\"")
    );
    // Et il ne concerne pas Bob.
    let mut bob = app.logged_in(BOB).await;
    assert!(bob.get("/").await.body.contains("<html lang=\"fr\">"));
}

#[tokio::test]
async fn delier_google_ne_touche_que_son_compte_et_exige_un_mot_de_passe() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    for (email, sub) in [(ALICE, "sub-alice"), (BOB, "sub-bob")] {
        sqlx::query("UPDATE users SET google_sub = ? WHERE email = ?")
            .bind(sub)
            .bind(email)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    let sub_of = |email: &'static str| {
        let db = app.state.db.clone();
        async move {
            sqlx::query_scalar::<_, Option<String>>("SELECT google_sub FROM users WHERE email = ?")
                .bind(email)
                .fetch_one(&db)
                .await
                .unwrap()
        }
    };

    let response = alice.post("/settings/google/unlink", &[]).await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    assert_eq!(sub_of(ALICE).await, None);
    assert_eq!(sub_of(BOB).await.as_deref(), Some("sub-bob"));

    // Sans mot de passe, Google est le seul moyen d'entrer : le lien reste.
    sqlx::query("UPDATE users SET password_hash = NULL WHERE email = ?")
        .bind(BOB)
        .execute(&app.state.db)
        .await
        .unwrap();
    let response = bob.post("/settings/google/unlink", &[]).await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    assert_eq!(sub_of(BOB).await.as_deref(), Some("sub-bob"));
}

#[tokio::test]
async fn le_depart_de_la_connexion_google() {
    // Google non configuré : l'adresse n'existe pas.
    let app = TestApp::new().await;
    assert_eq!(
        app.client().get("/auth/google").await.status,
        StatusCode::NOT_FOUND
    );
    // raccourci : le cas « Google injoignable » n'est pas testé ici, car la
    // découverte vise toujours accounts.google.com (google.rs, ISSUER) : le
    // résultat dépendrait du réseau de la machine (vert dans l'atelier, rouge en CI).
}

/// `session::compte` ouvre tout le site : elle ne connaît que `uid`. Une
/// session d'une autre portée (l'éditeur de l'app iPhone, `uid_app`) n'est
/// personne pour elle.
#[tokio::test]
async fn une_session_d_une_autre_portee_n_ouvre_pas_le_site() {
    use dashu::auth::session::compte;
    let app = TestApp::new().await;
    let alice = app.user_id(ALICE).await;
    let epoch: i64 = sqlx::query_scalar("SELECT session_epoch FROM users WHERE id = ?")
        .bind(alice)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let store = std::sync::Arc::new(dashu::db::session_store(&app.state.db));
    let session = tower_sessions::Session::new(None, store, None);
    session.insert("uid_app", alice).await.unwrap();
    session.insert("epoch", epoch).await.unwrap();
    assert!(compte(&app.state, &session).await.unwrap().is_none());
    // Témoin : la même session, avec `uid`.
    session.insert("uid", alice).await.unwrap();
    let compte = compte(&app.state, &session).await.unwrap().unwrap();
    assert_eq!(compte.user.id, alice);
}

/// Une classe derrière une seule adresse : trente comptes se connectent en
/// moins d'une minute, et les allers-retours Google et Microsoft (aucun mot
/// de passe n'y est essayé) ne sont pas comptés avec les mots de passe.
#[tokio::test]
async fn trente_comptes_derriere_la_meme_adresse() {
    let emails: Vec<String> = (0..30).map(|n| format!("eleve{n}@ecole.test")).collect();
    let app = TestApp::with_emails(&emails.iter().map(String::as_str).collect::<Vec<_>>()).await;
    let classe = "198.51.100.20";
    for email in &emails {
        app.add_user(email).await;
        let mut eleve = app.client();
        eleve.ip = classe.into();
        for route in [
            "/auth/google",
            "/auth/google/callback",
            "/auth/microsoft/callback",
        ] {
            let r = eleve.get(route).await;
            assert_ne!(r.status, StatusCode::TOO_MANY_REQUESTS, "{route}");
        }
        assert_eq!(
            eleve.login(email, PASSWORD).await.status,
            StatusCode::SEE_OTHER,
            "{email}"
        );
    }
    // Trente essais sur un même compte : freinés après cinq.
    let mut curieux = app.client();
    curieux.ip = classe.into();
    let mut refus = 0;
    for _ in 0..30 {
        let r = curieux.login(ALICE, "mauvais mot de passe").await;
        refus += usize::from(r.status == StatusCode::TOO_MANY_REQUESTS);
    }
    assert!(refus >= 23, "{refus} refus sur 30");
}

/// `dashu set-password`, sur le serveur : un mot de passe remplacé coupe les
/// sessions ouvertes et les applications autorisées, de ce compte seulement.
#[tokio::test]
async fn set_password_deconnecte_le_compte() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let (_, access, _) = crate::oauth::full_grant(&app, ALICE).await;
    dashu::auth::set_password(&app.state.db, ALICE, "un autre mot de passe".into())
        .await
        .unwrap();
    assert_eq!(alice.get("/").await.location(), "/login");
    assert_eq!(
        crate::oauth::mcp_status(&app, &access).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(bob.get("/styleguide").await.status, StatusCode::OK);
    assert_ne!(bob.get("/").await.location(), "/login");
    let mut encore = app.client();
    assert_eq!(
        encore.login(ALICE, "un autre mot de passe").await.status,
        StatusCode::SEE_OTHER
    );
}

/// Toute une classe appuie sur « Se connecter » en même temps : les
/// vérifications attendent leur tour (deux à la fois), personne n'est refusé.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn une_classe_se_connecte_au_meme_moment() {
    let emails: Vec<String> = (0..30).map(|n| format!("eleve{n}@ecole.test")).collect();
    let app = TestApp::with_emails(&emails.iter().map(String::as_str).collect::<Vec<_>>()).await;
    let mut eleves = Vec::new();
    for email in emails {
        app.add_user(&email).await;
        let mut eleve = app.client();
        eleve.ip = "198.51.100.30".into();
        eleves.push((eleve, email));
    }
    let debut = std::time::Instant::now();
    let mut classe = tokio::task::JoinSet::new();
    for (mut eleve, email) in eleves {
        classe.spawn(async move { eleve.login(&email, PASSWORD).await.status });
    }
    let statuts = classe.join_all().await;
    let duree = debut.elapsed();
    println!("trente connexions simultanées : {duree:?}");
    assert_eq!(statuts, vec![StatusCode::SEE_OTHER; 30]);
    // Large : une compilation de test calcule bien plus lentement.
    assert!(duree < std::time::Duration::from_secs(60), "{duree:?}");
}
