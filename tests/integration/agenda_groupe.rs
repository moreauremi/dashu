//! L'agenda d'un groupe (`src/calendar/groupe.rs`) : un lien collé une fois, les
//! dates chez tous les membres, et chez eux seulement ; le lien nulle part.
//!
//! Alice possède l'espace, Bob colle le lien, Claire rejoint, David n'en est pas.

use std::borrow::Cow;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use axum::http::{Method, StatusCode};
use axum::routing::get;
use dashu::calendar::ajout;
use dashu::time;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection};

use crate::common::{ALICE, BOB, Client, PASSWORD, TestApp, device, fake_service, subscription};
use crate::common::{between, token};
use crate::export::read_zip;
use crate::moment;

pub const CLAIRE: &str = "claire@example.test";
pub const DAVID: &str = "david@example.test";
/// Le jeton du lien : c'est lui qu'on cherche, l'adresse seule n'est pas un secret.
const SECRET: &str = "jetondugroupetressecret";

/// Un compte connecté une fois pour tout l'essai (cinq connexions d'affilée au
/// plus par compte), et son jeton d'API.
pub struct Compte {
    pub nom: &'static str,
    pub web: Client,
    pub jeton: String,
}

pub struct Gens {
    pub alice: Compte,
    pub bob: Compte,
    pub claire: Compte,
    pub david: Compte,
}

async fn compte(app: &TestApp, nom: &'static str) -> Compte {
    Compte {
        nom,
        web: app.logged_in(nom).await,
        jeton: token(app, nom, "Essai").await,
    }
}

/// Quatre comptes ; École d'Alice est partagée avec Bob. Rend l'espace.
pub async fn groupe(app: &TestApp) -> (i64, Gens) {
    app.add_user(CLAIRE).await;
    app.add_user(DAVID).await;
    let gens = Gens {
        alice: compte(app, ALICE).await,
        bob: compte(app, BOB).await,
        claire: compte(app, CLAIRE).await,
        david: compte(app, DAVID).await,
    };
    app.share_space(ALICE, "ecole", BOB).await;
    (app.space_id(ALICE, "ecole").await, gens)
}

pub fn demain_midi() -> i64 {
    time::day_start(time::paris_date(time::now()) + chrono::Days::new(1)) + 12 * 3600
}

/// Un agenda de `qui`, rangé dans `espace`, avec une date demain à midi.
pub async fn agenda(app: &TestApp, qui: &str, espace: i64, lien: &str, titre: &str) -> i64 {
    let source: i64 = sqlx::query_scalar(
        "INSERT INTO calendar_sources (id, user_id, space_id, name, ical_url, last_fetched_at, created_at)
         VALUES ((SELECT dernier + 1 FROM calendar_numero), ?, ?, 'Agenda commun', '', ?, 0) RETURNING id",
    )
    .bind(app.user_id(qui).await)
    .bind(espace)
    .bind(time::now())
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    app.set_link(source, lien).await;
    sqlx::query(
        "INSERT INTO calendar_events (source_id, uid, title, location, starts_at, ends_at)
         VALUES (?, 'uid-' || ?, ?, 'Salle A03', ?, ?)",
    )
    .bind(source)
    .bind(source)
    .bind(titre)
    .bind(demain_midi())
    .bind(demain_midi() + 3600)
    .execute(&app.state.db)
    .await
    .unwrap();
    source
}

pub fn lien(n: u32) -> String {
    format!("https://campus.example.test/{n}.ics?k={SECRET}")
}

/// L'agenda du groupe, collé et partagé par Bob comme sur le site.
async fn partage(app: &TestApp, bob: &mut Compte, espace: i64) -> i64 {
    let perso = app.space_id(BOB, "perso").await;
    let source = agenda(app, BOB, perso, &lien(1), "ZOOLOGIE").await;
    let r = partager(&mut bob.web, source, espace).await;
    assert_eq!(r, StatusCode::SEE_OTHER);
    assert_eq!(etat(app, source).await, Some((BOB.into(), espace, true)));
    source
}

async fn partager(client: &mut Client, source: i64, espace: i64) -> StatusCode {
    client
        .post(
            &format!("/calendar/sources/{source}/partager"),
            &[("espace", &espace.to_string())],
        )
        .await
        .status
}

/// (qui le gère, espace, partagé) ; `None` : effacé.
async fn etat(app: &TestApp, source: i64) -> Option<(String, i64, bool)> {
    sqlx::query_as(
        "SELECT u.email, s.space_id, s.partagee FROM calendar_sources s JOIN users u ON u.id = s.user_id WHERE s.id = ?",
    )
    .bind(source)
    .fetch_optional(&app.state.db)
    .await
    .unwrap()
}

/// Partout où `qui` lit des dates, depuis Perso : Agenda (jour et semaine),
/// Accueil du téléphone, widget, recherche, API, et le rail de l'Accueil.
async fn lectures(app: &TestApp, qui: &mut Compte) -> Vec<(String, String)> {
    let jour = time::paris_date(demain_midi()).format("%Y-%m-%d");
    let mut pages = Vec::new();
    for vue in ["day", "week"] {
        let page = format!("/e/perso/calendar?view={vue}&date={jour}");
        let r = qui.web.get(&page).await;
        assert_eq!(r.status, StatusCode::OK, "{page}");
        pages.push((page, r.body));
    }
    // Le rail n'est pas là pour un compte tout neuf, qui n'a encore aucune date.
    let accueil = qui.web.get("/e/perso/").await.body;
    let rail = between(&accueil, r#"<div id="rail-corps" hx-get=""#, "\"")
        .map(|adresse| adresse.replace("&#38;", "&").replace("&amp;", "&"));
    let fragments = [
        "/e/perso/widgets/aujourdhui".to_string(),
        "/e/perso/widgets/courses".into(),
        "/cmd/recherche?q=zoologie".into(),
    ];
    for page in fragments.into_iter().chain(rail) {
        let r = qui.web.get_fragment(&page).await;
        assert_eq!(r.status, StatusCode::OK, "{page}");
        pages.push((page, r.body));
    }
    let (status, json) = app
        .api(Method::GET, "/api/v1/calendar", None, Some(&qui.jeton))
        .await;
    assert_eq!(status, StatusCode::OK);
    pages.push(("api".into(), json.to_string()));
    pages
}

/// Les pages où `qui` voit la date du groupe.
pub async fn voit(app: &TestApp, qui: &mut Compte) -> Vec<String> {
    lectures(app, qui)
        .await
        .into_iter()
        .filter(|(_, corps)| corps.to_uppercase().contains("ZOOLOGIE"))
        .map(|(page, _)| page)
        .collect()
}

async fn assert_voit(app: &TestApp, qui: &mut Compte) {
    let vues = voit(app, qui).await;
    assert_eq!(vues.len(), 7, "{} ne voit que {vues:?}", qui.nom);
}

async fn assert_ne_voit_rien(app: &TestApp, qui: &mut Compte) {
    let vues = voit(app, qui).await;
    assert!(vues.is_empty(), "{} voit {vues:?}", qui.nom);
}

#[tokio::test]
async fn tous_les_membres_ont_les_dates_et_eux_seuls() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    // Rangé dans l'espace partagé sans être partagé, comme avant : privé.
    let prive = agenda(&app, BOB, espace, &lien(9), "Secret de Bob").await;
    // Plus tard que la date du groupe : l'Accueil n'annonce que la première.
    sqlx::query("UPDATE calendar_events SET starts_at = starts_at + 7200, ends_at = ends_at + 7200 WHERE source_id = ?")
        .bind(prive)
        .execute(&app.state.db)
        .await
        .unwrap();
    for (_, corps) in lectures(&app, &mut g.alice).await {
        assert!(!corps.contains("Secret de Bob"));
    }

    partage(&app, &mut g.bob, espace).await;
    assert_voit(&app, &mut g.alice).await;
    assert_voit(&app, &mut g.bob).await;
    assert_ne_voit_rien(&app, &mut g.claire).await;
    assert_ne_voit_rien(&app, &mut g.david).await;
    for (_, corps) in lectures(&app, &mut g.alice).await {
        assert!(!corps.contains("Secret de Bob"));
    }

    // Claire rejoint : tout de suite.
    app.share_space(ALICE, "ecole", CLAIRE).await;
    assert_voit(&app, &mut g.claire).await;
    assert_ne_voit_rien(&app, &mut g.david).await;

    // Retirée : plus rien, à la requête suivante.
    let claire = app.user_id(CLAIRE).await;
    let r = g
        .alice
        .web
        .post(
            &format!("/settings/spaces/{espace}/members/{claire}/remove"),
            &[],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_ne_voit_rien(&app, &mut g.claire).await;
    assert_voit(&app, &mut g.bob).await;
}

/// Le jeton du lien n'est dans aucune page, adresse, archive ni réponse d'API.
async fn lien_introuvable(app: &TestApp, g: &mut Gens, espace: i64, source: i64) {
    for qui in [&mut g.alice, &mut g.bob, &mut g.david] {
        for (page, corps) in lectures(app, qui).await {
            assert!(!corps.contains(SECRET), "{} {page}", qui.nom);
        }
        for page in [
            "/e/perso/".to_string(),
            "/settings/agenda".into(),
            "/settings/espaces".into(),
            format!("/settings/spaces/{espace}/members"),
            format!("/calendar/sources/{source}"),
            format!("/calendar/sources/{source}?partager={espace}"),
        ] {
            let r = qui.web.get(&page).await;
            assert!(!r.body.contains(SECRET), "{} {page}", qui.nom);
            assert!(!r.location().contains(SECRET), "{} {page}", qui.nom);
        }
        let export = qui.web.get("/settings/donnees/export.zip").await;
        assert_eq!(export.status, StatusCode::OK);
        for (nom, octets) in read_zip(&export.bytes).expect("python3") {
            let texte = String::from_utf8_lossy(&octets);
            assert!(!texte.contains(SECRET), "{} {nom}", qui.nom);
        }
        for chemin in ["/api/v1/calendar/sources", "/api/v1/spaces"] {
            let (_, json) = app.api(Method::GET, chemin, None, Some(&qui.jeton)).await;
            assert!(!json.to_string().contains(SECRET), "{} {chemin}", qui.nom);
        }
    }
}

#[tokio::test]
async fn le_lien_ne_se_relit_nulle_part() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    let source = partage(&app, &mut g.bob, espace).await;
    lien_introuvable(&app, &mut g, espace, source).await;
    // L'agenda d'un autre membre n'est même pas dans la liste de l'API.
    let jeton = g.alice.jeton.clone();
    let liste = async || {
        app.api(Method::GET, "/api/v1/calendar/sources", None, Some(&jeton))
            .await
            .1
    };
    assert_eq!(liste().await.as_array().unwrap().len(), 0);

    // Bob part : Alice le gère, sans pouvoir lire son lien pour autant.
    g.bob
        .web
        .post(&format!("/settings/spaces/{espace}/leave"), &[])
        .await;
    assert_eq!(liste().await.as_array().unwrap().len(), 1);
    lien_introuvable(&app, &mut g, espace, source).await;
}

