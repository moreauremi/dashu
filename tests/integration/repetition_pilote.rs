//! Répétition générale du pilote : une école, 40 élèves derrière la même
//! adresse IP, du lien d'inscription à la clôture. Par les pages du site, avec
//! les réglages prévus (plafond de 41, annuaire et messagerie ouverts).
//!
//! `cargo test --test integration repetition_pilote -- --nocapture` : le récit.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use dashu::organisations::{self, Refusees};
use serde_json::json;

use crate::common::smtp::FauxSmtp;
use crate::common::{ALICE, Client, TestApp, TestResponse, note_id};
use crate::messagerie::{API, a_deux, dire, groupe, lire, repondre};
use crate::rejoindre::{attendre, csrf_de, jeton_du};

const ELEVES: usize = 40;
const MDP: &str = "un mot de passe assez long";
const ADMIN: &str = "direction@ecole-r.test";
const JOUR: i64 = 86_400;

fn adresse(n: usize) -> String {
    format!("eleve{n:02}@ecole-r.test")
}

async fn nombre(app: &TestApp, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&app.state.db)
        .await
        .unwrap_or_else(|e| panic!("{sql} : {e}"))
}

/// Un navigateur de la salle : la même adresse IP pour toute la classe.
fn navigateur(app: &TestApp) -> Client {
    let mut c = app.client();
    c.ip = "198.51.100.7".into();
    c
}

