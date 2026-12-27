//! Liens iCal chiffrés au repos (`calendar::liens`) : rien en clair dans la
//! base ni dans une sauvegarde, et des agendas qui marchent comme avant.

use std::path::Path;

use crate::agenda_groupe::une_date;
use crate::common::*;
use axum::http::StatusCode;
use dashu::calendar::ajout::{Refus, ajouter};
use dashu::calendar::liens;
use dashu::config::{Config, Env};
use dashu::notes::cle::{cle, ouvre_la_base};

const JETON: &str = "JETONTRESSECRET42";

fn base(app: &TestApp) -> String {
    let url = &app.state.config.database_url;
    url.trim_start_matches("sqlite://").to_string()
}

/// `texte` est-il dans la base, son journal WAL, ou une sauvegarde faite maintenant ?
async fn en_clair(app: &TestApp, texte: &str) -> bool {
    let base = base(app);
    let copie = format!("{base}-copie");
    sqlx::query("VACUUM INTO ?")
        .bind(&copie)
        .execute(&app.state.db)
        .await
        .unwrap();
    let trouve = [&base, &format!("{base}-wal"), &copie]
        .iter()
        .any(|fichier| {
            let octets = std::fs::read(fichier).unwrap_or_default();
            octets
                .windows(texte.len())
                .any(|morceau| morceau == texte.as_bytes())
        });
    std::fs::remove_file(copie).unwrap();
    trouve
}

/// Un agenda rangé comme avant 0091 : son lien en clair, sans empreinte.
async fn ancien(app: &TestApp, qui: &str, espace: i64, url: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO calendar_sources (id, user_id, space_id, name, ical_url, created_at)
         VALUES ((SELECT dernier + 1 FROM calendar_numero), ?, ?, 'Cours', ?, 0) RETURNING id",
    )
    .bind(app.user_id(qui).await)
    .bind(espace)
    .bind(url)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

/// Lien rangé, empreinte, erreur et nombre de dates d'un agenda.
async fn etat(app: &TestApp, id: i64) -> (String, Option<String>, Option<String>, i64) {
    sqlx::query_as(
        "SELECT ical_url, ical_empreinte, last_error,
                (SELECT count(*) FROM calendar_events WHERE source_id = s.id)
           FROM calendar_sources s WHERE id = ?",
    )
    .bind(id)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

async fn relire(app: &TestApp) {
    let mut alice = app.logged_in(ALICE).await;
    let r = alice
        .post("/calendar/refresh", &[("next", "/calendar")])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
}

async fn a_nettoyer(app: &TestApp) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM clair_a_effacer")
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn les_liens_d_avant_sont_chiffres_et_marchent_toujours() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    app.logged_in(BOB).await;
    app.share_space(ALICE, "ecole", BOB).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let (alice, bob) = (app.user_id(ALICE).await, app.user_id(BOB).await);
    let perso_bob = app.space_id(BOB, "perso").await;
    let url = format!("{}?k={JETON}", une_date().await);
    let commun = ancien(&app, ALICE, ecole, &url).await;
    let mien = ancien(&app, BOB, perso_bob, &url).await;
    // Effacé avant la mise à jour : son lien ne reste pas dans une page libre.
    let parti = ancien(&app, ALICE, ecole, &format!("https://e.test/{JETON}")).await;
    sqlx::query("DELETE FROM calendar_sources WHERE id = ?")
        .bind(parti)
        .execute(&app.state.db)
        .await
        .unwrap();
    sqlx::query("UPDATE calendar_sources SET partagee = 1 WHERE id = ?")
        .bind(commun)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert!(en_clair(&app, JETON).await && en_clair(&app, &url).await);
    app.state.db.close().await;

    let adresses = format!("{ALICE},{BOB}");
    let app = app.restarted(&[("ALLOWED_EMAILS", &adresses)]).await;
    assert!(!en_clair(&app, JETON).await && !en_clair(&app, &url).await);
    assert_eq!(a_nettoyer(&app).await, 0);
    for id in [commun, mien] {
        let (range, empreinte, ..) = etat(&app, id).await;
        assert_eq!(cle().lien_d_agenda(id, &range).unwrap(), url);
        // À clé, et la même d'un agenda à l'autre : elle sert à comparer.
        assert_eq!(empreinte.unwrap(), liens::empreinte(&url));
    }
    assert_ne!(etat(&app, commun).await.0, etat(&app, mien).await.0);

    // Il se relit, il est déjà ajouté, et déjà partagé dans le groupe.
    relire(&app).await;
    let (_, _, erreur, dates) = etat(&app, commun).await;
    assert_eq!((erreur, dates), (None, 1));
    let refus = ajouter(&app.state, alice, ecole, &url).await.unwrap();
    assert!(matches!(refus, Err(Refus::Deja(id)) if id == commun));
    let refus = ajouter(&app.state, bob, perso_bob, &url).await.unwrap();
    assert!(matches!(refus, Err(Refus::Deja(id)) if id == mien));
    let mut web = app.logged_in(BOB).await;
    let partager = format!("/calendar/sources/{mien}/partager");
    let r = web.post(&partager, &[("espace", &ecole.to_string())]).await;
    let page = web.follow(r).await.body;
    assert!(page.contains("Le groupe a déjà cet agenda"), "{page}");
    let reglages = app.logged_in(ALICE).await.get("/settings/agenda").await;
    assert!(reglages.body.contains("http://127.0.0.1/…") && !reglages.body.contains(JETON));

    // Un second démarrage ne refait rien.
    let avant = etat(&app, commun).await;
    app.state.db.close().await;
    let app = app.restarted(&[]).await;
    assert_eq!(etat(&app, commun).await, avant);
    // Un agenda ajouté depuis n'est jamais écrit en clair.
    let neuf = format!("{}?k={JETON}", une_date().await);
    ajouter(&app.state, alice, ecole, &neuf)
        .await
        .unwrap()
        .unwrap();
    assert!(!en_clair(&app, JETON).await);
}