#[tokio::test]
async fn la_personne_qui_part_laisse_l_agenda_au_groupe() {
    // Il part, il est retiré, il supprime son compte.
    for depart in 0..3 {
        let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
        let (espace, mut g) = groupe(&app).await;
        app.share_space(ALICE, "ecole", CLAIRE).await;
        let source = partage(&app, &mut g.bob, espace).await;
        // Un agenda privé rangé là : il rentre chez Bob, ou part avec lui.
        let prive = agenda(&app, BOB, espace, &lien(2), "Privé").await;
        let bob_id = app.user_id(BOB).await;
        let r = match depart {
            0 => {
                g.bob
                    .web
                    .post(&format!("/settings/spaces/{espace}/leave"), &[])
                    .await
            }
            1 => {
                g.alice
                    .web
                    .post(
                        &format!("/settings/spaces/{espace}/members/{bob_id}/remove"),
                        &[],
                    )
                    .await
            }
            _ => {
                g.bob
                    .web
                    .post("/settings/donnees/supprimer", &[("password", PASSWORD)])
                    .await
            }
        };
        assert_eq!(r.status, StatusCode::SEE_OTHER, "départ {depart}");
        assert_eq!(
            etat(&app, source).await,
            Some((ALICE.into(), espace, true)),
            "départ {depart}"
        );
        assert_voit(&app, &mut g.alice).await;
        assert_voit(&app, &mut g.claire).await;
        if depart == 2 {
            assert_eq!(etat(&app, prive).await, None);
            continue;
        }
        let perso = app.space_id(BOB, "perso").await;
        assert_eq!(etat(&app, prive).await, Some((BOB.into(), perso, false)));
        assert_ne_voit_rien(&app, &mut g.bob).await;
        // Il ne peut plus ni l'ouvrir, ni le renommer, ni le retirer.
        let chemin = format!("/calendar/sources/{source}");
        assert_eq!(g.bob.web.get(&chemin).await.status, StatusCode::NOT_FOUND);
        let retour = g.bob.web.post(&format!("{chemin}/retirer"), &[]).await;
        assert_eq!(retour.status, StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn seuls_la_personne_qui_l_a_colle_et_le_proprietaire_le_retirent() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    app.share_space(ALICE, "ecole", CLAIRE).await;
    let source = partage(&app, &mut g.bob, espace).await;
    let chemin = format!("/calendar/sources/{source}");
    let retirer = format!("{chemin}/retirer");
    let membres = format!("/settings/spaces/{espace}/members");

    // Claire le voit dans la page Membres, sans bouton ; David rien du tout.
    let page = g.claire.web.get(&membres).await.body;
    assert!(page.contains("Agenda commun") && page.contains("1 date · géré par"));
    assert!(!page.contains(&retirer));
    assert_eq!(
        g.david.web.get(&membres).await.status,
        StatusCode::NOT_FOUND
    );
    for client in [&mut g.claire.web, &mut g.david.web] {
        assert_eq!(
            client.post(&retirer, &[]).await.status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(client.get(&chemin).await.status, StatusCode::NOT_FOUND);
        let r = client
            .post(&format!("/settings/calendars/{source}/delete"), &[])
            .await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
        assert_eq!(
            partager(client, source, espace).await,
            StatusCode::NOT_FOUND
        );
    }
    assert!(etat(&app, source).await.is_some());

    // La personne qui l'a collé.
    assert!(g.bob.web.get(&membres).await.body.contains(&retirer));
    assert_eq!(g.bob.web.post(&retirer, &[]).await.location(), membres);
    assert_eq!(etat(&app, source).await, None);
    assert_ne_voit_rien(&app, &mut g.claire).await;

    // Le propriétaire de l'espace.
    let source = partage(&app, &mut g.bob, espace).await;
    let retirer = format!("/calendar/sources/{source}/retirer");
    assert!(g.alice.web.get(&membres).await.body.contains(&retirer));
    assert_eq!(g.alice.web.post(&retirer, &[]).await.location(), membres);
    assert_eq!(etat(&app, source).await, None);

    // Un agenda privé ne se retire pas par là, même par le propriétaire.
    let prive = agenda(&app, BOB, espace, &lien(3), "Privé").await;
    let r = g
        .alice
        .web
        .post(&format!("/calendar/sources/{prive}/retirer"), &[])
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert!(etat(&app, prive).await.is_some());
}

#[tokio::test]
async fn partager_demande_d_etre_dans_l_espace_et_d_avoir_l_agenda() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    let app = app.avec_paiement().await;
    g.bob.web.suivre(&app);
    let (perso, chez_david) = (
        app.space_id(BOB, "perso").await,
        app.space_id(DAVID, "ecole").await,
    );
    let source = agenda(&app, BOB, perso, &lien(1), "ZOOLOGIE").await;
    // Perso ne se partage pas, l'espace d'un autre n'existe pas, un espace archivé
    // non plus.
    for ailleurs in [perso, chez_david, 999_999] {
        assert_eq!(
            partager(&mut g.bob.web, source, ailleurs).await,
            StatusCode::NOT_FOUND
        );
        let r = g
            .bob
            .web
            .get(&format!("/calendar/sources/{source}?partager={ailleurs}"))
            .await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
        let r = g
            .bob
            .web
            .post(
                "/calendar/ajouter",
                &[("lien", &lien(5)), ("espace", &ailleurs.to_string())],
            )
            .await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
    let archive = async |quand: Option<i64>| {
        sqlx::query("UPDATE spaces SET archived_at = ? WHERE id = ?")
            .bind(quand)
            .bind(espace)
            .execute(&app.state.db)
            .await
            .unwrap();
    };
    archive(Some(1)).await;
    assert_eq!(
        partager(&mut g.bob.web, source, espace).await,
        StatusCode::NOT_FOUND
    );
    archive(None).await;
    // L'agenda d'un autre.
    let david = agenda(&app, DAVID, chez_david, &lien(2), "Chez David").await;
    assert_eq!(
        partager(&mut g.bob.web, david, espace).await,
        StatusCode::NOT_FOUND
    );
    // Compte en lecture seule.
    let essai = async |fin: Option<i64>| {
        sqlx::query("UPDATE users SET essai_jusqu_au = ? WHERE email = ?")
            .bind(fin)
            .bind(BOB)
            .execute(&app.state.db)
            .await
            .unwrap();
    };
    essai(Some(time::now() - 86_400)).await;
    partager(&mut g.bob.web, source, espace).await;
    essai(None).await;
    // Sans jeton CSRF.
    let r = g
        .bob
        .web
        .post_without_csrf(
            &format!("/calendar/sources/{source}/partager"),
            &[("espace", &espace.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(etat(&app, source).await, Some((BOB.into(), perso, false)));
    assert_eq!(etat(&app, david).await.unwrap().1, chez_david);
}

#[tokio::test]
async fn coller_pour_un_groupe_montre_les_dates_avant_de_partager() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    let membres = format!("/settings/spaces/{espace}/members");
    assert!(
        g.bob
            .web
            .get(&membres)
            .await
            .body
            .contains("Pas d'agenda partagé.")
    );

    // Une adresse locale est refusée ; la page garde le groupe, pas le lien.
    for local in [
        format!("https://127.0.0.1/a.ics?k={SECRET}"),
        format!("https://localhost/a.ics?k={SECRET}"),
        format!("webcal://192.168.1.10/a.ics?k={SECRET}"),
    ] {
        let r = g
            .bob
            .web
            .post(
                "/calendar/ajouter",
                &[("lien", &local), ("espace", &espace.to_string())],
            )
            .await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(r.body.contains("réseau local") && !r.body.contains(SECRET));
        assert!(
            r.body
                .contains(&format!(r#"name="espace" value="{espace}""#))
        );
    }
    let gardes: i64 = sqlx::query_scalar("SELECT count(*) FROM calendar_sources")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(gardes, 0);

    // Un lien déjà dans Survol : la même ligne est proposée au partage.
    let perso = app.space_id(BOB, "perso").await;
    let source = agenda(&app, BOB, perso, &lien(1), "ZOOLOGIE - MARTIN").await;
    let r = g
        .bob
        .web
        .post(
            "/calendar/ajouter",
            &[("lien", &lien(1)), ("espace", &espace.to_string())],
        )
        .await;
    let apercu = format!("/calendar/sources/{source}?partager={espace}");
    assert_eq!(r.location(), apercu);
    let page = g.bob.web.get(&apercu).await.body;
    assert!(page.contains("1 date trouvée"));
    assert!(page.contains("ZOOLOGIE - MARTIN, demain à 12:00, Salle A03"));
    assert!(page.contains("Partager avec l'autre personne"));
    assert!(page.contains("Le lien reste au groupe même si tu pars"));
    // Rien n'est partagé tant qu'on n'a pas dit oui.
    assert_ne_voit_rien(&app, &mut g.alice).await;

    assert_eq!(
        partager(&mut g.bob.web, source, espace).await,
        StatusCode::SEE_OTHER
    );
    assert_voit(&app, &mut g.alice).await;
    let page = g
        .bob
        .web
        .get(&format!("/calendar/sources/{source}"))
        .await
        .body;
    assert!(page.contains("Partagé avec") && page.contains("Ne plus partager avec le groupe"));

    // Partagé, il se renomme mais ne change plus d'espace.
    g.bob
        .web
        .post(
            &format!("/calendar/sources/{source}"),
            &[("name", "BTS SIO 2"), ("space_id", &perso.to_string())],
        )
        .await;
    assert_eq!(etat(&app, source).await, Some((BOB.into(), espace, true)));
    assert!(g.bob.web.get(&membres).await.body.contains("BTS SIO 2"));

    // L'invitation dit combien de dates, sans les montrer.
    sqlx::query(
        "INSERT INTO space_invitations (space_id, user_id, invited_by, created_at) VALUES (?, ?, ?, 0)",
    )
    .bind(espace)
    .bind(app.user_id(CLAIRE).await)
    .bind(app.user_id(ALICE).await)
    .execute(&app.state.db)
    .await
    .unwrap();
    let accueil = g.claire.web.get("/").await.body;
    assert!(accueil.contains("1 date. Tu l'auras en acceptant."));
    assert!(!accueil.contains("ZOOLOGIE"));

    // Acceptée : le message dit où est la date. Sans agenda partagé, rien de plus.
    for (reste, suite) in [(true, " Sa date est dans ton agenda."), (false, "")] {
        if !reste {
            sqlx::raw_sql(
                "DELETE FROM calendar_sources WHERE partagee = 1;
                 INSERT INTO space_invitations (space_id, user_id, invited_by, created_at)
                   SELECT space_id, user_id, user_id, 0 FROM space_members WHERE user_id = (SELECT id FROM users WHERE email LIKE 'claire%');
                 DELETE FROM space_members WHERE user_id = (SELECT id FROM users WHERE email LIKE 'claire%');",
            )
            .execute(&app.state.db)
            .await
            .unwrap();
        }
        let inv: i64 = sqlx::query_scalar("SELECT id FROM space_invitations")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
        let r = g
            .claire
            .web
            .post(&format!("/settings/invitations/{inv}/accept?next=/"), &[])
            .await;
        let page = g.claire.web.follow(r).await.body;
        assert!(
            page.contains(&format!("Tu es dans «\u{a0}École\u{a0}».{suite}<")),
            "{page}"
        );
    }

    // L'Agenda du groupe y mène ; celui de Perso, non.
    let lien = format!("/settings/spaces/{espace}/members#agenda-groupe");
    assert!(
        g.alice
            .web
            .get("/e/ecole/calendar")
            .await
            .body
            .contains(&lien)
    );
    assert!(
        !g.alice
            .web
            .get("/e/perso/calendar")
            .await
            .body
            .contains("#agenda-groupe")
    );
}

#[tokio::test]
async fn cinq_agendas_au_plus_et_jamais_deux_fois_le_meme() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    let (perso_bob, perso_alice) = (
        app.space_id(BOB, "perso").await,
        app.space_id(ALICE, "perso").await,
    );
    let membres = format!("/settings/spaces/{espace}/members");
    let premier = agenda(&app, BOB, perso_bob, &lien(0), "Date").await;
    partager(&mut g.bob.web, premier, espace).await;
    // Le même lien, collé par Alice : refusé, et il reste chez elle.
    let double = agenda(&app, ALICE, perso_alice, &lien(0), "Date").await;
    partager(&mut g.alice.web, double, espace).await;
    assert!(
        g.alice
            .web
            .get(&membres)
            .await
            .body
            .contains("a déjà cet agenda")
    );
    assert!(!etat(&app, double).await.unwrap().2);

    for n in 1..5 {
        let source = agenda(&app, BOB, perso_bob, &lien(n), "Date").await;
        partager(&mut g.bob.web, source, espace).await;
        assert!(etat(&app, source).await.unwrap().2, "{n}");
    }
    let sixieme = agenda(&app, ALICE, perso_alice, &lien(6), "Date").await;
    partager(&mut g.alice.web, sixieme, espace).await;
    let page = g.alice.web.get(&membres).await.body;
    assert!(page.contains("Cinq agendas partagés au plus dans un groupe."));
    assert!(!page.contains(r#"id="agenda-lien""#), "plus de champ");
    assert_eq!(
        etat(&app, sixieme).await,
        Some((ALICE.into(), perso_alice, false))
    );
}

#[tokio::test]
async fn une_date_aussi_a_soi_ne_s_affiche_qu_une_fois() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    partage(&app, &mut g.bob, espace).await;
    let chez_alice = app.space_id(ALICE, "entreprise").await;
    let sien = agenda(&app, ALICE, chez_alice, &lien(7), "ZOOLOGIE").await;
    let jeton = g.alice.jeton.clone();
    let combien = async |espace: &str| {
        let (_, json) = app
            .api(
                Method::GET,
                &format!("/api/v1/calendar{espace}"),
                None,
                Some(&jeton),
            )
            .await;
        json.as_array().unwrap().len()
    };
    let archive = async |quand: Option<i64>| {
        sqlx::query("UPDATE spaces SET archived_at = ? WHERE id = ?")
            .bind(quand)
            .bind(chez_alice)
            .execute(&app.state.db)
            .await
            .unwrap();
    };
    assert_eq!(combien("").await, 1);
    assert_eq!(combien("?space=perso").await, 1);
    assert_eq!(combien("?space=ecole").await, 1);
    assert_eq!(combien("?space=entreprise").await, 1);
    // Le sien dans un espace archivé : celle du groupe reparaît.
    archive(Some(1)).await;
    let widget = g.alice.web.get("/e/perso/widgets/courses").await.body;
    assert_eq!(widget.matches("ZOOLOGIE").count(), 1, "{widget}");
    archive(None).await;
    // Le sien rangé dans l'espace du groupe : une seule fois, là aussi.
    sqlx::query("UPDATE calendar_sources SET space_id = ? WHERE id = ?")
        .bind(espace)
        .bind(sien)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(combien("?space=ecole").await, 1);
    assert_eq!(combien("").await, 1);
    // Bob, lui, n'a que celle du groupe.
    assert_voit(&app, &mut g.bob).await;
}

#[tokio::test]
async fn les_rappels_de_cours_suivent_le_groupe_une_seule_fois() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    app.share_space(ALICE, "ecole", CLAIRE).await;
    partage(&app, &mut g.bob, espace).await;
    let chez_alice = app.space_id(ALICE, "perso").await;
    agenda(&app, ALICE, chez_alice, &lien(7), "ZOOLOGIE").await;
    let (origine, recus) = fake_service(&app).await;
    for (qui, cours) in [(ALICE, 15), (BOB, 15), (CLAIRE, 0), (DAVID, 15)] {
        let mut client = app.logged_in(qui).await;
        client
            .post_json(
                "/settings/notifications/abonnement",
                &subscription(&format!("{origine}/{qui}"), &device()),
            )
            .await;
        sqlx::query("UPDATE users SET remind_courses = ? WHERE email = ?")
            .bind(cours)
            .bind(qui)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    for minute in 0..3 {
        dashu::push::remind(&app.state, demain_midi() - 600 + minute * 60)
            .await
            .unwrap();
    }
    let mut a_qui: Vec<String> = recus.lock().unwrap().iter().map(|r| r.0.clone()).collect();
    a_qui.sort();
    // Claire a coupé les cours ; David n'est pas du groupe.
    assert_eq!(a_qui, [format!("/{ALICE}"), format!("/{BOB}")]);
}

#[tokio::test]
async fn verser_supprimer_puis_restaurer_l_espace() {
    // Contenu versé dans un autre espace d'Alice, lui aussi partagé.
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    let source = partage(&app, &mut g.bob, espace).await;
    app.share_space(ALICE, "entreprise", CLAIRE).await;
    let arrivee = app.space_id(ALICE, "entreprise").await;
    g.alice
        .web
        .post(
            &format!("/settings/spaces/{espace}/delete"),
            &[("content", "move"), ("target", &arrivee.to_string())],
        )
        .await;
    // Le groupe n'existe plus : l'agenda revient à Bob, chez lui.
    let chez_bob = Some((BOB.to_string(), app.space_id(BOB, "perso").await, false));
    assert_eq!(etat(&app, source).await, chez_bob);
    assert_voit(&app, &mut g.bob).await;
    assert_ne_voit_rien(&app, &mut g.alice).await;
    assert_ne_voit_rien(&app, &mut g.claire).await;

    // Corbeille, puis retour : l'espace revient à Alice sans les membres, et sans
    // leur agenda.
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    let source = partage(&app, &mut g.bob, espace).await;
    g.alice
        .web
        .post(
            &format!("/settings/spaces/{espace}/delete"),
            &[("content", "delete")],
        )
        .await;
    let chez_bob = Some((BOB.to_string(), app.space_id(BOB, "perso").await, false));
    assert_eq!(etat(&app, source).await, chez_bob);
    assert_ne_voit_rien(&app, &mut g.alice).await;
    assert_voit(&app, &mut g.bob).await;
    g.alice
        .web
        .post(&format!("/settings/trash/espace/{espace}/restore"), &[])
        .await;
    assert_eq!(etat(&app, source).await, chez_bob);
    assert_ne_voit_rien(&app, &mut g.alice).await;
}

#[tokio::test]
async fn le_proprietaire_supprime_son_compte_chacun_reprend_ses_agendas() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (_, mut g) = groupe(&app).await;
    app.share_space(BOB, "entreprise", CLAIRE).await;
    let espace = app.space_id(BOB, "entreprise").await;
    // Un agenda de Claire partagé avec le groupe, un autre rangé là pour elle
    // seule, et un rendez-vous.
    let perso = app.space_id(CLAIRE, "perso").await;
    let partage = agenda(&app, CLAIRE, perso, &lien(1), "ZOOLOGIE").await;
    assert_eq!(
        partager(&mut g.claire.web, partage, espace).await,
        StatusCode::SEE_OTHER
    );
    let prive = agenda(&app, CLAIRE, espace, &lien(2), "Dentiste").await;
    sqlx::query(
        "INSERT INTO events (user_id, space_id, title, location, starts_at, ends_at, all_day, created_at, updated_at)
         VALUES (?, ?, 'Rendez-vous', '', 10, 20, 0, 0, 0)",
    )
    .bind(app.user_id(CLAIRE).await)
    .bind(espace)
    .execute(&app.state.db)
    .await
    .unwrap();
    // Et un agenda de Bob, qui part avec lui.
    let de_bob = agenda(&app, BOB, espace, &lien(3), "Bob").await;

    let r = g
        .bob
        .web
        .post("/settings/donnees/supprimer", &[("password", PASSWORD)])
        .await;
    assert_eq!(r.location(), "/login?compte=supprime");
    for source in [partage, prive] {
        assert_eq!(
            etat(&app, source).await,
            Some((CLAIRE.into(), perso, false))
        );
    }
    assert_eq!(etat(&app, de_bob).await, None);
    let rendez_vous: i64 =
        sqlx::query_scalar("SELECT space_id FROM events WHERE title = 'Rendez-vous'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(rendez_vous, perso);
    assert_voit(&app, &mut g.claire).await;
}

#[tokio::test]
async fn un_agenda_de_plus_de_5000_dates_ne_se_partage_pas() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    let perso = app.space_id(BOB, "perso").await;
    // La date d'`agenda`, et cinq mille autres.
    let source = agenda(&app, BOB, perso, &lien(1), "ZOOLOGIE").await;
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000)
         INSERT INTO calendar_events (source_id, uid, title, location, starts_at, ends_at)
         SELECT ?, 'n' || i, 'Cours', '', i, i + 1 FROM n",
    )
    .bind(source)
    .execute(&app.state.db)
    .await
    .unwrap();
    partager(&mut g.bob.web, source, espace).await;
    assert_eq!(
        etat(&app, source).await,
        Some((BOB.into(), perso, false)),
        "refusé"
    );
    let page = g.bob.web.get("/e/perso/").await.body.replace('\u{a0}', " ");
    assert!(page.contains("plus de 5 000 dates"), "{page}");
    sqlx::query("DELETE FROM calendar_events WHERE uid = 'n1'")
        .execute(&app.state.db)
        .await
        .unwrap();
    partager(&mut g.bob.web, source, espace).await;
    assert_eq!(etat(&app, source).await, Some((BOB.into(), espace, true)));
}

#[tokio::test]
async fn deux_membres_qui_rafraichissent_ne_font_qu_une_lecture() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    let lectures = Arc::new(AtomicU32::new(0));
    let vues = lectures.clone();
    let router = axum::Router::new().route(
        "/edt.ics",
        get(move || {
            vues.fetch_add(1, Ordering::SeqCst);
            async {
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//essai//FR\r\nEND:VCALENDAR\r\n"
            }
        }),
    );
    let ecoute = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/edt.ics", ecoute.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(ecoute, router).await.unwrap() });
    let perso = app.space_id(BOB, "perso").await;
    let source = agenda(&app, BOB, perso, &url, "Date").await;
    partager(&mut g.bob.web, source, espace).await;

    // Le site pour l'une, l'API pour l'autre.
    g.alice.web.post("/calendar/refresh", &[]).await;
    assert_eq!(lectures.load(Ordering::SeqCst), 1);
    let jeton = g.bob.jeton.clone();
    let (status, json) = app
        .api(Method::POST, "/api/v1/calendar/refresh", None, Some(&jeton))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (json["sources"].as_i64(), json["failures"].as_i64()),
        (Some(1), Some(0))
    );
    assert_eq!(lectures.load(Ordering::SeqCst), 1);
    // Cinq minutes plus tard, il est relu ; un compte hors du groupe ne lit rien.
    sqlx::query("UPDATE calendar_sources SET last_attempt_at = ?")
        .bind(time::now() - 301)
        .execute(&app.state.db)
        .await
        .unwrap();
    g.david.web.post("/calendar/refresh", &[]).await;
    assert_eq!(lectures.load(Ordering::SeqCst), 1);
    // Les deux en même temps : la première réserve la lecture.
    tokio::join!(
        g.alice.web.post("/calendar/refresh", &[]),
        g.bob.web.post("/calendar/refresh", &[])
    );
    assert_eq!(lectures.load(Ordering::SeqCst), 2);
}

/// Un cours d'un seul tiret : son nom dépend de l'espace de l'agenda (une
/// école), pas de celui où la note est rangée.
const CEJM: &str = "CEJM - MARTIN P.";

#[tokio::test]
async fn chacun_prend_sa_note_chez_soi_et_personne_ne_lit_celle_de_l_autre() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    let source = partage(&app, &mut g.bob, espace).await;
    let (ici, apres) = (moment::a_14h(0), moment::a_14h(7));
    let seances = [
        moment::cours("a", CEJM, ici),
        moment::cours("b", CEJM, apres),
    ];
    moment::relire(&app, source, &seances).await;
    // L'École d'Alice est justement celle du groupe : chez elle, c'est Perso.
    let alice_chez_elle = app.space_id(ALICE, "perso").await;
    let bob_chez_lui = app.space_id(BOB, "ecole").await;
    let mots = ["Abricot", "Banane"];
    let mut notes = Vec::new();
    for (qui, chez_soi, mot) in [
        (&mut g.alice, alice_chez_elle, mots[0]),
        (&mut g.bob, bob_chez_lui, mots[1]),
    ] {
        let note = moment::prendre(&mut qui.web, espace, CEJM, ici).await;
        let titre = format!("Note {mot}");
        moment::enregistrer(&mut qui.web, note, &titre, &format!("Texte {mot}")).await;
        let chose = format!("Rendre {mot}");
        let adresse = moment::q("/tache", espace, CEJM, ici);
        let r = qui.web.post(&adresse, &[("titre", &chose)]).await;
        assert!(r.body.contains(&chose), "{}", r.body);
        let rangees: (i64, i64) = sqlx::query_as(
            "SELECT n.space_id, t.space_id FROM notes n JOIN tasks t ON t.user_id = n.user_id
              WHERE n.id = ? AND t.title = ?",
        )
        .bind(note)
        .bind(&chose)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
        assert_eq!(rangees, (chez_soi, chez_soi), "{}", qui.nom);
        // Le deuxième toucher rouvre la même.
        let encore = moment::prendre(&mut qui.web, espace, CEJM, ici).await;
        assert_eq!(encore, note);
        notes.push(note);
    }
    assert_ne!(notes[0], notes[1]);
    let dans_le_groupe: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM notes WHERE space_id = ?1)
              + (SELECT count(*) FROM tasks WHERE space_id = ?1)",
    )
    .bind(espace)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(dans_le_groupe, 0);

    // La semaine d'après, chacun retrouve ce qu'il a écrit, et rien de l'autre.
    for (i, qui) in [&mut g.alice, &mut g.bob].into_iter().enumerate() {
        let (a_soi, a_l_autre) = (mots[i], mots[1 - i]);
        let mut pages = lectures(&app, qui).await;
        let suite = moment::page(&mut qui.web, espace, CEJM, apres).await;
        for attendu in ["Note", "Texte", "Rendre"] {
            assert!(suite.contains(&format!("{attendu} {a_soi}")), "{suite}");
        }
        pages.push(("la fois d'après".into(), suite));
        let ce_jour = moment::page(&mut qui.web, espace, CEJM, ici).await;
        assert!(moment::ouvre(&ce_jour, notes[i]));
        pages.push(("ce jour".into(), ce_jour));
        // À côté de la note, rangée ailleurs que l'agenda : la prochaine fois.
        let rail = format!("/widgets/aujourdhui?page=note&note={}", notes[i]);
        let rail = qui.web.get_fragment(&rail).await.body;
        assert!(rail.contains("Prochain cours"), "{rail}");
        pages.push(("rail".into(), rail));
        for (page, corps) in pages {
            assert!(!corps.contains(a_l_autre), "{} lit {page}", qui.nom);
        }
        let r = qui.web.get(&format!("/notes/{}", notes[1 - i])).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }

    // Son École partagée à son tour, la prochaine note de Bob naît dans Perso.
    app.share_space(BOB, "ecole", DAVID).await;
    let note = moment::prendre(&mut g.bob.web, espace, CEJM, apres).await;
    let ou: i64 = sqlx::query_scalar("SELECT space_id FROM notes WHERE id = ?")
        .bind(note)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(ou, app.space_id(BOB, "perso").await);
}

