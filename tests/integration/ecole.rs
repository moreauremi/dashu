//! Page « Gérer l'école » (src/ecole.rs) : réservée à l'administrateur de son
//! école (404 pour les autres), des nombres et des dates, jamais une adresse.

use crate::common::entra::TID_A;
use crate::common::{ALICE, BOB, PASSWORD, TestApp};
use crate::organisations::{A1, A2, A3, ADMIN_A, B1, deux_ecoles};
use axum::http::StatusCode;
use dashu::ecole::Semaine;
use dashu::ecole::Venus::{Environ, OuPlus};
use dashu::organisations;

const ADMIN_B: &str = "direction@ecole-b.test";

/// Deux écoles, avec le mot de passe de l'administrateur de B.
async fn ecoles() -> (TestApp, i64, i64) {
    let (app, a, b) = deux_ecoles().await;
    dashu::auth::set_password(&app.state.db, ADMIN_B, PASSWORD.into())
        .await
        .unwrap();
    (app, a, b)
}

/// Aucune adresse d'un autre compte (ni les noms de domaine des autres) dans la page.
fn sans_adresse_des_autres(page: &str, propres: &[&str]) {
    for adresse in [ADMIN_A, ADMIN_B, A1, A2, A3, B1, ALICE, BOB] {
        if !propres.contains(&adresse) {
            assert!(!page.contains(adresse), "adresse rendue : {adresse}");
        }
    }
    assert!(!page.contains("ecole-b.test") || propres.contains(&ADMIN_B));
}

#[tokio::test]
async fn l_administrateur_voit_sa_page_et_seulement_des_nombres() {
    let (app, a, _) = ecoles().await;
    organisations::plafond(&app.state.db, a, 10).await.unwrap();
    let mut admin = app.logged_in(ADMIN_A).await;
    let response = admin.get("/ecole").await;
    assert_eq!(response.status, StatusCode::OK);
    let page = response.body;
    assert!(page.contains("École A") && !page.contains("École B"));
    // 4 comptes (l'administrateur et A1 à A3) : moins de 5, donc pas de nombre.
    assert!(
        page.contains("<strong>moins de 5</strong> sur 10 places"),
        "{page}"
    );
    sans_adresse_des_autres(&page, &[ADMIN_A]);
    // Moins de 5 comptes anciens : rien sur l'inactivité.
    assert!(page.contains("<strong>—</strong>"));
}

#[tokio::test]
async fn l_administrateur_de_l_autre_ecole_voit_la_sienne() {
    let (app, _, _) = ecoles().await;
    let mut admin_b = app.logged_in(ADMIN_B).await;
    let page = admin_b.get("/ecole").await.body;
    assert!(page.contains("École B") && !page.contains("École A"));
    // Les comptes de A (4) ne sont pas ceux de B (1 : son administrateur et B1 = 2).
    assert!(page.contains("<strong>moins de 5</strong> sur"), "{page}");
    sans_adresse_des_autres(&page, &[ADMIN_B]);
}

#[tokio::test]
async fn les_autres_comptes_recoivent_404() {
    let (app, _, _) = ecoles().await;
    for (email, qui) in [(A1, "élève"), (BOB, "personnel"), (ALICE, "installation")] {
        let mut client = app.logged_in(email).await;
        assert_eq!(
            client.get("/ecole").await.status,
            StatusCode::NOT_FOUND,
            "{qui}"
        );
    }
    let mut anonyme = app.client();
    assert_ne!(anonyme.get("/ecole").await.status, StatusCode::OK);
}

#[tokio::test]
async fn le_menu_n_est_propose_qu_a_l_administrateur_d_une_ecole() {
    let (app, _, _) = ecoles().await;
    let mut admin = app.logged_in(ADMIN_A).await;
    assert!(
        admin
            .get("/settings")
            .await
            .body
            .contains("href=\"/ecole\"")
    );
    for email in [A1, BOB, ALICE] {
        let mut client = app.logged_in(email).await;
        assert!(
            !client
                .get("/settings")
                .await
                .body
                .contains("href=\"/ecole\""),
            "{email}"
        );
    }
}

