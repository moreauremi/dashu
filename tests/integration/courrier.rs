//! Le courrier : envoi par un relais SMTP (faux serveur local), jetons des
//! liens, plafonds, échecs. Aucune page ici : les routes qui s'en servent
//! viennent après.

use dashu::config::{Config, Env};
use dashu::courrier::jetons::{self, Genre, PURGE_APRES};
use dashu::courrier::{Courrier, Echec, Plafond, Rang, envoyer_verification, gabarits};

use crate::common::smtp::FauxSmtp;
use crate::common::{TestApp, captured_logs};

const ECOLE: &str = "MyDigitalSchool";
/// Un instant fixe (15 janvier 2027) : les tests vieillissent les lignes en
/// avançant `now`, sans toucher à l'horloge.
const NOW: i64 = 1_800_000_000;
const JOUR: i64 = 24 * 3600;

async fn app_et_faux() -> (TestApp, FauxSmtp) {
    let faux = FauxSmtp::demarrer().await;
    let app = TestApp::with_smtp(faux.config()).await;
    (app, faux)
}

async fn nombre(app: &TestApp, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Le jeton en clair du lien d'un message : 64 hexadécimaux après `?t=`.
fn jeton_du_message(corps: &str) -> String {
    let debut = corps.find("?t=").expect("lien du message") + 3;
    corps[debut..debut + 64].to_string()
}

async fn verification(
    app: &TestApp,
    now: i64,
    email: &str,
    ecole: Option<&str>,
) -> Result<(), Echec> {
    envoyer_verification(
        &app.state.courrier,
        &app.state.db,
        &app.state.config.base_url,
        now,
        email,
        ecole,
        None,
    )
    .await
}

fn journaux() -> String {
    String::from_utf8_lossy(&captured_logs().0.lock().unwrap()).into_owned()
}

// ---------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------

#[tokio::test]
async fn sans_smtp_host_rien_ne_part_et_l_erreur_est_claire() {
    let app = TestApp::new().await;
    assert!(!app.state.courrier.configure());
    let erreur = verification(&app, NOW, "nouvelle@example.test", Some(ECOLE))
        .await
        .expect_err("rien ne part");
    assert!(matches!(erreur, Echec::NonConfigure));
    assert!(erreur.to_string().contains("SMTP_HOST"), "{erreur}");
    // Ni jeton ni ligne de plafond : aucune trace d'un envoi qui n'a pas eu lieu.
    assert_eq!(nombre(&app, "SELECT COUNT(*) FROM email_tokens").await, 0);
    assert_eq!(
        nombre(&app, "SELECT COUNT(*) FROM courrier_envois").await,
        0
    );
}

#[tokio::test]
async fn la_configuration_smtp_est_toute_ou_rien_et_masque_le_mot_de_passe() {
    const MOT_DE_PASSE: &str = "mot-de-passe-secret-xyz";
    let app = TestApp::by_wizard().await;
    let database_url = app.state.config.database_url.clone();
    let secret = app.state.config.session_secret.clone();
    let load = |extra: Vec<(&'static str, &'static str)>| {
        let (database_url, secret) = (database_url.clone(), secret.clone());
        async move {
            let cle = crate::common::test_key_file(&database_url);
            let mut pairs = vec![
                ("DATABASE_URL", database_url.as_str()),
                ("SESSION_SECRET", secret.as_str()),
                ("NOTES_KEY_FILE", cle.as_str()),
            ];
            pairs.extend(extra);
            Config::load(&Env::from_pairs(pairs))
                .await
                .map(|(config, _)| config)
        }
    };
    let complet = || {
        vec![
            ("SMTP_HOST", "smtp-relay.example.test"),
            ("SMTP_USER", "utilisateur"),
            ("SMTP_PASSWORD", MOT_DE_PASSE),
            ("SMTP_FROM", "dashu <ne-pas-repondre@dashu.test>"),
        ]
    };

    // Sans SMTP_HOST : rien, même si les autres variables sont là.
    let config = load(vec![("SMTP_USER", "utilisateur")]).await.unwrap();
    assert!(config.smtp.is_none());

    // Toutes les variables : 587 et 250 par défaut, mot de passe masqué.
    let config = load(complet()).await.unwrap();
    let smtp = config.smtp.clone().expect("réglé");
    assert_eq!((smtp.port, smtp.max_per_day), (587, 250));
    assert!(!smtp.sans_tls);
    assert_eq!(smtp.password, MOT_DE_PASSE);
    assert!(!format!("{config:?}").contains(MOT_DE_PASSE));
    assert!(!format!("{smtp:?}").contains(MOT_DE_PASSE));

    // SMTP_HOST sans mot de passe (ou sans l'une des autres) : refus net.
    for manquante in ["SMTP_USER", "SMTP_PASSWORD", "SMTP_FROM"] {
        let sans: Vec<_> = complet()
            .into_iter()
            .filter(|(k, _)| *k != manquante)
            .collect();
        let message = format!("{:#}", load(sans).await.expect_err("refus"));
        assert!(message.contains(manquante), "{message}");
        assert!(!message.contains(MOT_DE_PASSE), "{message}");
    }
    // Un port ou un plafond absurde.
    for (nom, valeur) in [
        ("SMTP_PORT", "abc"),
        ("SMTP_PORT", "0"),
        ("SMTP_PORT", "70000"),
        ("SMTP_MAX_PER_DAY", "0"),
    ] {
        let mut pairs = complet();
        pairs.push((nom, valeur));
        let message = format!("{:#}", load(pairs).await.expect_err("refus"));
        assert!(message.contains(nom), "{message}");
        assert!(!message.contains(MOT_DE_PASSE), "{message}");
    }
    // Les valeurs données sont lues.
    let mut pairs = complet();
    pairs.extend([("SMTP_PORT", "2525"), ("SMTP_MAX_PER_DAY", "100")]);
    let smtp = load(pairs).await.unwrap().smtp.unwrap();
    assert_eq!((smtp.port, smtp.max_per_day), (2525, 100));

    // Un expéditeur qui n'en est pas un : dashu ne démarre pas.
    let mut mauvaise = smtp.clone();
    mauvaise.from = "pas une adresse".into();
    let message = format!("{:#}", Courrier::new(Some(&mauvaise)).err().expect("refus"));
    assert!(message.contains("SMTP_FROM"), "{message}");
    assert!(!message.contains(MOT_DE_PASSE), "{message}");
}

// ---------------------------------------------------------------------
// Le message
// ---------------------------------------------------------------------

#[tokio::test]
async fn la_verification_part_avec_le_nom_de_l_ecole_et_le_lien() {
    let (app, faux) = app_et_faux().await;
    verification(&app, NOW, "Nouvelle@Example.test", Some(ECOLE))
        .await
        .expect("envoyé");

    let messages = faux.messages();
    assert_eq!(messages.len(), 1);
    let recu = &messages[0];
    assert_eq!(recu.de, "ne-pas-repondre@dashu.test");
    assert_eq!(recu.a, ["nouvelle@example.test"]);
    assert_eq!(
        recu.objet(),
        format!("Confirme ton adresse pour Survol — {ECOLE}")
    );
    // Texte brut et HTML ; la seule image est le logo, sans suivi.
    assert!(
        recu.entete("content-type")
            .unwrap()
            .contains("multipart/alternative")
    );
    assert!(recu.donnees.contains("text/plain") && recu.donnees.contains("text/html"));
    // Une réponse arrive à l'aide de Survol, et aucun message ne dit le contraire.
    assert_eq!(
        recu.entete("reply-to").as_deref(),
        Some("support@survol.dev")
    );
    let corps = recu.corps();
    assert!(!corps.contains("ne pas y répondre"), "{corps}");
    assert!(corps.contains(ECOLE));
    assert!(
        corps.contains("commence toujours par http://localhost:3000/ "),
        "{corps}"
    );
    assert!(
        corps.contains("Le bouton passe d'abord par Brevo"),
        "{corps}"
    );
    assert!(corps.contains("24 heures"));
    assert_eq!(corps.matches("<img").count(), 1);
    assert!(corps.contains(r#"src="http://localhost:3000/static/icons/icon-192.png""#));
    assert!(!corps.contains("rien n'est créé"));
    // Le lien est celui de l'application et porte un jeton que la base connaît.
    let jeton = jeton_du_message(&corps);
    assert!(corps.contains(&format!(
        "http://localhost:3000/inscription/confirmer?t={jeton}"
    )));
    let verifie = jetons::verifier(&app.state.db, Genre::InscriptionOrg, &jeton, NOW)
        .await
        .unwrap()
        .expect("jeton valable");
    assert_eq!(verifie.email, "nouvelle@example.test");
    // L'envoi est noté sur la ligne du jeton.
    let (envoye, erreur, essais): (Option<i64>, Option<String>, i64) =
        sqlx::query_as("SELECT sent_at, send_error, attempts FROM email_tokens")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!((envoye, erreur, essais), (Some(NOW), None, 1));

    // Sans école : pas de nom dans l'objet.
    verification(&app, NOW, "autre@example.test", None)
        .await
        .unwrap();
    assert_eq!(
        faux.messages()[1].objet(),
        "Confirme ton adresse pour Survol"
    );
}

/// Les images des messages se chargent sans connexion, à une adresse fixe.
#[tokio::test]
async fn le_logo_et_la_signature_des_courriels_se_servent_sans_connexion() {
    let app = TestApp::new().await;
    let mut visiteur = app.client();
    for chemin in [
        "/static/icons/icon-192.png",
        "/static/courrier/signature.png",
    ] {
        let reponse = visiteur.get(chemin).await;
        assert_eq!(reponse.status, axum::http::StatusCode::OK, "{chemin}");
        assert_eq!(reponse.header("content-type"), "image/png", "{chemin}");
        assert!(reponse.bytes.starts_with(b"\x89PNG"), "{chemin}");
    }
}

#[tokio::test]
async fn le_nom_de_l_ecole_et_de_la_personne_ne_creent_aucun_en_tete() {
    let (app, faux) = app_et_faux().await;
    let ecole = "École\r\nBcc: pirate@example.test\r\nX-Evil: 1";
    verification(&app, NOW, "victime@example.test", Some(ecole))
        .await
        .unwrap();
    let rendu = gabarits::compte_active(
        "http://localhost:3000",
        Some("Léa\r\nBcc: pirate@example.test"),
        ecole,
        NOW,
    );
    app.state
        .courrier
        .envoyer(
            &app.state.db,
            NOW,
            "lea@example.test",
            Rang::Inscription,
            rendu,
        )
        .await
        .unwrap();

    let messages = faux.messages();
    assert_eq!(messages.len(), 2);
    for recu in &messages {
        let noms = recu.noms_d_entetes();
        assert!(
            !noms.iter().any(|nom| nom == "bcc" || nom == "x-evil"),
            "{noms:?}"
        );
        assert_eq!(recu.a.len(), 1, "{:?}", recu.a);
        assert!(!recu.objet().contains(['\r', '\n']));
    }
    assert_eq!(
        messages[0].objet(),
        "Confirme ton adresse pour Survol — École Bcc: pirate@example.test X-Evil: 1"
    );

    // Une adresse de destinataire avec un saut de ligne est refusée d'emblée.
    let erreur = verification(
        &app,
        NOW,
        "a@example.test\r\nBcc: pirate@example.test",
        None,
    )
    .await
    .expect_err("refusée");
    assert!(matches!(erreur, Echec::Invalide));
    assert_eq!(faux.messages().len(), 2);
}

#[tokio::test]
async fn le_courriel_compte_active_dit_le_jour_sans_lien() {
    let (app, faux) = app_et_faux().await;
    let rendu = gabarits::compte_active("http://localhost:3000", Some("Léa"), ECOLE, NOW);
    app.state
        .courrier
        .envoyer(
            &app.state.db,
            NOW,
            "lea@example.test",
            Rang::Inscription,
            rendu,
        )
        .await
        .unwrap();
    let recu = &faux.messages()[0];
    assert_eq!(recu.objet(), "Ton compte Survol a été activé");
    let corps = recu.corps();
    assert!(corps.contains("Bonjour Léa,"), "{corps}");
    assert!(
        corps.contains("a été activé le vendredi 15 janvier 2027 à 09:00"),
        "{corps}"
    );
    assert!(corps.contains(&format!("préviens ton école ({ECOLE})")));
    assert!(
        !corps.contains(r#"href="http"#),
        "aucun lien de connexion : {corps}"
    );
}

// ---------------------------------------------------------------------
// Jetons
// ---------------------------------------------------------------------

#[tokio::test]
async fn un_jeton_ne_sert_qu_une_fois() {
    let app = TestApp::new().await;
    let db = &app.state.db;
    let jeton = jetons::creer(db, Genre::InscriptionOrg, "A@Example.test", None, None, NOW)
        .await
        .unwrap();
    assert_eq!(jeton.len(), 64);

    // `GET` : vérifier ne consomme pas, autant de fois qu'on veut.
    for _ in 0..2 {
        let verifie = jetons::verifier(db, Genre::InscriptionOrg, &jeton, NOW)
            .await
            .unwrap();
        assert_eq!(verifie.map(|v| v.email), Some("a@example.test".to_string()));
    }
    // `POST` : une seule consommation.
    assert!(
        jetons::consommer(db, Genre::InscriptionOrg, &jeton, NOW)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        jetons::consommer(db, Genre::InscriptionOrg, &jeton, NOW)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        jetons::verifier(db, Genre::InscriptionOrg, &jeton, NOW)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn vingt_consommations_simultanees_n_en_laissent_passer_qu_une() {
    let app = TestApp::new().await;
    let jeton = jetons::creer(
        &app.state.db,
        Genre::Reinit,
        "a@example.test",
        None,
        None,
        NOW,
    )
    .await
    .unwrap();
    let taches: Vec<_> = (0..20)
        .map(|_| {
            let (db, jeton) = (app.state.db.clone(), jeton.clone());
            tokio::spawn(async move { jetons::consommer(&db, Genre::Reinit, &jeton, NOW).await })
        })
        .collect();
    let mut reussies = 0;
    for tache in taches {
        reussies += i32::from(tache.await.unwrap().unwrap().is_some());
    }
    assert_eq!(reussies, 1);
}

#[tokio::test]
async fn un_jeton_expire_selon_son_genre() {
    let app = TestApp::new().await;
    let db = &app.state.db;
    for (genre, duree) in [
        (Genre::InscriptionOrg, 24 * 3600),
        (Genre::Reinit, 3600),
        (Genre::Invitation, 7 * JOUR),
    ] {
        assert_eq!(genre.duree(), duree);
        let jeton = jetons::creer(db, genre, "a@example.test", Some(1), None, NOW)
            .await
            .unwrap();
        // Une seconde avant : valable ; à l'instant dit : refusé.
        let avant = jetons::verifier(db, genre, &jeton, NOW + duree - 1)
            .await
            .unwrap();
        assert_eq!(avant.map(|v| v.user_id), Some(Some(1)), "{genre:?}");
        assert!(
            jetons::verifier(db, genre, &jeton, NOW + duree)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            jetons::consommer(db, genre, &jeton, NOW + duree)
                .await
                .unwrap()
                .is_none()
        );
        // Et toujours consommable avant l'échéance (la ligne n'a pas bougé).
        assert!(
            jetons::consommer(db, genre, &jeton, NOW + duree - 1)
                .await
                .unwrap()
                .is_some()
        );
    }
}

#[tokio::test]
async fn un_jeton_n_ouvre_que_son_genre_et_une_valeur_mal_formee_ne_coute_rien() {
    let app = TestApp::new().await;
    let db = &app.state.db;
    let jeton = jetons::creer(db, Genre::InscriptionOrg, "a@example.test", None, None, NOW)
        .await
        .unwrap();
    assert!(
        jetons::consommer(db, Genre::Reinit, &jeton, NOW)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        jetons::verifier(db, Genre::Invitation, &jeton, NOW)
            .await
            .unwrap()
            .is_none()
    );
    for faux in [
        "",
        "abc",
        &jeton[..63],
        &jeton.to_uppercase()[..63],
        &"z".repeat(64)[..],
    ] {
        assert!(
            jetons::verifier(db, Genre::InscriptionOrg, faux, NOW)
                .await
                .unwrap()
                .is_none()
        );
    }
    // La majuscule d'un vrai jeton est de la même forme : inconnue de la base.
    assert!(
        jetons::verifier(db, Genre::InscriptionOrg, &jeton.to_uppercase(), NOW)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        jetons::verifier(db, Genre::InscriptionOrg, &jeton, NOW)
            .await
            .unwrap()
            .is_some()
    );
}

async fn valable(app: &TestApp, jeton: &str, genre: Genre) -> bool {
    jetons::verifier(&app.state.db, genre, jeton, NOW + 5)
        .await
        .unwrap()
        .is_some()
}

#[tokio::test]
async fn un_nouveau_jeton_annule_les_precedents_non_utilises_de_la_meme_adresse() {
    let app = TestApp::new().await;
    let db = &app.state.db;
    let ancien = jetons::creer(db, Genre::InscriptionOrg, "a@example.test", None, None, NOW)
        .await
        .unwrap();
    let autre_adresse = jetons::creer(db, Genre::InscriptionOrg, "b@example.test", None, None, NOW)
        .await
        .unwrap();
    let autre_genre = jetons::creer(db, Genre::Reinit, "a@example.test", None, None, NOW)
        .await
        .unwrap();
    let nouveau = jetons::creer(
        db,
        Genre::InscriptionOrg,
        "A@example.test",
        None,
        None,
        NOW + 5,
    )
    .await
    .unwrap();
    assert!(!valable(&app, &ancien, Genre::InscriptionOrg).await);
    assert!(valable(&app, &nouveau, Genre::InscriptionOrg).await);
    assert!(valable(&app, &autre_adresse, Genre::InscriptionOrg).await);
    assert!(valable(&app, &autre_genre, Genre::Reinit).await);
}

#[tokio::test]
async fn la_purge_efface_trente_jours_apres_l_usage_ou_l_expiration_user_id_ou_non() {
    let app = TestApp::new().await;
    let db = &app.state.db;
    let alice = app.user_id(crate::common::ALICE).await;
    let ligne = |hash: &'static str, user: Option<i64>, expire: i64, utilise: Option<i64>| {
        sqlx::query(
            "INSERT INTO email_tokens (token_hash, kind, email, user_id, created_at, expires_at, used_at)
             VALUES (?, 'invitation', 'a@example.test', ?, 0, ?, ?)",
        )
        .bind(hash)
        .bind(user)
        .bind(expire)
        .bind(utilise)
    };
    let limite = NOW - PURGE_APRES;
    for requete in [
        // Partis : utilisé ou expiré depuis plus de 30 jours (avec ou sans compte).
        ligne("utilise-vieux", Some(alice), NOW + JOUR, Some(limite - 1)),
        ligne(
            "utilise-vieux-sans-compte",
            None,
            limite + 10,
            Some(limite - 1),
        ),
        ligne("expire-vieux", Some(alice), limite - 1, None),
        ligne("expire-vieux-sans-compte", None, limite - 1, None),
        // Restent : plus récents, ou encore valables.
        ligne("utilise-recent", None, NOW + JOUR, Some(limite + 1)),
        ligne("expire-recent", None, limite + 1, None),
        ligne("valable", None, NOW + JOUR, None),
    ] {
        requete.execute(db).await.unwrap();
    }
    // Lignes de plafonds : seules celles de plus de deux jours partent.
    for (quand, qui) in [(NOW - 3 * JOUR, "vieille"), (NOW - JOUR, "recente")] {
        sqlx::query("INSERT INTO courrier_envois (envoye_le, destinataire) VALUES (?, ?)")
            .bind(quand)
            .bind(qui)
            .execute(db)
            .await
            .unwrap();
    }

    assert_eq!(jetons::purger(db, NOW).await.unwrap(), 4);
    let restants: Vec<String> =
        sqlx::query_scalar("SELECT token_hash FROM email_tokens ORDER BY 1")
            .fetch_all(db)
            .await
            .unwrap();
    assert_eq!(restants, ["expire-recent", "utilise-recent", "valable"]);
    let envois: Vec<String> = sqlx::query_scalar("SELECT destinataire FROM courrier_envois")
        .fetch_all(db)
        .await
        .unwrap();
    assert_eq!(envois, ["recente"]);
}

#[tokio::test]
async fn le_jeton_n_est_jamais_en_clair_ni_en_base_ni_dans_les_journaux() {
    captured_logs();
    let (app, faux) = app_et_faux().await;
    let email = "discret-jeton@example.test";
    verification(&app, NOW, email, Some(ECOLE)).await.unwrap();
    // Un refus et un échec temporaire passent aussi par les journaux.
    let refuse = "refuse-discret@example.test";
    let lent = "lent-discret@example.test";
    faux.etat().rcpt.insert(
        refuse.into(),
        "550 boite inconnue refuse-discret@example.test".into(),
    );
    faux.etat().rcpt.insert(
        lent.into(),
        "421 reessaie plus tard lent-discret@example.test".into(),
    );
    verification(&app, NOW, refuse, None)
        .await
        .expect_err("refusée");
    verification(&app, NOW, lent, None)
        .await
        .expect_err("temporaire");

    let jeton = jeton_du_message(&faux.messages()[0].corps());

    // Base : aucune colonne, ni dans le fichier ni dans son journal WAL.
    let lignes: Vec<(String, String, Option<String>)> =
        sqlx::query_as("SELECT token_hash, email, send_error FROM email_tokens")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(lignes.len(), 3);
    assert!(
        lignes
            .iter()
            .all(|(hash, ..)| hash.len() == 64 && *hash != jeton)
    );
    let chemin = app
        .database_url()
        .trim_start_matches("sqlite://")
        .to_string();
    for fichier in [chemin.clone(), format!("{chemin}-wal")] {
        if let Ok(octets) = std::fs::read(&fichier) {
            let contient = octets
                .windows(64)
                .any(|fenetre| fenetre == jeton.as_bytes());
            assert!(!contient, "jeton en clair dans {fichier}");
        }
    }

    // Journaux : ni le jeton, ni une adresse, ni le mot de passe SMTP.
    let sortie = journaux();
    assert!(
        sortie.contains("courrier : échec d'envoi"),
        "les journaux n'ont rien capté"
    );
    for secret in [
        jeton.as_str(),
        email,
        refuse,
        lent,
        "mot-de-passe-de-test",
        "utilisateur-de-test",
    ] {
        assert!(!sortie.contains(secret), "{secret} dans les journaux");
    }
}

// ---------------------------------------------------------------------
// Plafonds
// ---------------------------------------------------------------------

/// « Compte activé » à `u{i}@example.test` : un message sans jeton, qui prend
/// pourtant une place dans les plafonds.
async fn compte_active_a(app: &TestApp, now: i64, i: u32) -> Result<(), Echec> {
    let rendu = gabarits::compte_active("http://localhost:3000", None, ECOLE, now);
    app.state
        .courrier
        .envoyer(
            &app.state.db,
            now,
            &format!("u{i}@example.test"),
            Rang::Inscription,
            rendu,
        )
        .await
}

#[tokio::test]
async fn le_plafond_du_jour_est_de_250_envois_par_24_heures_glissantes() {
    captured_logs();
    let (app, faux) = app_et_faux().await;
    let envoyer = |now: i64, i: u32| compte_active_a(&app, now, i);
    // 251 adresses : 250 messages partent, la 251e est refusée.
    for i in 0..250 {
        envoyer(NOW + i64::from(i), i).await.expect("envoyé");
    }
    let refus = envoyer(NOW + 250, 250).await.expect_err("plafond");
    assert!(matches!(refus, Echec::Plafond(Plafond::Jour)), "{refus}");
    assert_eq!(faux.messages().len(), 250);
    // Trois refus de plus : une seule alerte au journal.
    for i in 251..254 {
        assert!(envoyer(NOW + 250, i).await.is_err());
    }
    let alertes = journaux()
        .lines()
        .filter(|l| l.contains("plafond du jour atteint") && l.contains("max=250"))
        .count();
    assert_eq!(alertes, 1);
    // Rien n'est parti de plus, et les refus n'ont pas pris de place.
    assert_eq!(faux.messages().len(), 250);
    assert_eq!(
        nombre(&app, "SELECT COUNT(*) FROM courrier_envois").await,
        250
    );

    // 24 heures plus tard, la fenêtre glisse : la première place se libère.
    envoyer(NOW + JOUR, 254).await.expect("une place libre");
    assert_eq!(faux.messages().len(), 251);
    assert!(envoyer(NOW + JOUR, 255).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn des_reservations_simultanees_ne_depassent_pas_le_plafond() {
    // Plafond de 120 (et non 250) : ses alertes ne se mêlent pas à celles du
    // test du plafond du jour, qui compte les lignes du journal.
    let faux = FauxSmtp::demarrer().await;
    let mut config = faux.config();
    config.max_per_day = 120;
    let app = TestApp::with_smtp(config).await;
    let courrier = app.state.courrier.clone();
    let taches: Vec<_> = (0..150)
        .map(|i| {
            let (courrier, db) = (courrier.clone(), app.state.db.clone());
            tokio::spawn(async move {
                courrier
                    .reserver(&db, NOW, &format!("v{i}@example.test"), Rang::Inscription)
                    .await
                    .is_ok()
            })
        })
        .collect();
    let mut places = 0;
    for tache in taches {
        places += i32::from(tache.await.unwrap());
    }
    assert_eq!(places, 120);
}

/// Une app dont le plafond du jour est `max`.
async fn app_avec_plafond(max: u32) -> TestApp {
    let faux = FauxSmtp::demarrer().await;
    let mut config = faux.config();
    config.max_per_day = max;
    TestApp::with_smtp(config).await
}

/// Prend `n` places de ce rang (adresses `<prefixe>0…`) ; rend combien ont passé.
async fn prendre(app: &TestApp, rang: Rang, prefixe: &str, n: u32) -> u32 {
    let mut pris = 0;
    for i in 0..n {
        let adresse = format!("{prefixe}{i}@example.test");
        let reponse = app
            .state
            .courrier
            .reserver(&app.state.db, NOW, &adresse, rang)
            .await;
        match reponse {
            Ok(()) => pris += 1,
            Err(Echec::Plafond(Plafond::Reserve | Plafond::Jour)) => {}
            Err(autre) => panic!("{autre}"),
        }
    }
    pris
}

#[tokio::test]
async fn les_autres_courriels_laissent_cent_places_aux_inscriptions() {
    captured_logs();
    let app = app_avec_plafond(250).await;
    // Les autres s'arrêtent à 150 : le refus est celui de la part gardée.
    assert_eq!(prendre(&app, Rang::Autre, "a", 150).await, 150);
    let refus = app
        .state
        .courrier
        .reserver(&app.state.db, NOW, "a150@example.test", Rang::Autre)
        .await
        .expect_err("part gardée");
    assert!(matches!(refus, Echec::Plafond(Plafond::Reserve)), "{refus}");
    assert_eq!(refus.code(), "plafond-reserve");
    // Les inscriptions passent encore, jusqu'au plafond entier (250 en tout,
    // sans le dépasser ici : le plafond du jour a son propre test, et ses
    // alertes ne se mêlent pas à celles de celui-ci).
    assert_eq!(prendre(&app, Rang::Inscription, "i", 100).await, 100);
    assert_eq!(
        nombre(&app, "SELECT COUNT(*) FROM courrier_envois").await,
        250
    );
    // Une seule alerte au journal par part atteinte, sans adresse.
    let sortie = journaux();
    let alertes = sortie
        .lines()
        .filter(|l| l.contains("part gardée aux inscriptions") && l.contains("max=250"))
        .count();
    assert_eq!(alertes, 1, "{sortie}");
    assert!(!sortie.contains("a150@example.test"));
    // Le lendemain, la fenêtre glisse : les autres repassent.
    app.state
        .courrier
        .reserver(
            &app.state.db,
            NOW + JOUR + 1,
            "a152@example.test",
            Rang::Autre,
        )
        .await
        .expect("la part se libère");
}

#[tokio::test]
async fn un_petit_plafond_laisse_toujours_une_place_aux_autres() {
    // (plafond, places des autres) : jamais zéro, jamais plus que le plafond.
    for (max, autres) in [(1, 1), (2, 2), (3, 2), (5, 3), (10, 6)] {
        let app = app_avec_plafond(max).await;
        assert_eq!(
            prendre(&app, Rang::Autre, "a", max + 2).await,
            autres,
            "{max}"
        );
        assert_eq!(
            prendre(&app, Rang::Inscription, "i", max + 2).await,
            max - autres,
            "{max}"
        );
        assert_eq!(
            nombre(&app, "SELECT COUNT(*) FROM courrier_envois").await,
            i64::from(max)
        );
        // Plein : les deux rangs disent le plafond du jour, et rien ne passe.
        for rang in [Rang::Autre, Rang::Inscription] {
            let plein = app
                .state
                .courrier
                .reserver(&app.state.db, NOW, "plein@example.test", rang)
                .await
                .expect_err("plein");
            assert!(matches!(plein, Echec::Plafond(Plafond::Jour)), "{plein}");
        }
    }
}

#[tokio::test]
async fn une_annonce_part_toujours_au_moins_une_fois_par_jour() {
    // (plafond, places de l'annonce) : jamais zéro, jamais plus que celles des autres.
    for (max, annonce) in [(1, 1), (2, 2), (3, 2), (5, 2), (10, 4), (250, 100)] {
        let app = app_avec_plafond(max).await;
        let mut pris = 0;
        while app
            .state
            .courrier
            .place_en_nombre(&app.state.db, NOW)
            .await
            .unwrap()
        {
            sqlx::query("INSERT INTO courrier_envois (envoye_le, destinataire) VALUES (?, 'x')")
                .bind(NOW)
                .execute(&app.state.db)
                .await
                .unwrap();
            pris += 1;
        }
        assert_eq!(pris, annonce, "plafond {max}");
        // Le lendemain, la fenêtre a glissé : elle repart.
        assert!(
            app.state
                .courrier
                .place_en_nombre(&app.state.db, NOW + JOUR + 1)
                .await
                .unwrap()
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn des_reservations_simultanees_gardent_la_part_des_inscriptions() {
    // Plafond 100 : 60 places pour les autres, 40 de plus pour les inscriptions.
    let app = app_avec_plafond(100).await;
    let courrier = app.state.courrier.clone();
    let lancer = |rang: Rang, prefixe: &'static str, n: u32| {
        (0..n)
            .map(|i| {
                let (courrier, db) = (courrier.clone(), app.state.db.clone());
                tokio::spawn(async move {
                    courrier
                        .reserver(&db, NOW, &format!("{prefixe}{i}@example.test"), rang)
                        .await
                        .is_ok()
                })
            })
            .collect::<Vec<_>>()
    };
    // Mêlées : 80 autres, 80 inscriptions.
    let mut taches = lancer(Rang::Autre, "a", 80);
    let inscriptions = lancer(Rang::Inscription, "i", 80);
    let (mut autres, mut inscrits) = (0, 0);
    for tache in taches.drain(..) {
        autres += u32::from(tache.await.unwrap());
    }
    for tache in inscriptions {
        inscrits += u32::from(tache.await.unwrap());
    }
    let total = nombre(&app, "SELECT COUNT(*) FROM courrier_envois").await;
    assert_eq!(i64::from(autres + inscrits), total);
    assert!(total <= 100, "{total}");
    assert!(autres <= 60, "{autres} autres");
    // Une inscription n'est refusée que si le plafond entier est atteint.
    assert!(
        inscrits == 80 || total == 100,
        "{inscrits} inscrits, {total}"
    );
}

#[tokio::test]
async fn une_adresse_recoit_un_courriel_par_10_minutes_et_trois_par_jour() {
    let (app, faux) = app_et_faux().await;
    let email = "Alice-Plafond@example.test";
    let essayer = |depuis: i64, adresse: &'static str| {
        let app = &app;
        async move { verification(app, NOW + depuis, adresse, None).await }
    };
    essayer(0, "Alice-Plafond@example.test")
        .await
        .expect("premier");
    // 5 minutes plus tard : trop tôt (même adresse, en minuscules aussi) ;
    // aucun jeton n'est créé pour une demande refusée.
    let trop_tot = essayer(300, "alice-plafond@example.test")
        .await
        .expect_err("10 min");
    assert!(
        matches!(trop_tot, Echec::Plafond(Plafond::AdresseDixMinutes)),
        "{trop_tot}"
    );
    assert_eq!(nombre(&app, "SELECT COUNT(*) FROM email_tokens").await, 1);
    essayer(601, email).await.expect("deuxième");
    essayer(1300, email).await.expect("troisième");
    let quatrieme = essayer(2000, email).await.expect_err("3 par jour");
    assert!(
        matches!(quatrieme, Echec::Plafond(Plafond::AdresseJour)),
        "{quatrieme}"
    );
    assert_eq!(faux.messages().len(), 3);
    // Une autre adresse n'est pas touchée.
    essayer(2000, "autre-plafond@example.test")
        .await
        .expect("autre adresse");
    // Le lendemain, la première demande sort de la fenêtre.
    essayer(JOUR + 2, email).await.expect("le lendemain");
    assert_eq!(faux.messages().len(), 5);
}

// ---------------------------------------------------------------------
// Échecs du relais
// ---------------------------------------------------------------------

async fn ligne_du_jeton(app: &TestApp) -> (Option<i64>, Option<String>, i64) {
    sqlx::query_as("SELECT sent_at, send_error, attempts FROM email_tokens")
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn un_echec_temporaire_est_reessaye_trois_fois_puis_abandonne() {
    let (app, faux) = app_et_faux().await;
    faux.etat().salutation = Some("421 service indisponible".into());
    let erreur = verification(&app, NOW, "lent@example.test", Some(ECOLE))
        .await
        .expect_err("temporaire");
    assert!(
        matches!(&erreur, Echec::Temporaire(code) if code == "421"),
        "{erreur}"
    );
    assert_eq!(faux.etat().connexions, 3);
    assert!(faux.messages().is_empty());
    // Le jeton n'est pas consommé ; l'état dit l'échec, sans l'adresse.
    assert_eq!(
        ligne_du_jeton(&app).await,
        (None, Some("temporaire-421".into()), 3)
    );
    assert_eq!(app.state.courrier.arret(), None);
}

#[tokio::test]
async fn un_echec_temporaire_qui_passe_au_deuxieme_essai_part() {
    let (app, faux) = app_et_faux().await;
    {
        let mut etat = faux.etat();
        etat.rcpt_tous = Some("451 boite occupee".into());
        etat.rcpt_tous_fois = 1;
    }
    verification(&app, NOW, "occupe@example.test", None)
        .await
        .expect("deuxième essai");
    assert_eq!(faux.etat().connexions, 2);
    assert_eq!(faux.messages().len(), 1);
    assert_eq!(ligne_du_jeton(&app).await, (Some(NOW), None, 2));
}

#[tokio::test]
async fn un_relais_injoignable_n_est_pas_un_echec_de_dashu() {
    let faux = FauxSmtp::demarrer().await;
    let mut config = faux.config();
    // Un port où personne n'écoute.
    let libre = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    config.port = libre.local_addr().unwrap().port();
    drop(libre);
    let app = TestApp::with_smtp(config).await;
    let erreur = verification(&app, NOW, "a@example.test", None)
        .await
        .expect_err("injoignable");
    assert!(matches!(erreur, Echec::Temporaire(_)), "{erreur}");
    assert_eq!(ligne_du_jeton(&app).await.2, 3);
}

#[tokio::test]
async fn un_5xx_au_destinataire_ne_vaut_que_pour_cette_adresse() {
    let (app, faux) = app_et_faux().await;
    faux.etat()
        .rcpt
        .insert("inconnue@example.test".into(), "550 boite inconnue".into());
    let erreur = verification(&app, NOW, "inconnue@example.test", None)
        .await
        .expect_err("refusée");
    assert!(
        matches!(&erreur, Echec::Refuse(code) if code == "550"),
        "{erreur}"
    );
    // Un seul essai, rien d'arrêté : l'adresse suivante part.
    assert_eq!(faux.etat().connexions, 1);
    assert_eq!(
        ligne_du_jeton(&app).await,
        (None, Some("refuse-550".into()), 1)
    );
    assert_eq!(app.state.courrier.arret(), None);
    verification(&app, NOW, "bonne@example.test", None)
        .await
        .expect("envoyée");
    assert_eq!(faux.messages().len(), 1);
}

#[tokio::test]
async fn une_cle_smtp_rejetee_arrete_tout_l_envoi_avec_une_seule_alerte() {
    captured_logs();
    let (app, faux) = app_et_faux().await;
    faux.etat().auth = Some("535 5.7.8 authentification refusee".into());
    let erreur = verification(&app, NOW, "a@example.test", None)
        .await
        .expect_err("535");
    assert!(
        matches!(&erreur, Echec::Arrete(code) if code == "535"),
        "{erreur}"
    );
    assert_eq!(app.state.courrier.arret().as_deref(), Some("535"));
    assert_eq!(faux.etat().connexions, 1);
    // Les envois suivants ne tentent plus rien, et n'usent pas de place.
    for i in 0..3 {
        let suite = verification(&app, NOW, &format!("b{i}@example.test"), None).await;
        assert!(matches!(suite, Err(Echec::Arrete(_))));
    }
    assert_eq!(faux.etat().connexions, 1);
    assert_eq!(
        nombre(&app, "SELECT COUNT(*) FROM courrier_envois").await,
        1
    );
    let alertes = journaux()
        .lines()
        .filter(|l| l.contains("envoi arrêté pour tous") && l.contains("535"))
        .count();
    assert_eq!(alertes, 1);
}

#[tokio::test]
async fn un_quota_du_relais_atteint_arrete_aussi_tout_l_envoi() {
    let (app, faux) = app_et_faux().await;
    faux.etat().rcpt_tous = Some("552 daily quota exceeded".into());
    let erreur = verification(&app, NOW, "a@example.test", None)
        .await
        .expect_err("quota");
    assert!(
        matches!(&erreur, Echec::Arrete(code) if code == "552"),
        "{erreur}"
    );
    let suite = verification(&app, NOW, "b@example.test", None).await;
    assert!(matches!(suite, Err(Echec::Arrete(_))));
    assert_eq!(faux.etat().connexions, 1);
}

#[tokio::test]
async fn starttls_est_obligatoire_rien_ne_part_en_clair() {
    let faux = FauxSmtp::demarrer().await;
    // La vraie configuration (pas `sans_tls`) : le faux serveur n'annonce pas
    // STARTTLS, donc rien ne doit lui être envoyé, ni message ni mot de passe.
    let mut config = faux.config();
    config.host = "localhost".into();
    config.sans_tls = false;
    config.pauses = vec![std::time::Duration::ZERO];
    let app = TestApp::with_smtp(config).await;
    let erreur = verification(&app, NOW, "a@example.test", None)
        .await
        .expect_err("sans TLS");
    assert!(matches!(erreur, Echec::Temporaire(_)), "{erreur}");
    assert!(faux.messages().is_empty());
    assert_eq!(faux.etat().connexions, 2);
}