#[tokio::test]
async fn la_note_de_chaque_membre_suit_la_date_du_groupe() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    app.share_space(ALICE, "ecole", CLAIRE).await;
    let source = partage(&app, &mut g.bob, espace).await;
    let (avant, ensuite) = (moment::a_14h(1), moment::a_14h(3) + 3600);
    moment::relire(&app, source, &[moment::cours("a", CEJM, avant)]).await;
    // Ni l'une ni l'autre n'a collé le lien.
    let mut notes = Vec::new();
    for qui in [&mut g.alice, &mut g.claire] {
        notes.push(moment::prendre(&mut qui.web, espace, CEJM, avant).await);
    }

    // Le jour et l'heure changent : chacune retrouve sa note, une seule fois.
    moment::relire(&app, source, &[moment::cours("a", CEJM, ensuite)]).await;
    for (qui, note) in [&mut g.alice, &mut g.claire].into_iter().zip(&notes) {
        let page = moment::page(&mut qui.web, espace, CEJM, ensuite).await;
        assert!(moment::ouvre(&page, *note), "{}", qui.nom);
        let encore = moment::prendre(&mut qui.web, espace, CEJM, ensuite).await;
        assert_eq!(encore, *note);
    }

    // Claire part : la date disparaît, sa note lui reste.
    sqlx::query("DELETE FROM space_members WHERE user_id = ?")
        .bind(app.user_id(CLAIRE).await)
        .execute(&app.state.db)
        .await
        .unwrap();
    let adresse = moment::q("", espace, CEJM, ensuite);
    let r = g.claire.web.get(&adresse).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = g
        .claire
        .web
        .get(&format!("/e/ecole/notes/{}", notes[1]))
        .await;
    assert_eq!(r.status, StatusCode::OK);
}