#[tokio::test]
async fn une_coupure_ne_perd_aucun_lien_et_le_demarrage_suivant_finit() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    let perso = app.space_id(ALICE, "perso").await;
    let urls: Vec<String> = (0..3)
        .map(|n| format!("https://e.test/{n}.ics?k={JETON}"))
        .collect();
    let mut ids = Vec::new();
    for url in &urls {
        ids.push(ancien(&app, ALICE, perso, url).await);
    }
    // Coupé au milieu : la transaction n'est pas validée, tout reste comme avant.
    let mut tx = app.state.db.begin().await.unwrap();
    liens::poser(&mut tx, ids[0], &urls[0]).await.unwrap();
    drop(tx);
    assert_eq!(etat(&app, ids[0]).await.0, urls[0]);
    // Coupé entre le chiffrement et l'effacement de l'ancien clair.
    app.seal_plain_links().await;
    assert_eq!(a_nettoyer(&app).await, 1);
    assert!(
        en_clair(&app, JETON).await,
        "le journal garde l'ancien clair"
    );
    app.state.db.close().await;

    let app = app.restarted(&[]).await;
    assert_eq!(a_nettoyer(&app).await, 0);
    assert!(!en_clair(&app, JETON).await);
    for (id, url) in ids.iter().zip(&urls) {
        let range = etat(&app, *id).await.0;
        assert_eq!(&cle().lien_d_agenda(*id, &range).unwrap(), url);
    }
}

#[tokio::test]
async fn un_nettoyage_gene_par_un_lecteur_reste_a_faire() {
    use sqlx::ConnectOptions;
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    let perso = app.space_id(ALICE, "perso").await;
    ancien(&app, ALICE, perso, &format!("https://e.test/{JETON}")).await;
    app.seal_plain_links().await;
    let url = app.state.config.database_url.clone();
    let mut lecteur = dashu::db::options(&url).unwrap().connect().await.unwrap();
    sqlx::query("BEGIN").execute(&mut lecteur).await.unwrap();
    sqlx::query("SELECT count(*) FROM calendar_sources")
        .fetch_one(&mut lecteur)
        .await
        .unwrap();
    dashu::notes::cle::effacer_le_clair(&url).await;
    assert_eq!(a_nettoyer(&app).await, 1);

    sqlx::query("ROLLBACK").execute(&mut lecteur).await.unwrap();
    dashu::notes::cle::effacer_le_clair(&url).await;
    assert_eq!(a_nettoyer(&app).await, 0);
    assert!(!en_clair(&app, JETON).await);
}

#[tokio::test]
async fn un_nettoyage_qui_tue_le_serveur_n_est_tente_que_trois_fois() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    let perso = app.space_id(ALICE, "perso").await;
    ancien(&app, ALICE, perso, "https://e.test/a.ics").await;
    app.seal_plain_links().await;
    for attendu in [true, true, true, false] {
        let a_faire = dashu::notes::cle::clair_a_effacer(&app.state.db).await;
        assert_eq!(a_faire.unwrap(), attendu);
    }
}