/// Recommence comme le ferait un élève, une seconde plus tard, si le site dit
/// « trop de demandes » ; compte ces attentes.
async fn ouvrir(c: &mut Client, chemin: &str, attentes: &mut usize) -> TestResponse {
    loop {
        let r = c.get(chemin).await;
        if r.status != StatusCode::TOO_MANY_REQUESTS {
            return r;
        }
        *attentes += 1;
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

async fn envoyer(
    c: &mut Client,
    chemin: &str,
    form: &[(&str, &str)],
    attentes: &mut usize,
) -> TestResponse {
    loop {
        let r = c.post_without_csrf(chemin, form).await;
        if r.status != StatusCode::TOO_MANY_REQUESTS {
            return r;
        }
        *attentes += 1;
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// Le nombre de lignes de chaque table.
async fn lignes(app: &TestApp) -> BTreeMap<String, i64> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    let mut compte = BTreeMap::new();
    for t in tables {
        let n = nombre(app, &format!("SELECT count(*) FROM \"{t}\"")).await;
        compte.insert(t, n);
    }
    compte
}

/// Les colonnes où `mot` se lit encore en clair.
async fn traces(app: &TestApp, mot: &str) -> Vec<String> {
    let colonnes: Vec<(String, String)> = sqlx::query_as(
        "SELECT m.name, p.name FROM sqlite_master m, pragma_table_info(m.name) p
          WHERE m.type = 'table' AND m.name NOT LIKE 'sqlite_%'",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    let mut vues = Vec::new();
    for (t, c) in colonnes {
        let sql =
            format!("SELECT count(*) FROM \"{t}\" WHERE CAST(\"{c}\" AS TEXT) LIKE '%{mot}%'");
        let n = nombre(app, &sql).await;
        if n > 0 {
            vues.push(format!("{t}.{c} ({n})"));
        }
    }
    vues
}

#[tokio::test]
async fn repetition_generale_du_pilote() {
    let faux = FauxSmtp::demarrer().await;
    let mut app = TestApp::pilote(faux.config()).await.avec_signalement();
    // Messagerie comme en ligne après le 8 janvier : joignable sans accord préalable.
    let config = Arc::make_mut(&mut app.state.config);
    config.messagerie = true;
    config.messagerie_pour_tous = 0;
    app.refaire_le_routeur();
    let db = app.state.db.clone();
    let avant = lignes(&app).await;
    let fichiers_avant = app.stored_files().len();

    // 1. L'école, son plafond, son lien, ses deux réglages.
    let ecole = organisations::creer(&db, "École R", "ecole-r.test", ADMIN, &Refusees::default())
        .await
        .unwrap();
    organisations::plafond(&db, ecole, 41).await.unwrap();
    let lien = organisations::lien_creer(&db, ecole, 60, 150)
        .await
        .unwrap();
    dashu::annuaire::regler(&db, ecole, true).await.unwrap();
    dashu::messagerie::regler(&db, ecole, true).await.unwrap();

    // 2. Toute la classe demande son lien en même temps, puis s'inscrit.
    let chemin = format!("/rejoindre/{lien}");
    let mut attentes = 0;
    for n in 0..ELEVES {
        let mut c = navigateur(&app);
        let page = ouvrir(&mut c, &chemin, &mut attentes).await;
        assert_eq!(page.status, StatusCode::OK, "élève {n}");
        let csrf = csrf_de(&page);
        let email = adresse(n);
        let r = envoyer(
            &mut c,
            &chemin,
            &[("_csrf", &csrf), ("email", &email)],
            &mut attentes,
        )
        .await;
        assert!(
            r.body.contains("un e-mail vient de partir"),
            "élève {n} : {}",
            r.body
        );
    }
    println!("RECIT demandes : {ELEVES}, attentes « trop de demandes » : {attentes}");
    let courriels = attendre(&faux, ELEVES).await;
    println!("RECIT courriels reçus : {}", courriels.len());
    let mut classe = Vec::new();
    attentes = 0;
    for n in 0..ELEVES {
        let email = adresse(n);
        let recu = courriels.iter().find(|m| m.a == [email.as_str()]).unwrap();
        let jeton = jeton_du(recu);
        let mut c = navigateur(&app);
        let page = ouvrir(
            &mut c,
            &format!("/inscription/confirmer?t={jeton}"),
            &mut attentes,
        )
        .await;
        assert_eq!(page.status, StatusCode::OK, "élève {n}");
        let csrf = csrf_de(&page);
        let nom = format!("eleve.{n:02}");
        let r = envoyer(
            &mut c,
            "/inscription/confirmer",
            &[
                ("_csrf", &csrf),
                ("t", &jeton),
                ("username", &nom),
                ("password", MDP),
                ("adulte", "on"),
                ("cgu", "on"),
            ],
            &mut attentes,
        )
        .await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "élève {n} : {}", r.body);
        let accueil = c.get("/").await;
        assert_eq!(accueil.status, StatusCode::OK);
        classe.push(c);
    }
    println!("RECIT inscrits : {ELEVES}, attentes « trop de demandes » : {attentes}");

    // 3. Le quarante et unième élève : plus de place, dit clairement.
    let mut c = navigateur(&app);
    let page = ouvrir(&mut c, &chemin, &mut attentes).await;
    let complet = if page.status == StatusCode::OK && page.body.contains("name=\"email\"") {
        let csrf = csrf_de(&page);
        envoyer(
            &mut c,
            &chemin,
            &[("_csrf", &csrf), ("email", "retard@ecole-r.test")],
            &mut attentes,
        )
        .await
    } else {
        page
    };
    assert!(
        complet.body.contains("a atteint son nombre de comptes"),
        "{}",
        complet.body
    );

    // 4. L'annuaire : les 39 autres et l'administration, aucune adresse.
    let page = classe[0].get("/mon-ecole").await;
    assert_eq!(page.status, StatusCode::OK);
    let suite = classe[0].get("/mon-ecole?page=2").await;
    let vus = (1..ELEVES)
        .filter(|n| format!("{}{}", page.body, suite.body).contains(&format!("@eleve.{n:02}")))
        .count();
    assert_eq!(vus, ELEVES - 1);
    println!("RECIT annuaire : {vus} élèves vus sur {}", ELEVES - 1);
    assert!(!page.body.replace(&adresse(0), "").contains("@ecole-r.test"));
    let r = classe[1].post("/settings/profil/trouvable", &[]).await;
    println!("RECIT retrait de l'annuaire : {}", r.status);
    let page = classe[0].get("/mon-ecole").await;
    println!(
        "RECIT après retrait, encore visible : {}",
        page.body.contains("@eleve.01")
    );

    // 5. Une note et un fichier chacun.
    for (n, c) in classe.iter_mut().enumerate() {
        let id = note_id(&c.post("/notes", &[]).await);
        let r = c
            .post(
                &format!("/notes/{id}"),
                &[("title", "Cours zq.titre"), ("body_md", "zq.contenu")],
            )
            .await;
        assert_eq!(r.status, StatusCode::OK, "note de l'élève {n}");
        let r = c.upload("cours.txt", b"zq.fichier").await;
        assert_eq!(
            r.status,
            StatusCode::CREATED,
            "fichier de l'élève {n} : {}",
            r.body
        );
    }
    let export = classe[2].get("/settings/donnees/export.zip").await;
    assert_eq!(export.status, StatusCode::OK);
    assert!(export.bytes.starts_with(b"PK"));

    // 6. Les messages : accepter, écrire à deux, un groupe, refuser.
    for (n, c) in classe.iter_mut().enumerate().take(12) {
        assert_eq!(c.get("/messages").await.status, StatusCode::OK);
        let r = c
            .post(
                "/messages/accord",
                &[("version", dashu::messagerie::accord::VERSION)],
            )
            .await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "accord de l'élève {n}");
        assert_eq!(c.get("/messages").await.status, StatusCode::OK);
    }
    let duo = a_deux(&app, &mut classe[3], &adresse(4)).await;
    dire(&mut classe[3], duo, "zq.bonjour").await;
    println!(
        "RECIT réponse à une première prise de contact : {}",
        repondre(&mut classe[4], duo, true).await
    );
    let insulte = dire(&mut classe[4], duo, "zq.insulte").await;
    let gens: Vec<String> = (4..10).map(adresse).collect();
    let gens: Vec<&str> = gens.iter().map(String::as_str).collect();
    let g = groupe(&app, &mut classe[3], "zq.projet", &gens).await;
    dire(&mut classe[3], g, "zq.groupe").await;
    // Un élève qui n'a jamais ouvert Messages est joignable, sans le savoir.
    let muet = a_deux(&app, &mut classe[3], &adresse(20)).await;
    dire(&mut classe[3], muet, "zq.muet").await;
    let r = classe[20].get("/messages").await;
    println!(
        "RECIT élève jamais venu dans Messages : page {}, conditions montrées d'abord : {}",
        r.status,
        r.body.contains("/messages/accord")
    );
    let r = classe[21].get("/messages").await;
    assert_eq!(r.status, StatusCode::OK);
    let r = classe[21].post("/messages/retrait", &[]).await;
    println!("RECIT refus de Messages : {}", r.status);
    let cible = app.user_id(&adresse(21)).await;
    let r = classe[3]
        .post_json(&format!("{API}/conversations"), &json!({ "user": cible }))
        .await;
    assert_ne!(
        r.status,
        StatusCode::OK,
        "un élève qui a refusé est joignable"
    );
    // Un tiers de la classe ne lit rien.
    let r = classe[11].get(&format!("{API}/conversations/{duo}")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // 7. Un signalement, que Survol traite ; l'école n'en voit pas le contenu.
    let r = classe[3]
        .post(
            &format!("/signaler/message/{insulte}"),
            &[("motif", "harcelement"), ("texte", "zq.plainte")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/settings/instance/signalements").await;
    assert!(page.body.contains("zq.plainte") && page.body.contains("zq.insulte"));
    let sig = nombre(&app, "SELECT max(id) FROM signalements").await;
    let r = alice
        .post(
            &format!("/settings/instance/signalements/{sig}"),
            &[("action", "suspendre"), ("raison", "zq.raison")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let r = classe[4].get("/notes").await;
    println!("RECIT élève suspendu : {} vers {}", r.status, r.location());
    assert_ne!(r.status, StatusCode::OK);

    // 8. Trois semaines d'usage, puis la page de l'école.
    let maintenant = dashu::time::now();
    let jour = maintenant / JOUR;
    let lundi = jour - (jour + 3) % 7;
    sqlx::query("UPDATE users SET created_at = ? WHERE organisation_id = ?")
        .bind(maintenant - 40 * JOUR)
        .bind(ecole)
        .execute(&db)
        .await
        .unwrap();
    // (semaine, élèves venus, jours de venue) : une semaine moyenne, une très
    // bonne, une semaine de vacances.
    for (semaine, venus, jours) in [(1, 24, 4), (2, 38, 2), (3, 3, 1)] {
        for j in 0..jours {
            sqlx::query(
                "INSERT OR IGNORE INTO activite_jour (user_id, jour)
                 SELECT id, ? FROM users WHERE organisation_id = ? AND org_admin = 0
                  ORDER BY id LIMIT ?",
            )
            .bind(lundi - 7 * semaine + j)
            .bind(ecole)
            .bind(venus)
            .execute(&db)
            .await
            .unwrap();
        }
    }
    dashu::ecole::figer_semaines(&db, maintenant).await.unwrap();
    for (reel, s) in [
        "24 venus 4 jours",
        "38 venus 2 jours",
        "3 venus 1 jour",
        "personne",
    ]
    .iter()
    .zip(dashu::ecole::actifs_par_semaine(&db, ecole).await.unwrap())
    {
        println!(
            "RECIT semaine ({reel}) : au moins un jour {:?}, au moins trois {:?}",
            s.actifs, s.reguliers
        );
    }
    app.add_user(ADMIN).await;
    let mut direction = app.logged_in(ADMIN).await;
    let page = direction.get("/ecole").await;
    assert_eq!(page.status, StatusCode::OK);
    for interdit in ["eleve", "zq.", "@ecole-r.test"] {
        let page = page.body.replace(ADMIN, "");
        assert!(
            !page.contains(interdit),
            "la page de l'école montre « {interdit} »"
        );
    }

    // 9. Un élève part de lui-même ; ses messages restent, sans son nom.
    let r = classe[5]
        .post("/settings/donnees/supprimer", &[("password", MDP)])
        .await;
    assert_eq!(r.location(), "/login?compte=supprime", "{}", r.body);
    let conversation = lire(&mut classe[3], g).await;
    assert!(!conversation.to_string().contains("eleve.05"));
    let mut c = navigateur(&app);
    let page = ouvrir(&mut c, &chemin, &mut attentes).await;
    println!(
        "RECIT place rendue après un départ : {}",
        page.body.contains("name=\"email\"")
    );

    // 10. La clôture, puis ce qui reste.
    let texte = organisations::fermer(&app.state, ecole, true)
        .await
        .unwrap();
    println!("RECIT clôture : {}", texte.trim());
    assert_eq!(classe[0].get("/").await.status, StatusCode::SEE_OTHER);
    let ferme = ouvrir(&mut c, &chemin, &mut attentes).await;
    assert_eq!(ferme.status, StatusCode::NOT_FOUND);
    println!(
        "RECIT fichiers sur le disque : {} avant, {} après",
        fichiers_avant,
        app.stored_files().len()
    );
    for (table, n) in lignes(&app).await {
        let depart = avant.get(&table).copied().unwrap_or(0);
        if n != depart {
            println!("RECIT reste dans {table} : {depart} avant, {n} après");
        }
    }
    // Le point : absent du base64, donc jamais dans une empreinte ni un identifiant de session tirés au sort.
    for mot in ["ecole-r.test", "eleve.", "zq."] {
        println!("RECIT traces de « {mot} » : {:?}", traces(&app, mot).await);
    }
    assert!(traces(&app, "@ecole-r.test").await.is_empty());
    assert!(traces(&app, "zq.").await.is_empty());
    assert_eq!(alice.get("/").await.status, StatusCode::OK);
}

/// Toute la classe valide son inscription au même instant : des homonymes, un
/// groupe à rejoindre, et deux places de moins que d'élèves.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn quarante_inscriptions_au_meme_instant() {
    let faux = FauxSmtp::demarrer().await;
    let app = TestApp::pilote(faux.config()).await;
    let db = &app.state.db;
    let ecole = organisations::creer(db, "École R", "ecole-r.test", ADMIN, &Refusees::default())
        .await
        .unwrap();
    let lien = organisations::lien_creer(db, ecole, 60, 150).await.unwrap();
    let chemin = format!("/rejoindre/{lien}");
    let mut attentes = 0;
    for n in 0..=ELEVES {
        let mut c = navigateur(&app);
        let csrf = csrf_de(&ouvrir(&mut c, &chemin, &mut attentes).await);
        let email = adresse(n);
        envoyer(
            &mut c,
            &chemin,
            &[("_csrf", &csrf), ("email", &email)],
            &mut attentes,
        )
        .await;
    }
    let courriels = attendre(&faux, ELEVES + 1).await;
    let mut prets = Vec::new();
    for n in 0..=ELEVES {
        let email = adresse(n);
        let jeton = jeton_du(courriels.iter().find(|m| m.a == [email.as_str()]).unwrap());
        let mut c = navigateur(&app);
        let page = format!("/inscription/confirmer?t={jeton}");
        let csrf = csrf_de(&ouvrir(&mut c, &page, &mut attentes).await);
        prets.push((c, jeton, csrf));
    }
    let inscrire = |(mut c, jeton, csrf): (Client, String, String), n: usize| async move {
        // Dix élèves portent le même nom.
        let nom = if n.is_multiple_of(4) {
            "Martin".to_string()
        } else {
            format!("Dupont-{}", (b'a' + n as u8 / 2) as char)
        };
        let form = [
            ("_csrf", csrf.as_str()),
            ("t", &jeton),
            ("first_name", "Camille"),
            ("last_name", &nom),
            ("password", MDP),
            ("adulte", "on"),
            ("cgu", "on"),
        ];
        let r = envoyer(&mut c, "/inscription/confirmer", &form, &mut 0).await;
        let accueil = c.get("/").await.status;
        (r.status, r.body, accueil)
    };

    // La déléguée d'abord : le groupe de la classe est à elle.
    let deleguee = inscrire(prets.remove(0), 1).await;
    assert_eq!(deleguee.0, StatusCode::SEE_OTHER, "{}", deleguee.1);
    let groupe: i64 = sqlx::query_scalar(
        "INSERT INTO spaces (user_id, slug, name, color, icon, position)
         SELECT id, 'b3', 'B3 Dev', 'blue', 'school', 9 FROM users WHERE email = ? RETURNING id",
    )
    .bind(adresse(0))
    .fetch_one(db)
    .await
    .unwrap();
    organisations::groupe_regler(db, ecole, Some(groupe))
        .await
        .unwrap();
    // L'administration compte pour une place : il en reste 38 pour 40.
    organisations::plafond(db, ecole, ELEVES as i64)
        .await
        .unwrap();

    let mut ensemble = tokio::task::JoinSet::new();
    for (i, pret) in prets.into_iter().enumerate() {
        ensemble.spawn(inscrire(pret, i + 2));
    }
    let (mut inscrits, mut complets) = (0, 0);
    while let Some(fini) = ensemble.join_next().await {
        let (statut, page, accueil) = fini.unwrap();
        if statut == StatusCode::SEE_OTHER {
            assert_eq!(accueil, StatusCode::OK);
            inscrits += 1;
        } else {
            let raison = page.split("role=\"alert\"").nth(1).unwrap_or(&page);
            assert!(page.contains("Essai complet"), "{statut} : {raison}");
            complets += 1;
        }
    }
    assert_eq!((inscrits, complets), (ELEVES - 2, 2));
    for (quoi, attendu) in [
        ("comptes sans nom", "SELECT count(*) FROM users WHERE organisation_id IS NOT NULL AND email <> 'direction@ecole-r.test' AND username IS NULL", 0),
        ("noms différents", "SELECT count(DISTINCT username) FROM users WHERE username LIKE 'camille.%'", ELEVES - 1),
        ("membres du groupe", "SELECT count(*) FROM space_members", ELEVES - 2),
        ("sans espace à soi", "SELECT count(*) FROM users u WHERE u.organisation_id IS NOT NULL AND u.email <> 'direction@ecole-r.test' AND NOT EXISTS (SELECT 1 FROM spaces s WHERE s.user_id = u.id)", 0),
    ]
    .map(|(quoi, sql, n)| ((quoi, sql), n as i64))
    {
        assert_eq!(nombre(&app, quoi.1).await, attendu, "{}", quoi.0);
    }
}