#[tokio::test]
async fn l_agenda_d_un_autre_ne_deplace_pas_ma_note() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    let ecole = app.space_id(BOB, "ecole").await;
    let (ici, ailleurs, plus_tard) = (moment::a_14h(1), moment::a_14h(5), moment::a_14h(3));
    // Bob a son agenda à lui, et une note.
    let a_lui = agenda(&app, BOB, ecole, &lien(1), "Date").await;
    moment::relire(&app, a_lui, &[moment::cours("a", CEJM, ici)]).await;
    let note = moment::prendre(&mut g.bob.web, ecole, CEJM, ici).await;
    // Alice partage un agenda qui porte le même `uid`, un autre jour.
    let perso = app.space_id(ALICE, "perso").await;
    let source = agenda(&app, ALICE, perso, &lien(2), "Autre").await;
    partager(&mut g.alice.web, source, espace).await;
    moment::relire(&app, source, &[moment::cours("a", CEJM, ailleurs)]).await;
    let page = moment::page(&mut g.bob.web, ecole, CEJM, ici).await;
    assert!(moment::ouvre(&page, note));

    // Son agenda à lui la déplace toujours.
    moment::relire(&app, a_lui, &[moment::cours("a", CEJM, plus_tard)]).await;
    let page = moment::page(&mut g.bob.web, ecole, CEJM, plus_tard).await;
    assert!(moment::ouvre(&page, note));

    // Retiré, puis collé à nouveau : le nouveau prend la suite.
    sqlx::query("DELETE FROM calendar_sources WHERE id = ?")
        .bind(a_lui)
        .execute(&app.state.db)
        .await
        .unwrap();
    let neuf = agenda(&app, BOB, ecole, &lien(3), "Date").await;
    moment::relire(&app, neuf, &[moment::cours("a", CEJM, ici)]).await;
    let page = moment::page(&mut g.bob.web, ecole, CEJM, ici).await;
    assert!(moment::ouvre(&page, note));
}