#[tokio::test]
async fn sans_note_un_lien_chiffre_exige_la_bonne_cle() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    let perso = app.space_id(ALICE, "perso").await;
    ancien(&app, ALICE, perso, "https://e.test/a.ics").await;
    let base = base(&app);
    let (bonne, autre, absente) = (
        test_key_file(&app.state.config.database_url),
        format!("{base}-autre-cle"),
        format!("{base}-cle-absente"),
    );
    std::fs::write(&autre, "08".repeat(32)).unwrap();
    sqlx::query("DELETE FROM notes")
        .execute(&app.state.db)
        .await
        .unwrap();
    // Encore en clair : n'importe quelle clé convient, même absente.
    ouvre_la_base(Path::new(&base), Path::new(&absente))
        .await
        .unwrap();
    app.seal_plain_links().await;

    let demarrer = async |cle: &str| {
        let env = Env::from_pairs([
            ("DATABASE_URL", app.state.config.database_url.as_str()),
            ("SESSION_SECRET", app.state.config.session_secret.as_str()),
            ("NOTES_KEY_FILE", cle),
        ]);
        Config::load(&env).await.map(|_| ())
    };
    let verifier = async |cle: &str| ouvre_la_base(Path::new(&base), Path::new(cle)).await;
    let erreur = demarrer(&absente).await.unwrap_err().to_string();
    assert!(erreur.contains("clé des notes absente"), "{erreur}");
    assert!(!Path::new(&absente).exists());
    assert!(verifier(&absente).await.is_err());
    let erreur = demarrer(&autre).await.unwrap_err().to_string();
    assert!(erreur.contains("ni les liens d'agenda"), "{erreur}");
    assert!(!erreur.contains("e.test"));
    assert!(verifier(&autre).await.is_err());
    verifier(&bonne).await.unwrap();
    std::fs::remove_file(autre).unwrap();
}

#[tokio::test]
async fn un_lien_abime_met_son_seul_agenda_en_echec() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    let perso = app.space_id(ALICE, "perso").await;
    let bon = ancien(&app, ALICE, perso, &une_date().await).await;
    let abime = ancien(&app, ALICE, perso, "https://e.test/b.ics").await;
    app.seal_plain_links().await;
    // Le lien d'un autre agenda : il ne s'ouvre pas ici.
    sqlx::query(
        "UPDATE calendar_sources SET ical_url = (SELECT ical_url FROM calendar_sources WHERE id = ?)
          WHERE id = ?",
    )
    .bind(bon)
    .bind(abime)
    .execute(&app.state.db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO calendar_events (source_id, uid, title, starts_at, ends_at) VALUES (?, 'u', 'Gardé', 0, 9)")
        .bind(abime)
        .execute(&app.state.db)
        .await
        .unwrap();
    let range = etat(&app, abime).await.0;
    app.state.db.close().await;
    let app = app.restarted(&[("ALLOWED_EMAILS", ALICE)]).await;

    relire(&app).await;
    let (_, _, erreur, dates) = etat(&app, bon).await;
    assert_eq!((erreur, dates), (None, 1));
    let (encore, _, erreur, dates) = etat(&app, abime).await;
    assert_eq!((encore, dates), (range, 1), "rien n'est effacé");
    assert_eq!(erreur.as_deref(), Some(liens::ILLISIBLE));
    let page = app.logged_in(ALICE).await.get("/settings/agenda").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("retire cet agenda"));
}

#[tokio::test]
async fn deux_ajouts_simultanes_du_meme_lien_n_en_font_qu_un() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    let (alice, perso) = (app.user_id(ALICE).await, app.space_id(ALICE, "perso").await);
    let url = une_date().await;
    let (a, b) = tokio::join!(
        ajouter(&app.state, alice, perso, &url),
        ajouter(&app.state, alice, perso, &url)
    );
    let (entre, refuse) = match (a.unwrap(), b.unwrap()) {
        (Ok(id), Err(refus)) | (Err(refus), Ok(id)) => (id, refus),
        autre => panic!("{autre:?}"),
    };
    assert!(matches!(refuse, Refus::Deja(id) if id == entre));
    assert_eq!(etat(&app, entre).await.3, 1);
}