#[tokio::test]
async fn l_inactivite_est_arrondie_et_masquee() {
    let (app, a, _) = ecoles().await;
    // 12 élèves de plus dans A (15 en tout), tous ouverts depuis 40 jours.
    for n in 0..12 {
        let email = format!("autre{n}@ecole-a.test");
        app.add_user(&email).await;
        sqlx::query("UPDATE users SET organisation_id = ? WHERE email = ?")
            .bind(a)
            .bind(&email)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    let ancien = dashu::time::now() - 40 * 86_400;
    sqlx::query("UPDATE users SET created_at = ? WHERE organisation_id = ?")
        .bind(ancien)
        .bind(a)
        .execute(&app.state.db)
        .await
        .unwrap();
    // 15 élèves anciens ; 5 actifs le dernier dimanche : 10 inactifs. 8 comptes
    // reliés à Microsoft (les numéros 4 à 11) : environ 10.
    let now = dashu::time::now();
    let jour = now / 86_400;
    let dimanche = jour - (jour + 3) % 7 - 1;
    organisations::microsoft(&app.state.db, a, TID_A)
        .await
        .unwrap();
    for n in 4..12 {
        sqlx::query("UPDATE users SET entra_tid = ?, entra_oid = 'oid-' || id WHERE email = ?")
            .bind(TID_A)
            .bind(format!("autre{n}@ecole-a.test"))
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    for email in [A1, A2, A3, "autre0@ecole-a.test", "autre1@ecole-a.test"] {
        sqlx::query(
            "INSERT INTO activite_jour (user_id, jour) SELECT id, ? FROM users WHERE email = ?",
        )
        .bind(dimanche)
        .bind(email)
        .execute(&app.state.db)
        .await
        .unwrap();
    }
    dashu::ecole::figer_semaines(&app.state.db, now)
        .await
        .unwrap();
    let mut admin = app.logged_in(ADMIN_A).await;
    let avant = admin.get("/ecole").await.body;
    // Trois élèves inactifs et reliés à Microsoft partent entre deux visites :
    // recalculés, les deux nombres tomberaient à 5.
    sqlx::query(
        "DELETE FROM users WHERE email IN
             ('autre9@ecole-a.test', 'autre10@ecole-a.test', 'autre11@ecole-a.test')",
    )
    .execute(&app.state.db)
    .await
    .unwrap();
    dashu::ecole::figer_semaines(&app.state.db, now)
        .await
        .unwrap();
    let apres = admin.get("/ecole").await.body;
    for page in [avant, apres] {
        assert!(page.contains("environ <strong>10</strong>"), "{page}");
        assert!(!page.contains("<strong>10</strong> sur"), "{page}");
        assert!(
            page.contains("Environ 10 comptes connectés par Microsoft."),
            "{page}"
        );
    }
    // Tous inactifs : masqué (0 ou tous ne se montrent pas).
    for table in ["activite_jour", "semaines_ecole"] {
        sqlx::query(&format!("DELETE FROM {table}"))
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    dashu::ecole::figer_semaines(&app.state.db, now)
        .await
        .unwrap();
    let page = admin.get("/ecole").await.body;
    assert!(!page.contains("environ <strong>"), "{page}");
    assert!(page.contains("<strong>—</strong>"));
}

#[tokio::test]
async fn le_lien_actif_est_montre_sans_son_adresse_et_sans_celui_de_l_autre_ecole() {
    let (app, a, b) = ecoles().await;
    let mut admin = app.logged_in(ADMIN_A).await;
    assert!(admin.get("/ecole").await.body.contains("Aucun lien actif"));
    let clair = organisations::lien_creer(&app.state.db, a, 60, 150)
        .await
        .unwrap();
    organisations::lien_creer(&app.state.db, b, 10, 80)
        .await
        .unwrap();
    let page = admin.get("/ecole").await.body;
    assert_eq!(page.matches("Actif jusqu'au").count(), 1, "{page}");
    assert!(page.contains("150 demandes par jour au plus") && !page.contains("80 demandes"));
    assert!(!page.contains(&clair), "jeton rendu");
    // Révoqué : plus rien.
    organisations::lien_revoquer(&app.state.db, a)
        .await
        .unwrap();
    assert!(admin.get("/ecole").await.body.contains("Aucun lien actif"));
}

#[tokio::test]
async fn l_etat_de_microsoft_est_dit() {
    let (app, a, _) = ecoles().await;
    let mut admin = app.logged_in(ADMIN_A).await;
    assert!(admin.get("/ecole").await.body.contains("Pas activée"));
    organisations::microsoft(&app.state.db, a, TID_A)
        .await
        .unwrap();
    let page = admin.get("/ecole").await.body;
    assert!(page.contains("<strong>Activée</strong>") && !page.contains("uniquement"));
    // Aucun élève lié : un total sur moins de 5 personnes n'est pas montré.
    assert!(page.contains("n'est pas montré"), "{page}");
    assert!(!page.contains("comptes connectés par Microsoft."));
    // « Microsoft seul » ferme la session ouverte par mot de passe : sa ligne
    // (« uniquement ») n'est pas testée ici, faute d'une session Microsoft.
}

/// La page Confidentialité dit ce que « Gérer l'école » montre : plus de « aucun
/// accès » à l'école, et le bloc des nombres à la place.
#[tokio::test]
async fn la_confidentialite_decrit_la_page_gerer_l_ecole() {
    let app = TestApp::new().await;
    let page = app.client().get("/confidentialite").await.body;
    assert!(
        !page.contains("aucun accès</strong> à ton compte"),
        "ancienne phrase"
    );
    assert!(page.contains("page «\u{a0}Gérer l'école\u{a0}» qui ne montre que des"));
    assert!(page.contains("Jamais un nom, une adresse ou ce que fait une personne."));
    assert!(page.contains("sur moins de 5 personnes"));
    assert!(page.contains("au moins un jour, et combien au moins trois jours"));
    // Ce qui reste vrai : elle ne voit pas le contenu.
    assert!(page.contains("ne peut ni ouvrir ton compte ni lire ce qu'il contient"));
}

#[tokio::test]
async fn les_actifs_par_semaine_sont_des_totaux_de_semaines_finies() {
    let (app, a, _) = ecoles().await;
    let db = &app.state.db;
    // Mercredi 23 décembre 2026 à midi (UTC) : la dernière semaine finie part du 14.
    let now = 1_798_027_200;
    let lundi = now / 86_400 - 2 - 7;
    // 12 élèves de plus dans A (15 en tout), ouverts bien avant.
    for n in 0..12 {
        let email = format!("autre{n}@ecole-a.test");
        app.add_user(&email).await;
        sqlx::query("UPDATE users SET organisation_id = ? WHERE email = ?")
            .bind(a)
            .bind(&email)
            .execute(db)
            .await
            .unwrap();
    }
    sqlx::query("UPDATE users SET created_at = ? WHERE organisation_id = ?")
        .bind(now - 60 * 86_400)
        .bind(a)
        .execute(db)
        .await
        .unwrap();
    // 8 le lundi, 6 d'entre eux le dimanche : 8, arrondi à 10. La semaine
    // d'avant, 4 : masqué. Encore avant, 12 sur 15 : un minimum. Celle
    // qui n'est pas finie n'est pas montrée.
    for (combien, jour) in [
        (8, lundi),
        (6, lundi + 6),
        (4, lundi - 1),
        (12, lundi - 14),
        (12, lundi + 7),
    ] {
        sqlx::query(
            "INSERT INTO activite_jour (user_id, jour)
             SELECT id, ? FROM users WHERE email LIKE 'autre%' ORDER BY id LIMIT ?",
        )
        .bind(jour)
        .bind(combien)
        .execute(db)
        .await
        .unwrap();
    }
    // L'administrateur de l'école ne compte jamais (il ferait passer 4 à 5).
    sqlx::query(
        "INSERT INTO activite_jour (user_id, jour) SELECT id, ? FROM users WHERE email = ?",
    )
    .bind(lundi - 1)
    .bind(ADMIN_A)
    .execute(db)
    .await
    .unwrap();
    dashu::ecole::figer_semaines(db, now).await.unwrap();
    let semaines = dashu::ecole::actifs_par_semaine(db, a).await.unwrap();
    // Deux jours au plus : personne n'est venu trois jours.
    let attendu = [
        ("du 14 décembre au 20 décembre", Some(Environ(10))),
        ("du 7 décembre au 13 décembre", None),
        ("du 30 novembre au 6 décembre", Some(OuPlus(10))),
        ("du 23 novembre au 29 novembre", None),
    ]
    .map(|(dates, actifs)| Semaine {
        dates: dates.into(),
        actifs,
        reguliers: None,
        inactifs: None,
        microsoft: None,
    });
    assert_eq!(semaines, attendu);

    let texte = organisations::totaux(db).await.unwrap();
    assert!(
        texte.contains(
            "du 14 décembre au 20 décembre : au moins un jour, environ 10 ; au moins trois jours, masqué\n"
        ),
        "{texte}"
    );
    assert!(texte.contains("École B") && !texte.contains('@'), "{texte}");
}

#[tokio::test]
async fn les_eleves_venus_trois_jours_se_comptent_dans_une_meme_semaine() {
    let (app, a, _) = ecoles().await;
    let db = &app.state.db;
    let now = dashu::time::now();
    let jour = now / 86_400;
    // Le lundi de la semaine en cours, et celui de la dernière semaine finie.
    let ce_lundi = jour - (jour + 3) % 7;
    let lundi = ce_lundi - 7;
    // 40 élèves : A1 à A3, et les numéros 1 à 37.
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 37)
         INSERT INTO users (id, email, first_name, last_name, username, created_at, organisation_id)
         SELECT 900000 + i, 'e' || i || '@ecole-a.test', 'E', 'E', 'eleve' || i, 0, ? FROM n",
    )
    .bind(a)
    .execute(db)
    .await
    .unwrap();
    sqlx::query("UPDATE users SET created_at = 0 WHERE organisation_id = ?")
        .bind(a)
        .execute(db)
        .await
        .unwrap();
    // 20 venus, dont 9 trois jours (lundi, mardi, dimanche). Les numéros 10 à 14
    // viennent trois jours de suite, mais à cheval sur deux semaines.
    for (premier, dernier, jour) in [
        (1, 20, lundi),
        (1, 14, lundi + 1),
        (1, 9, lundi + 6),
        (10, 14, lundi - 1),
    ] {
        sqlx::query(
            "INSERT INTO activite_jour (user_id, jour)
             SELECT id, ? FROM users WHERE id BETWEEN 900000 + ? AND 900000 + ?",
        )
        .bind(jour)
        .bind(premier)
        .bind(dernier)
        .execute(db)
        .await
        .unwrap();
    }
    let nombres = async |now: i64| {
        dashu::ecole::figer_semaines(db, now).await.unwrap();
        let semaines = dashu::ecole::actifs_par_semaine(db, a).await.unwrap();
        semaines
            .iter()
            .map(|s| (s.actifs, s.reguliers))
            .collect::<Vec<_>>()
    };
    // Les semaines finissent à minuit UTC : une demi-heure avant, celle qui
    // finit n'est pas encore figée.
    let minuit = ce_lundi * 86_400;
    let rien = (None, None);
    assert_eq!(
        nombres(minuit - 1_800).await,
        [(Some(Environ(5)), None), rien, rien, rien]
    );
    // Un second passage n'écrit rien de plus.
    let attendu = [
        (Some(Environ(20)), Some(Environ(10))),
        (Some(Environ(5)), None),
        rien,
        rien,
        rien,
    ];
    assert_eq!(nombres(minuit).await, attendu);
    assert_eq!(nombres(now).await, attendu);

    let texte = organisations::totaux(db).await.unwrap();
    assert!(
        texte.contains(" : au moins un jour, environ 20 ; au moins trois jours, environ 10\n"),
        "{texte}"
    );
    let mut admin = app.logged_in(ADMIN_A).await;
    let page = admin.get("/ecole").await.body;
    assert_eq!(page.matches("Semaine du ").count(), 4, "{page}");
    for (phrase, fois) in [
        ("Au moins un jour&nbsp;: environ 20<", 1),
        ("Au moins trois jours&nbsp;: environ 10<", 1),
        ("Au moins trois jours&nbsp;: pas montré<", 1),
        ("<strong>Pas montré<", 2),
    ] {
        assert_eq!(page.matches(phrase).count(), fois, "{phrase}\n{page}");
    }

    // Cinq élèves réguliers partent : recalculée, la semaine tomberait à 15 et
    // « pas montré ». Figée, elle ne bouge pas, même après un autre passage.
    sqlx::query("DELETE FROM users WHERE id BETWEEN 900001 AND 900005")
        .execute(db)
        .await
        .unwrap();
    assert_eq!(nombres(now).await, attendu);
    let apres = admin.get("/ecole").await.body;
    assert!(apres.contains("Au moins trois jours&nbsp;: environ 10<"));
}

#[tokio::test]
async fn les_semaines_figees_se_rattrapent_et_partent_avec_l_ecole() {
    let (app, a, b) = ecoles().await;
    let db = &app.state.db;
    let dates = async |ecole: i64| {
        let semaines = dashu::ecole::actifs_par_semaine(db, ecole).await.unwrap();
        semaines.into_iter().map(|s| s.dates).collect::<Vec<_>>()
    };
    let heure = |jour: i64, h: i64| jour * 86_400 + h * 3_600;
    // Le lundi 29 mars 2027 suit le passage à l'heure d'été : à 0 h 30 à Paris
    // (dimanche, 22 h 30 UTC), rien de neuf ; à 2 h (0 h UTC), la semaine est là.
    let lundi = 20_906;
    dashu::ecole::figer_semaines(db, heure(lundi, 0) - 5_400)
        .await
        .unwrap();
    assert_eq!(dates(a).await[0], "du 15 mars au 21 mars");
    dashu::ecole::figer_semaines(db, heure(lundi, 0))
        .await
        .unwrap();
    assert_eq!(dates(a).await[0], "du 22 mars au 28 mars");
    assert_eq!(dates(a).await.len(), 5);
    // Serveur éteint trois semaines, rallumé un mercredi : les trois sont là.
    dashu::ecole::figer_semaines(db, heure(lundi + 21 + 2, 9))
        .await
        .unwrap();
    assert_eq!(
        dates(a).await[..4],
        [
            "du 12 avril au 18 avril",
            "du 5 avril au 11 avril",
            "du 29 mars au 4 avril",
            "du 22 mars au 28 mars",
        ]
    );
    assert_eq!(dates(a).await.len(), 8);
    // Retour à l'heure d'hiver, le dimanche 31 octobre ; les semaines de plus de
    // 90 jours sont parties.
    dashu::ecole::figer_semaines(db, heure(lundi + 31 * 7, 0))
        .await
        .unwrap();
    assert_eq!(dates(a).await[0], "du 25 octobre au 31 octobre");
    assert_eq!(dates(a).await.len(), 4);

    // Fermée : plus de semaine, et le ménage n'en écrit plus. L'autre les garde.
    organisations::fermer(&app.state, a, true).await.unwrap();
    dashu::ecole::figer_semaines(db, heure(lundi + 31 * 7, 1))
        .await
        .unwrap();
    assert!(dates(a).await.is_empty());
    assert_eq!(dates(b).await.len(), 4);
    // Ligne de l'école effacée : la cascade emporte ce qui resterait.
    sqlx::query("INSERT INTO semaines_ecole (organisation_id, lundi) VALUES (?, 1)")
        .bind(a)
        .execute(db)
        .await
        .unwrap();
    sqlx::query("DELETE FROM organisations WHERE id = ?")
        .bind(a)
        .execute(db)
        .await
        .unwrap();
    assert!(dates(a).await.is_empty());
}