#[tokio::test]
async fn un_membre_signale_l_agenda_partage_sans_livrer_son_lien() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID])
        .await
        .avec_signalement();
    let (espace, mut g) = groupe(&app).await;
    app.share_space(ALICE, "ecole", CLAIRE).await;
    let source = partage(&app, &mut g.bob, espace).await;
    let page = format!("/signaler/agenda/{source}");
    let bouton = format!(r#"href="{page}""#);
    let motif = [("motif", "indesirable"), ("texte", "De la publicité")];

    // Le bouton est chez les autres membres, jamais chez qui gère l'agenda.
    for (qui, montre) in [
        (&mut g.alice, true),
        (&mut g.claire, true),
        (&mut g.bob, false),
    ] {
        let membres = qui
            .web
            .get(&format!("/settings/spaces/{espace}/members"))
            .await;
        assert_eq!(membres.body.contains(&bouton), montre, "{}", qui.nom);
    }
    // Ni le sien, ni celui d'un groupe où l'on n'est pas, ni un agenda privé.
    let perso = app.space_id(BOB, "perso").await;
    let prive = agenda(&app, BOB, perso, &lien(2), "Date").await;
    for (qui, id) in [
        (&mut g.bob, source),
        (&mut g.david, source),
        (&mut g.claire, prive),
    ] {
        let adresse = format!("/signaler/agenda/{id}");
        assert_eq!(qui.web.get(&adresse).await.status, StatusCode::NOT_FOUND);
        let r = qui.web.post(&adresse, &motif).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", qui.nom);
    }

    // Même si le lien a servi de nom, sans son https://, il n'est ni montré ni gardé.
    let vu = g.claire.web.get(&page).await.body;
    assert!(vu.contains("L'agenda «\u{a0}Agenda commun\u{a0}»"), "{vu}");
    sqlx::query("UPDATE calendar_sources SET name = substr(?, 9) WHERE id = ?")
        .bind(lien(1))
        .bind(source)
        .execute(&app.state.db)
        .await
        .unwrap();
    let r = g.claire.web.get(&page).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(
        r.body.contains("L'agenda «\u{a0}Agenda partagé\u{a0}»"),
        "{}",
        r.body
    );
    assert!(!r.body.contains(SECRET));
    let r = g.claire.web.post(&page, &motif).await;
    assert_eq!(r.location(), "/settings/signalements");
    let suivi = g.claire.web.follow(r).await.body;
    assert!(suivi.contains("Agenda partagé") && !suivi.contains(SECRET));
    let admin = "/settings/instance/signalements";
    let fiche = g.alice.web.get(admin).await.body;
    for vu in ["Agenda partagé", "Contenu indésirable", "De la publicité"] {
        assert!(fiche.contains(vu), "{vu}");
    }
    assert!(!fiche.contains(SECRET));
    let (id, libelle, passage, vise): (i64, String, Option<String>, i64) =
        sqlx::query_as("SELECT id, libelle, passage, vise_id FROM signalements")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let clair = dashu::notes::cle::cle().texte(-id, &libelle).unwrap();
    assert_eq!((clair.as_str(), passage), ("Agenda partagé", None));
    assert_eq!(vise, app.user_id(BOB).await);

    // Retirer le partage : l'agenda disparaît chez tous, l'agenda privé reste.
    let decision = [("action", "retirer"), ("raison", "Publicité")];
    let r = g.alice.web.post(&format!("{admin}/{id}"), &decision).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(etat(&app, source).await, None);
    assert!(etat(&app, prive).await.is_some());
    let suivi = g.claire.web.get("/settings/signalements").await.body;
    assert!(suivi.contains("une mesure a été prise"));
}

#[tokio::test]
async fn un_agenda_qui_a_repris_un_vieux_numero_n_est_pas_retire() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID])
        .await
        .avec_signalement();
    let (espace, mut g) = groupe(&app).await;
    app.share_space(ALICE, "ecole", CLAIRE).await;
    let source = partage(&app, &mut g.bob, espace).await;
    let motif = [("motif", "indesirable")];
    let r = g
        .claire
        .web
        .post(&format!("/signaler/agenda/{source}"), &motif)
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    // Créé après le signalement : ce n'est plus celui qui a été signalé.
    sqlx::query("UPDATE calendar_sources SET created_at = ? WHERE id = ?")
        .bind(time::now() + 60)
        .bind(source)
        .execute(&app.state.db)
        .await
        .unwrap();
    let id: i64 = sqlx::query_scalar("SELECT id FROM signalements")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let decision = [("action", "retirer"), ("raison", "Publicité")];
    let admin = format!("/settings/instance/signalements/{id}");
    let r = g.alice.web.post(&admin, &decision).await;
    let page = g.alice.web.follow(r).await.body;
    assert!(page.contains("rien à retirer"));
    assert!(etat(&app, source).await.is_some());
}

/// Sert ce texte à `/edt.ics`, après une attente.
async fn site(texte: String, attente: u64) -> String {
    let router = axum::Router::new().route(
        "/edt.ics",
        get(move || {
            let texte = texte.clone();
            async move {
                tokio::time::sleep(std::time::Duration::from_millis(attente)).await;
                texte
            }
        }),
    );
    let ecoute = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/edt.ics", ecoute.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(ecoute, router).await.unwrap() });
    url
}

fn calendrier(corps: &str) -> String {
    format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//essai//FR\r\n{corps}END:VCALENDAR\r\n")
}

fn heure() -> String {
    chrono::DateTime::from_timestamp(demain_midi(), 0)
        .unwrap()
        .format("%Y%m%dT%H%M%SZ")
        .to_string()
}

#[tokio::test]
async fn une_lecture_ne_range_rien_dans_l_agenda_suivant() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (_, mut g) = groupe(&app).await;
    let url = site(
        calendrier(&format!(
            "BEGIN:VEVENT\r\nUID:b\r\nDTSTART:{}\r\nSUMMARY:DATEDEBOB\r\nEND:VEVENT\r\n",
            heure()
        )),
        1500,
    )
    .await;
    let chez_bob = app.space_id(BOB, "perso").await;
    let chez_david = app.space_id(DAVID, "perso").await;
    let source = agenda(&app, BOB, chez_bob, &url, "AVANT").await;
    let jeton = g.bob.jeton.clone();
    let ((), neuf) = tokio::join!(
        async {
            g.bob.web.post("/calendar/refresh", &[]).await;
        },
        async {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            let adresse = format!("/api/v1/calendar/sources/{source}");
            let (status, _) = app.api(Method::DELETE, &adresse, None, Some(&jeton)).await;
            assert_eq!(status, StatusCode::NO_CONTENT);
            // Comme avant 0090 : le numéro ressert.
            sqlx::query("UPDATE calendar_numero SET dernier = ? - 1")
                .bind(source)
                .execute(&app.state.db)
                .await
                .unwrap();
            agenda(&app, DAVID, chez_david, &lien(7), "DATEDEDAVID").await
        }
    );
    let titres: Vec<String> =
        sqlx::query_scalar("SELECT title FROM calendar_events WHERE source_id = ?")
            .bind(neuf)
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(neuf, source, "l'essai demande un numéro repris");
    assert_eq!(titres, ["DATEDEDAVID"]);
}

#[tokio::test]
async fn un_agenda_partage_qui_grossit_garde_ses_anciennes_dates() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    let perso = app.space_id(BOB, "perso").await;
    let un = format!("BEGIN:VEVENT\r\nDTSTART:{}\r\nEND:VEVENT\r\n", heure());
    let url = site(calendrier(&un.repeat(5_001)), 0).await;
    let source = agenda(&app, BOB, perso, &url, "ANCIENNE").await;
    let etat = async || -> (i64, Option<String>) {
        sqlx::query_as(
            "SELECT (SELECT count(*) FROM calendar_events WHERE source_id = s.id), last_error
               FROM calendar_sources s WHERE id = ?",
        )
        .bind(source)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
    };
    partager(&mut g.bob.web, source, espace).await;
    g.alice.web.post("/calendar/refresh", &[]).await;
    let (dates, erreur) = etat().await;
    assert_eq!(dates, 1);
    assert!(erreur.unwrap().contains("trop de dates"));
    // Le même agenda, gardé pour soi : aucune limite.
    sqlx::query("UPDATE calendar_sources SET partagee = 0, space_id = ? WHERE id = ?")
        .bind(perso)
        .bind(source)
        .execute(&app.state.db)
        .await
        .unwrap();
    g.bob.web.post("/calendar/refresh", &[]).await;
    assert_eq!(etat().await, (5_001, None));
}

/// Une date demain à midi, servie en local.
pub(crate) async fn une_date() -> String {
    let date = format!(
        "BEGIN:VEVENT\r\nUID:a\r\nDTSTART:{}\r\nSUMMARY:Cours\r\nEND:VEVENT\r\n",
        heure()
    );
    site(calendrier(&date), 0).await
}

#[tokio::test]
async fn un_numero_d_agenda_ne_ressert_jamais() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (_, g) = groupe(&app).await;
    let (bob, perso) = (app.user_id(BOB).await, app.space_id(BOB, "perso").await);
    let url = une_date().await;
    let corps = serde_json::json!({
        "name": "Cours", "url": "https://campus.example.test/a.ics", "space": "perso"
    });
    let mut dernier = 0;
    for tour in 0..4 {
        // Par le site, puis par l'API.
        let id = if tour % 2 == 0 {
            let ajout = ajout::ajouter(&app.state, bob, perso, &url).await.unwrap();
            ajout.expect("agenda lu")
        } else {
            let (status, rendu) = app
                .api(
                    Method::POST,
                    "/api/v1/calendar/sources",
                    Some(corps.clone()),
                    Some(&g.bob.jeton),
                )
                .await;
            assert_eq!(status, StatusCode::CREATED, "{rendu}");
            rendu["id"].as_i64().unwrap()
        };
        assert!(id > dernier, "tour {tour} : {id} après {dernier}");
        dernier = id;
        let adresse = format!("/api/v1/calendar/sources/{id}");
        let (status, _) = app
            .api(Method::DELETE, &adresse, None, Some(&g.bob.jeton))
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    // La base le refuse aussi, d'où que vienne l'ajout.
    let repris = sqlx::query(
        "INSERT INTO calendar_sources (id, user_id, space_id, name, ical_url, created_at)
         VALUES (?, ?, ?, 'Repris', 'x', 0)",
    )
    .bind(dernier)
    .bind(bob)
    .bind(perso)
    .execute(&app.state.db)
    .await;
    assert!(repris.unwrap_err().to_string().contains("déjà donné"));
}

#[tokio::test]
async fn un_second_agenda_signale_a_son_propre_signalement() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID])
        .await
        .avec_signalement();
    let (espace, mut g) = groupe(&app).await;
    app.share_space(ALICE, "ecole", CLAIRE).await;
    let motif = [("motif", "indesirable")];
    let (bob, perso) = (app.user_id(BOB).await, app.space_id(BOB, "perso").await);
    let mut signales = Vec::new();
    for _ in 0..2 {
        let url = une_date().await;
        let ajout = ajout::ajouter(&app.state, bob, perso, &url).await.unwrap();
        let source = ajout.expect("agenda lu");
        partager(&mut g.bob.web, source, espace).await;
        let page = format!("/signaler/agenda/{source}");
        let r = g.claire.web.post(&page, &motif).await;
        assert_eq!(r.location(), "/settings/signalements");
        g.bob
            .web
            .post(&format!("/calendar/sources/{source}/retirer"), &[])
            .await;
        signales.push(source);
    }
    let gardes: Vec<i64> =
        sqlx::query_scalar("SELECT cible_id FROM signalements WHERE traite_at IS NULL ORDER BY id")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(gardes, signales);
}

/// Les tables autour des agendas, telles qu'avant 0090.
const AUTOUR: [&str; 9] = [
    "users",
    "spaces",
    "space_members",
    "calendar_sources",
    "calendar_events",
    "calendar_changes",
    "calendar_changes_vus",
    "moment_liens",
    "signalements",
];

/// Chaque ligne de `table`, en JSON, avec ces colonnes.
async fn lignes(conn: &mut sqlx::SqliteConnection, table: &str, colonnes: &str) -> Vec<String> {
    sqlx::query_scalar(&format!(
        "SELECT json_array({colonnes}) AS ligne FROM {table} ORDER BY ligne"
    ))
    .fetch_all(conn)
    .await
    .unwrap()
}

#[tokio::test]
async fn la_migration_0090_garde_chaque_ligne() {
    let path = std::env::temp_dir().join(format!("dashu-0090-{}.db", std::process::id()));
    let menage = || {
        for suffixe in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffixe}", path.display()));
        }
    };
    menage();
    let url = format!("sqlite://{}", path.display());
    let options = SqliteConnectOptions::from_str(&url)
        .unwrap()
        .create_if_missing(true)
        .foreign_keys(true);
    let mut conn = options.clone().connect().await.unwrap();
    let mut avant = sqlx::migrate!();
    let anciennes = avant.migrations.iter().filter(|m| m.version < 90);
    avant.migrations = Cow::Owned(anciennes.cloned().collect());
    avant.run(&mut conn).await.unwrap();
    // 1 et 4 privés, 2 et 3 partagés ; le 7 a été signalé puis effacé, et une
    // note garde le numéro 6 d'un autre, effacé aussi.
    sqlx::raw_sql(
        "INSERT INTO users (id, email, created_at) VALUES (1, 'a@example.test', 0), (2, 'b@example.test', 0);
         INSERT INTO spaces (id, user_id, slug, name, color, icon, position) VALUES
           (1, 1, 'perso', 'Perso', 'orange', 'home', 0), (2, 1, 'ecole', 'École', 'blue', 'school', 1), (3, 2, 'perso', 'Perso', 'orange', 'home', 0);
         INSERT INTO space_members (space_id, user_id, slug, position, joined_at) VALUES (2, 2, 'ecole', 5, 0);
         INSERT INTO calendar_sources (id, user_id, space_id, name, ical_url, last_fetched_at, last_error, created_at, partagee) VALUES
           (1, 1, 1, 'Privé', 'https://e.test/1', 5, NULL, 1, 0), (2, 1, 2, 'Commun', 'https://e.test/2', NULL, 'panne', 2, 1),
           (3, 2, 2, 'De B', 'https://e.test/3', 6, NULL, 3, 1), (4, 2, 3, 'Chez B', 'https://e.test/4', 7, NULL, 4, 0);
         INSERT INTO calendar_events (source_id, uid, title, location, starts_at, ends_at, all_day)
           SELECT s.id, 'u' || n.value, 'Cours ' || n.value, 'B1', n.value * 100, n.value * 100 + 50, n.value % 2
             FROM calendar_sources s, json_each('[1,2,3,4,5]') n;
         INSERT INTO calendar_changes (id, source_id, uid, etat, avant_title, avant_location, avant_starts_at, avant_ends_at, avant_all_day, title, lu_avant, lu_a) VALUES
           (1, 1, 'u1', 'change', 'Cours', '', 100, 150, 0, 'Cours 1', 1, 2), (2, 3, 'u2', 'annule', 'Cours', '', 200, 250, 0, NULL, 1, 2);
         INSERT INTO calendar_changes_vus (change_id, user_id) VALUES (1, 1), (2, 1), (2, 2);
         INSERT INTO tasks (id, user_id, space_id, title, created_at) VALUES (1, 1, 1, 'Lire', 0), (2, 2, 3, 'Rendre', 0);
         INSERT INTO moment_liens (user_id, task_id, uid, titre, debut, source_id) VALUES
           (1, 1, 'u1', 'Cours 1', 100, 1), (2, 2, 'u9', 'Cours 9', 900, 6);
         INSERT INTO signalements (created_at, auteur_id, cible_type, cible_id, space_id, vise_id, motif) VALUES
           (9, 1, 'agenda', 7, 2, 2, 'indesirable'), (9, 1, 'espace', 900, 2, 2, 'indesirable');",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    let mut attendu = Vec::new();
    for table in AUTOUR {
        let colonnes: String = sqlx::query_scalar(
            "SELECT group_concat('\"' || name || '\"') FROM pragma_table_info(?)",
        )
        .bind(table)
        .fetch_one(&mut conn)
        .await
        .unwrap();
        let toutes = lignes(&mut conn, table, &colonnes).await;
        assert!(!toutes.is_empty(), "{table}");
        attendu.push((table, colonnes, toutes));
    }
    conn.close().await.unwrap();

    dashu::db::connect(&url).await.unwrap().close().await;
    let mut conn = options.connect().await.unwrap();
    for (table, colonnes, toutes) in attendu {
        assert_eq!(lignes(&mut conn, table, &colonnes).await, toutes, "{table}");
    }
    let casses = sqlx::query("PRAGMA foreign_key_check")
        .fetch_all(&mut conn)
        .await
        .unwrap();
    assert!(casses.is_empty());
    let sain: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(sain, "ok");
    // Le prochain numéro passe après tous ceux dont il reste une trace.
    let dernier: i64 = sqlx::query_scalar("SELECT dernier FROM calendar_numero")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(dernier, 7);
    conn.close().await.unwrap();
    menage();
}

/// L'agenda d'Alice partagé avec le groupe, et celui que Bob y laisse en partant.
async fn laisse_par_bob(app: &TestApp, g: &mut Gens, espace: i64) -> (i64, i64) {
    app.share_space(ALICE, "ecole", CLAIRE).await;
    let perso = app.space_id(ALICE, "perso").await;
    let d_alice = agenda(app, ALICE, perso, &lien(5), "BOTANIQUE").await;
    partager(&mut g.alice.web, d_alice, espace).await;
    let laisse = partage(app, &mut g.bob, espace).await;
    let depart = format!("/settings/spaces/{espace}/leave");
    g.bob.web.post(&depart, &[]).await;
    assert_eq!(etat(app, laisse).await, Some((ALICE.into(), espace, true)));
    (d_alice, laisse)
}

async fn assert_efface(app: &TestApp, source: i64) {
    let reste: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM calendar_sources WHERE id = ?1)
              + (SELECT count(*) FROM calendar_events WHERE source_id = ?1)",
    )
    .bind(source)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(reste, 0);
}

async fn supprimer(g: &mut Gens, espace: i64, choix: &[(&str, &str)]) {
    let page = format!("/settings/spaces/{espace}/delete");
    let r = g.alice.web.post(&page, choix).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn l_agenda_laisse_s_efface_quand_l_espace_est_verse_ailleurs() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    let (d_alice, laisse) = laisse_par_bob(&app, &mut g, espace).await;
    // Le même lien, collé par Alice elle-même : le sien, à part.
    let url = une_date().await;
    app.set_link(laisse, &url).await;
    let (alice, perso) = (app.user_id(ALICE).await, app.space_id(ALICE, "perso").await);
    let ajout = ajout::ajouter(&app.state, alice, perso, &url)
        .await
        .unwrap();
    let colle = ajout.expect("un agenda à elle");

    let arrivee = app.space_id(ALICE, "entreprise").await;
    let vers = arrivee.to_string();
    supprimer(&mut g, espace, &[("content", "move"), ("target", &vers)]).await;
    assert_efface(&app, laisse).await;
    assert_ne_voit_rien(&app, &mut g.alice).await;
    assert_eq!(
        etat(&app, d_alice).await,
        Some((ALICE.into(), arrivee, false))
    );
    assert_eq!(etat(&app, colle).await, Some((ALICE.into(), perso, false)));
}

#[tokio::test]
async fn l_agenda_laisse_suit_l_espace_dans_la_corbeille() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    let (d_alice, laisse) = laisse_par_bob(&app, &mut g, espace).await;
    let tout = [("content", "delete")];
    let corbeille = format!("/settings/trash/espace/{espace}");

    let avant = voit(&app, &mut g.alice).await;
    assert!(!avant.is_empty());
    supprimer(&mut g, espace, &tout).await;
    assert_ne_voit_rien(&app, &mut g.alice).await;
    let restaurer = format!("{corbeille}/restore");
    g.alice.web.post(&restaurer, &[]).await;
    for source in [d_alice, laisse] {
        assert_eq!(etat(&app, source).await, Some((ALICE.into(), espace, true)));
    }
    assert_eq!(voit(&app, &mut g.alice).await, avant);

    // Restauré, il reste celui du groupe : il s'efface avec l'espace, à la main…
    supprimer(&mut g, espace, &tout).await;
    let r = g.alice.web.post(&format!("{corbeille}/erase"), &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_efface(&app, laisse).await;

    // … ou à la fin des 30 jours.
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, mut g) = groupe(&app).await;
    let (_, laisse) = laisse_par_bob(&app, &mut g, espace).await;
    supprimer(&mut g, espace, &tout).await;
    sqlx::query("UPDATE spaces SET deleted_at = 1 WHERE id = ?")
        .bind(espace)
        .execute(&app.state.db)
        .await
        .unwrap();
    dashu::trash::purge_at(&app.state, time::now())
        .await
        .unwrap();
    assert_efface(&app, laisse).await;
}

#[tokio::test]
async fn l_agenda_laisse_s_efface_quand_la_moderation_vide_l_espace() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID])
        .await
        .avec_signalement();
    let (_, mut g) = groupe(&app).await;
    // L'espace est à Bob, David y laisse son agenda, Claire signale ; Alice
    // administre Survol.
    for membre in [CLAIRE, DAVID] {
        app.share_space(BOB, "entreprise", membre).await;
    }
    let espace = app.space_id(BOB, "entreprise").await;
    let perso = app.space_id(DAVID, "perso").await;
    let laisse = agenda(&app, DAVID, perso, &lien(1), "ZOOLOGIE").await;
    partager(&mut g.david.web, laisse, espace).await;
    let depart = format!("/settings/spaces/{espace}/leave");
    g.david.web.post(&depart, &[]).await;
    assert_eq!(etat(&app, laisse).await, Some((BOB.into(), espace, true)));
    let perso = app.space_id(BOB, "perso").await;
    let de_bob = agenda(&app, BOB, perso, &lien(2), "BOTANIQUE").await;
    partager(&mut g.bob.web, de_bob, espace).await;

    let page = format!("/signaler/espace/{espace}");
    g.claire.web.post(&page, &[("motif", "haine")]).await;
    let id: i64 = sqlx::query_scalar("SELECT id FROM signalements")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let decision = [("action", "retirer"), ("raison", "Haine")];
    let admin = format!("/settings/instance/signalements/{id}");
    g.alice.web.post(&admin, &decision).await;
    let membres: i64 = sqlx::query_scalar("SELECT count(*) FROM space_members WHERE space_id = ?")
        .bind(espace)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(membres, 0);
    assert_efface(&app, laisse).await;
    assert_eq!(etat(&app, de_bob).await, Some((BOB.into(), espace, true)));
}

#[tokio::test]
async fn l_agenda_laisse_s_efface_avec_le_compte_du_proprietaire() {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (_, mut g) = groupe(&app).await;
    app.share_space(BOB, "entreprise", CLAIRE).await;
    let espace = app.space_id(BOB, "entreprise").await;
    let perso = app.space_id(CLAIRE, "perso").await;
    let laisse = agenda(&app, CLAIRE, perso, &lien(1), "ZOOLOGIE").await;
    partager(&mut g.claire.web, laisse, espace).await;
    let depart = format!("/settings/spaces/{espace}/leave");
    g.claire.web.post(&depart, &[]).await;
    assert_eq!(etat(&app, laisse).await, Some((BOB.into(), espace, true)));
    let r = g
        .bob
        .web
        .post("/settings/donnees/supprimer", &[("password", PASSWORD)])
        .await;
    assert_eq!(r.location(), "/login?compte=supprime");
    assert_efface(&app, laisse).await;
}
