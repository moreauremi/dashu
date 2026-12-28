//! Un événement montré au groupe (SPEC, « Un événement pour le groupe ») : privé
//! tant que son auteur ne choisit pas, puis chez tous les membres, et chez eux
//! seulement, avec son nom ; lui seul le modifie.
//!
//! Alice possède l'espace, Bob (« Inès Robert ») crée l'événement, Claire
//! rejoint, David n'en est pas.

use axum::http::{Method, StatusCode};
use dashu::time;

use crate::agenda_groupe::{CLAIRE, Compte, DAVID, Gens, agenda, demain_midi, groupe, lien, voit};
use crate::common::{
    ALICE, BOB, PASSWORD, TestApp, TestResponse, decrypt, device, fake_service, subscription,
};
use crate::export::read_zip;
use crate::moment;

const TITRE: &str = "ZOOLOGIE";
const AUTRICE: &str = "Inès Robert";
/// Agenda (jour, semaine), Accueil du téléphone, widget, recherche, rail.
const PAGES: usize = 6;

async fn depart() -> (TestApp, i64, Gens) {
    let app = TestApp::with_emails(&[CLAIRE, DAVID]).await;
    let (espace, gens) = groupe(&app).await;
    sqlx::query("UPDATE users SET first_name = 'Inès', last_name = 'Robert' WHERE email = ?")
        .bind(BOB)
        .execute(&app.state.db)
        .await
        .unwrap();
    (app, espace, gens)
}

/// Le formulaire de l'Agenda, demain de midi à 13 h ; `visible` vide : pas envoyé.
async fn envoyer(
    qui: &mut Compte,
    adresse: &str,
    espace: i64,
    titre: &str,
    visible: &str,
) -> TestResponse {
    let jour = time::paris_date(demain_midi())
        .format("%Y-%m-%d")
        .to_string();
    let espace = espace.to_string();
    let mut champs = vec![
        ("title", titre),
        ("date", &jour),
        ("start", "12:00"),
        ("end", "13:00"),
        ("location", "Salle A03"),
        ("space_id", &espace),
    ];
    if !visible.is_empty() {
        champs.push(("visible", visible));
    }
    let r = qui.web.post(adresse, &champs).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    r
}

async fn creer(app: &TestApp, qui: &mut Compte, espace: i64, visible: &str) -> i64 {
    envoyer(qui, "/calendar/events", espace, TITRE, visible).await;
    sqlx::query_scalar("SELECT max(id) FROM events")
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// (espace, montré au groupe) ; `None` : effacé.
async fn etat(app: &TestApp, id: i64) -> Option<(i64, bool)> {
    sqlx::query_as("SELECT space_id, partage FROM events WHERE id = ?")
        .bind(id)
        .fetch_optional(&app.state.db)
        .await
        .unwrap()
}

async fn nombre(app: &TestApp, qui: &mut Compte) -> usize {
    voit(app, qui).await.len()
}

#[tokio::test]
async fn prive_par_defaut_puis_chez_tous_les_membres_et_eux_seuls() {
    let (app, espace, mut g) = depart().await;
    // Le choix n'est proposé qu'à qui a un espace partagé.
    let chez_bob = g.bob.web.get("/calendar/events/new").await.body;
    assert!(chez_bob.contains(r#"name="visible" value="moi" checked"#));
    assert_eq!(chez_bob.matches(" data-partage>").count(), 1);
    let chez_david = g.david.web.get("/calendar/events/new").await.body;
    assert!(!chez_david.contains(r#"name="visible""#));

    // Sans choix (une page ouverte avant la mise à jour), ou « Moi seul » : à lui seul.
    for visible in ["", "moi"] {
        let id = creer(&app, &mut g.bob, espace, visible).await;
        assert_eq!(etat(&app, id).await, Some((espace, false)));
        assert_eq!(nombre(&app, &mut g.alice).await, 0, "« {visible} »");
        sqlx::query("DELETE FROM events")
            .execute(&app.state.db)
            .await
            .unwrap();
    }

    let id = creer(&app, &mut g.bob, espace, "groupe").await;
    assert_eq!(etat(&app, id).await, Some((espace, true)));
    let vues = voit(&app, &mut g.alice).await;
    assert_eq!(vues.len(), PAGES, "{vues:?}");
    assert!(
        !vues.contains(&"api".to_string()),
        "l'app ne saurait pas le dire"
    );
    for page in &vues {
        let r = g.alice.web.get_fragment(page).await;
        assert!(r.body.contains(AUTRICE), "{page} ne dit pas qui l'a créé");
        assert!(!r.body.contains(BOB), "{page} donne l'adresse");
    }
    let mois = format!(
        "/calendar?view=month&date={}",
        time::paris_date(demain_midi()).format("%Y-%m-%d")
    );
    let mois = g.alice.web.get(&mois).await.body;
    assert!(mois.contains(TITRE) && mois.contains(AUTRICE));
    // Pour Bob, API comprise, et sans son propre nom.
    let vues = voit(&app, &mut g.bob).await;
    assert_eq!(vues.len(), PAGES + 1, "{vues:?}");
    let chez_lui = g.bob.web.get_fragment("/widgets/courses").await.body;
    assert!(!chez_lui.contains("par Inès"), "{chez_lui}");

    // Ni membre, ni pour longtemps : Claire, avant et après avoir rejoint.
    assert_eq!(nombre(&app, &mut g.claire).await, 0);
    app.share_space(ALICE, "ecole", CLAIRE).await;
    assert_eq!(nombre(&app, &mut g.claire).await, PAGES);
    assert_eq!(nombre(&app, &mut g.david).await, 0);

    // Un compte qui n'a rien d'autre n'a pas un agenda « vide ».
    let page = g.claire.web.get("/calendar?view=day").await.body;
    assert!(!page.contains(r#"<div class="empty-state">"#), "{page}");

    // L'API garde le choix en changeant autre chose, et ne montre rien aux autres.
    let adresse = format!("/api/v1/events/{id}");
    let corps = serde_json::json!({ "location": "Salle B12" });
    let (r, _) = app
        .api(Method::PATCH, &adresse, Some(corps), Some(&g.bob.jeton))
        .await;
    assert_eq!(r, StatusCode::OK);
    assert_eq!(etat(&app, id).await, Some((espace, true)));
    let (r, _) = app
        .api(Method::GET, &adresse, None, Some(&g.alice.jeton))
        .await;
    assert_eq!(r, StatusCode::NOT_FOUND);

    // De « Tout le groupe » à « Moi seul ».
    let adresse = format!("/calendar/events/{id}");
    let form = g.bob.web.get(&adresse).await.body;
    assert!(form.contains(r#"name="visible" value="groupe" checked"#));
    envoyer(&mut g.bob, &adresse, espace, TITRE, "moi").await;
    for qui in [&mut g.alice, &mut g.claire] {
        assert_eq!(nombre(&app, qui).await, 0, "{}", qui.nom);
    }
}

#[tokio::test]
async fn l_auteur_seul_le_modifie_et_le_proprietaire_du_groupe_le_supprime() {
    let (app, espace, mut g) = depart().await;
    app.share_space(ALICE, "ecole", CLAIRE).await;
    let id = creer(&app, &mut g.bob, espace, "groupe").await;
    let adresse = format!("/calendar/events/{id}");
    let effacer = format!("{adresse}/delete");
    let champs = [
        ("title", "Pris"),
        ("date", "2026-11-18"),
        ("all_day", "on"),
        ("space_id", &espace.to_string()),
    ];
    for qui in [&mut g.alice, &mut g.claire, &mut g.david] {
        assert_eq!(qui.web.get(&adresse).await.status, StatusCode::NOT_FOUND);
        let r = qui.web.post(&adresse, &champs).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", qui.nom);
        let (r, _) = app
            .api(
                Method::DELETE,
                &format!("/api/v1/events/{id}"),
                None,
                Some(&qui.jeton),
            )
            .await;
        assert_eq!(r, StatusCode::NOT_FOUND, "{}", qui.nom);
    }
    for qui in [&mut g.claire, &mut g.david] {
        let r = qui.web.post(&effacer, &[]).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", qui.nom);
    }
    // Sa page : qui l'a créé, et la suppression chez la propriétaire seulement.
    for (qui, supprime) in [(&mut g.alice, true), (&mut g.claire, false)] {
        let page = moment::page(&mut qui.web, espace, TITRE, demain_midi()).await;
        assert!(page.contains(&format!("Créé par {AUTRICE}")), "{page}");
        assert!(!page.contains(&format!("href=\"{adresse}\"")), "{page}");
        assert_eq!(page.contains(&effacer), supprime, "{}", qui.nom);
    }

    // Un événement privé reste hors de portée de la propriétaire.
    let prive = creer(&app, &mut g.bob, espace, "moi").await;
    let r = g
        .alice
        .web
        .post(&format!("/calendar/events/{prive}/delete"), &[])
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert!(etat(&app, prive).await.is_some());

    // Elle supprime l'autre : sa copie part de chez Google au nom de l'auteur.
    sqlx::query("UPDATE events SET google_event_id = 'gbob' WHERE id = ?")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let r = g.alice.web.post(&effacer, &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(etat(&app, id).await, None);
    let chez_google: Vec<(i64, String)> =
        sqlx::query_as("SELECT user_id, google_event_id FROM google_deletions")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(chez_google, [(app.user_id(BOB).await, "gbob".to_string())]);
}

#[tokio::test]
async fn il_disparait_pour_qui_part_et_quand_le_groupe_s_arrete() {
    let (app, espace, mut g) = depart().await;
    app.share_space(ALICE, "ecole", CLAIRE).await;
    let de_bob = creer(&app, &mut g.bob, espace, "groupe").await;
    let partir = format!("/settings/spaces/{espace}/leave");

    // Un membre part.
    assert_eq!(nombre(&app, &mut g.claire).await, PAGES);
    g.claire.web.post(&partir, &[]).await;
    assert_eq!(nombre(&app, &mut g.claire).await, 0);

    // Le groupe archivé, puis de retour.
    let archiver = |quoi: &str| format!("/settings/spaces/{espace}/{quoi}");
    g.alice.web.post(&archiver("archive"), &[]).await;
    assert_eq!(nombre(&app, &mut g.alice).await, 0);
    let page = format!(
        "/e/ecole/calendar?view=day&date={}",
        time::paris_date(demain_midi()).format("%Y-%m-%d")
    );
    assert!(!g.alice.web.get(&page).await.body.contains(TITRE));
    g.alice.web.post(&archiver("restore"), &[]).await;
    assert_eq!(nombre(&app, &mut g.alice).await, PAGES);

    // L'auteur part : l'événement rentre chez lui, privé. Alice reste seule : le
    // sien ne se montrera pas à qui rejoindra plus tard.
    let d_alice = creer(&app, &mut g.alice, espace, "groupe").await;
    g.bob.web.post(&partir, &[]).await;
    let perso_de_bob = app.space_id(BOB, "perso").await;
    assert_eq!(etat(&app, de_bob).await, Some((perso_de_bob, false)));
    assert_eq!(etat(&app, d_alice).await, Some((espace, false)));
    app.share_space(ALICE, "ecole", CLAIRE).await;
    assert_eq!(nombre(&app, &mut g.claire).await, 0);

    // Le groupe versé dans un autre espace partagé : rien n'y arrive montré.
    let adresse = format!("/calendar/events/{d_alice}");
    envoyer(&mut g.alice, &adresse, espace, TITRE, "groupe").await;
    assert_eq!(nombre(&app, &mut g.claire).await, PAGES);
    app.share_space(ALICE, "entreprise", DAVID).await;
    let arrivee = app.space_id(ALICE, "entreprise").await;
    let r = g
        .alice
        .web
        .post(
            &format!("/settings/spaces/{espace}/delete"),
            &[("content", "move"), ("target", &arrivee.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(etat(&app, d_alice).await, Some((arrivee, false)));
    for qui in [&mut g.claire, &mut g.david] {
        assert_eq!(nombre(&app, qui).await, 0, "{}", qui.nom);
    }
}

#[tokio::test]
async fn les_comptes_supprimes_et_la_corbeille() {
    // L'auteur supprime son compte : son événement part avec lui.
    let (app, espace, mut g) = depart().await;
    app.share_space(ALICE, "ecole", CLAIRE).await;
    let id = creer(&app, &mut g.bob, espace, "groupe").await;
    let de_claire = creer(&app, &mut g.claire, espace, "groupe").await;
    // Dans un groupe de Bob, qui s'arrête avec son compte.
    app.share_space(BOB, "entreprise", CLAIRE).await;
    let chez_bob = app.space_id(BOB, "entreprise").await;
    let orphelin = creer(&app, &mut g.claire, chez_bob, "groupe").await;
    assert_eq!(etat(&app, orphelin).await, Some((chez_bob, true)));
    // L'export d'Alice ne prend pas l'événement des autres.
    let zip = g.alice.web.get("/settings/donnees/export.zip").await;
    if let Some(entrees) = read_zip(&zip.bytes) {
        let ics = String::from_utf8_lossy(&entrees["agenda.ics"]);
        assert!(!ics.contains(TITRE), "{ics}");
    }
    let r = g
        .bob
        .web
        .post("/settings/donnees/supprimer", &[("password", PASSWORD)])
        .await;
    assert_eq!(r.location(), "/login?compte=supprime");
    assert_eq!(etat(&app, id).await, None);
    assert_eq!(etat(&app, de_claire).await, Some((espace, true)));
    let chez_claire = app.space_id(CLAIRE, "perso").await;
    assert_eq!(etat(&app, orphelin).await, Some((chez_claire, false)));

    // L'espace supprimé puis restauré : Claire a repris le sien, privé.
    let supprimer = format!("/settings/spaces/{espace}/delete");
    g.alice.web.post(&supprimer, &[("content", "delete")]).await;
    assert_eq!(etat(&app, de_claire).await, Some((chez_claire, false)));
    g.alice
        .web
        .post(&format!("/settings/trash/espace/{espace}/restore"), &[])
        .await;
    assert_eq!(nombre(&app, &mut g.alice).await, 0);
}

#[tokio::test]
async fn changer_d_espace_le_rend_prive_et_le_dit() {
    let (app, espace, mut g) = depart().await;
    app.share_space(BOB, "entreprise", CLAIRE).await;
    let (perso, autre) = (
        app.space_id(BOB, "perso").await,
        app.space_id(BOB, "entreprise").await,
    );
    for arrivee in [perso, autre] {
        let id = creer(&app, &mut g.bob, espace, "groupe").await;
        let adresse = format!("/calendar/events/{id}");
        let r = envoyer(&mut g.bob, &adresse, arrivee, TITRE, "groupe").await;
        assert_eq!(etat(&app, id).await, Some((arrivee, false)));
        let page = g.bob.web.get(r.location()).await.body;
        assert!(page.contains("est plus visible que par toi"), "{page}");
        for qui in [&mut g.alice, &mut g.claire] {
            assert_eq!(nombre(&app, qui).await, 0, "{}", qui.nom);
        }
        // Dans un espace à soi seul, le choix ne fait rien ; dans l'autre groupe, il
        // se refait, et ne dit plus rien.
        let r = envoyer(&mut g.bob, &adresse, arrivee, TITRE, "groupe").await;
        assert_eq!(etat(&app, id).await, Some((arrivee, arrivee == autre)));
        let page = g.bob.web.get(r.location()).await.body;
        assert!(!page.contains("est plus visible que par toi"));
    }
    assert_eq!(nombre(&app, &mut g.claire).await, PAGES);
}

/// La note qu'un membre prend sur l'événement est chez lui, et le suit tant qu'il
/// le voit ; redevenu privé, le nouveau titre n'arrive plus chez lui.
#[tokio::test]
async fn la_note_d_un_membre_suit_l_evenement_tant_qu_il_le_voit() {
    let (app, espace, mut g) = depart().await;
    let id = creer(&app, &mut g.bob, espace, "groupe").await;
    let adresse = format!("/calendar/events/{id}");
    let note = moment::prendre(&mut g.alice.web, espace, TITRE, demain_midi()).await;
    let lu = || async {
        sqlx::query_as::<_, (i64, String)>(
            "SELECT n.space_id, l.titre FROM moment_liens l JOIN notes n ON n.id = l.note_id WHERE n.id = ?",
        )
        .bind(note)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
    };
    let chez_alice = app.space_id(ALICE, "perso").await;
    assert_eq!(lu().await, (chez_alice, TITRE.into()));
    envoyer(&mut g.bob, &adresse, espace, "Zoologie, suite", "groupe").await;
    assert_eq!(lu().await.1, "Zoologie, suite");
    let page = moment::page(&mut g.alice.web, espace, "Zoologie, suite", demain_midi()).await;
    assert!(moment::ouvre(&page, note));

    envoyer(&mut g.bob, &adresse, espace, "Très privé", "moi").await;
    assert_eq!(lu().await.1, "Zoologie, suite");
    // Montré ailleurs, ou à un groupe qu'Alice n'a plus : pas davantage.
    envoyer(&mut g.bob, &adresse, espace, "Encore", "groupe").await;
    assert_eq!(lu().await.1, "Encore");
    app.share_space(BOB, "entreprise", DAVID).await;
    let autre = app.space_id(BOB, "entreprise").await;
    envoyer(&mut g.bob, &adresse, autre, "Ailleurs", "groupe").await;
    envoyer(&mut g.bob, &adresse, autre, "Ailleurs bis", "groupe").await;
    assert_eq!(etat(&app, id).await, Some((autre, true)));
    assert_eq!(lu().await.1, "Encore");
}

/// Toute la journée, et l'heure de Paris un jour où elle change : la même chose
/// chez l'auteur et chez un membre.
#[tokio::test]
async fn journee_entiere_et_changement_d_heure() {
    let (_app, espace, mut g) = depart().await;
    let espace = espace.to_string();
    let commun = [
        ("location", ""),
        ("space_id", espace.as_str()),
        ("visible", "groupe"),
        ("date", "2027-03-28"),
    ];
    for propre in [
        &[("title", "Sortie"), ("all_day", "on")][..],
        &[("title", "Repas"), ("start", "12:00"), ("end", "13:30")][..],
    ] {
        let champs: Vec<_> = commun.iter().chain(propre).copied().collect();
        let r = g.bob.web.post("/calendar/events", &champs).await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    }
    for (qui, suite) in [(&mut g.bob, ""), (&mut g.alice, " · par Inès Robert")] {
        let page = |jour: &str| format!("/e/perso/calendar?view=day&date={jour}");
        let jour = qui.web.get(&page("2027-03-28")).await.body;
        assert!(jour.contains(&format!("Sortie{suite}</a>")), "{jour}");
        assert!(jour.contains("12:00 – 13:30"), "{jour}");
        for a_cote in ["2027-03-27", "2027-03-29"] {
            let page = qui.web.get(&page(a_cote)).await.body;
            assert!(!page.contains("Sortie") && !page.contains("Repas"));
        }
    }
}

#[tokio::test]
async fn chacun_est_rappele_selon_ses_reglages() {
    let (app, espace, mut g) = depart().await;
    app.share_space(ALICE, "ecole", CLAIRE).await;
    creer(&app, &mut g.bob, espace, "groupe").await;
    let (origine, recus) = fake_service(&app).await;
    let mut telephone = device();
    for (qui, avant) in [(ALICE, 15), (BOB, 15), (CLAIRE, 0), (DAVID, 15)] {
        let appareil = device();
        let mut client = app.logged_in(qui).await;
        let abonnement = subscription(
            &format!("{origine}/{qui}"),
            if qui == ALICE { &telephone } else { &appareil },
        );
        client
            .post_json("/settings/notifications/abonnement", &abonnement)
            .await;
        sqlx::query("UPDATE users SET remind_events = ? WHERE email = ?")
            .bind(avant)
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
    let recus = recus.lock().unwrap();
    let mut a_qui: Vec<&str> = recus.iter().map(|r| r.0.as_str()).collect();
    a_qui.sort();
    // Claire a coupé ses rappels ; David n'est pas du groupe.
    assert_eq!(a_qui, [format!("/{ALICE}"), format!("/{BOB}")]);
    let chez_alice = recus.iter().find(|r| r.0.contains(ALICE)).unwrap();
    let message = decrypt(&mut telephone, &chez_alice.2);
    assert_eq!(message["title"], TITRE);
    assert!(message["body"].as_str().unwrap().contains(AUTRICE));
}

const ADMIN: &str = "/settings/instance/signalements";

#[tokio::test]
async fn il_se_signale_et_l_administration_le_rend_prive() {
    let (app, espace, mut g) = depart().await;
    let app = app.avec_signalement();
    app.share_space(ALICE, "ecole", CLAIRE).await;
    for qui in [&mut g.alice, &mut g.bob, &mut g.claire, &mut g.david] {
        qui.web.suivre(&app);
    }
    let motif = [("motif", "indesirable")];
    let retirer = [("action", "retirer"), ("raison", "Publicité")];

    let prive = creer(&app, &mut g.bob, espace, "moi").await;
    let premier = creer(&app, &mut g.bob, espace, "groupe").await;
    let signaler = format!("/signaler/evenement/{premier}");
    // Le bouton est chez les autres membres, jamais chez l'auteur.
    for (qui, montre) in [
        (&mut g.alice, true),
        (&mut g.claire, true),
        (&mut g.bob, false),
    ] {
        let page = ouvrir(qui, espace, Some(premier)).await;
        assert_eq!(page.contains(&signaler), montre, "{}", qui.nom);
    }
    // Ni le sien, ni celui d'un groupe où l'on n'est pas, ni un événement privé.
    for (qui, id) in [
        (&mut g.bob, premier),
        (&mut g.david, premier),
        (&mut g.claire, prive),
    ] {
        let adresse = format!("/signaler/evenement/{id}");
        assert_eq!(qui.web.get(&adresse).await.status, StatusCode::NOT_FOUND);
        let r = qui.web.post(&adresse, &motif).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", qui.nom);
    }
    let page = g.claire.web.get(&signaler).await.body;
    assert!(
        page.contains("L'événement «\u{a0}ZOOLOGIE\u{a0}»"),
        "{page}"
    );
    let r = g.claire.web.post(&signaler, &motif).await;
    assert_eq!(r.location(), "/settings/signalements");

    // Effacé, puis un autre qui reprend son numéro : ce n'est pas le même.
    let r = g
        .bob
        .web
        .post(&format!("/calendar/events/{premier}/delete"), &[])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let second = creer(&app, &mut g.bob, espace, "groupe").await;
    assert_eq!(second, premier, "le numéro resert");
    g.claire.web.post(&signaler, &motif).await;
    let signales: Vec<(i64, i64, i64)> =
        sqlx::query_as("SELECT id, cible_id, vise_id FROM signalements ORDER BY id")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    let bob = app.user_id(BOB).await;
    let (vieux, neuf) = (signales[0].0, signales[1].0);
    assert_eq!(signales, [(vieux, -vieux, bob), (neuf, second, bob)]);

    let fiches = g.alice.web.get(ADMIN).await.body;
    assert!(
        fiches.contains("Événement «\u{a0}ZOOLOGIE\u{a0}»"),
        "{fiches}"
    );
    let r = g
        .alice
        .web
        .post(&format!("{ADMIN}/{vieux}"), &retirer)
        .await;
    let page = g.alice.web.follow(r).await.body;
    assert!(page.contains("rien à retirer"));
    assert_eq!(etat(&app, second).await, Some((espace, true)));

    // Le compte suspendu : son événement reste, comme ses notes et son agenda partagé.
    let suspendre = async |quand: Option<i64>| {
        sqlx::query("UPDATE users SET suspended_at = ? WHERE id = ?")
            .bind(quand)
            .bind(bob)
            .execute(&app.state.db)
            .await
            .unwrap();
    };
    suspendre(Some(1)).await;
    assert_eq!(nombre(&app, &mut g.claire).await, PAGES);
    suspendre(None).await;

    // Retirer : il reste à son auteur, qui est seul à le voir.
    let r = g.alice.web.post(&format!("{ADMIN}/{neuf}"), &retirer).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(etat(&app, second).await, Some((espace, false)));
    for qui in [&mut g.alice, &mut g.claire] {
        assert_eq!(nombre(&app, qui).await, 0, "{}", qui.nom);
    }
    let suivi = g.bob.web.get("/settings/signalements").await.body;
    assert!(suivi.contains("Partage retiré") && suivi.contains("Publicité"));
}

/// La page du moment, demain à midi ; `evenement` : celui que nomme l'adresse.
async fn ouvrir(qui: &mut Compte, espace: i64, evenement: Option<i64>) -> String {
    let nomme = evenement.map_or_else(String::new, |id| format!("&evenement={id}"));
    let adresse = moment::q("", espace, TITRE, demain_midi()) + &nomme;
    let r = qui.web.get(&adresse).await;
    assert_eq!(r.status, StatusCode::OK);
    r.body
}

#[tokio::test]
async fn un_cours_de_meme_titre_a_la_meme_heure_ne_le_cache_pas() {
    let (app, espace, mut g) = depart().await;
    agenda(&app, ALICE, espace, &lien(1), TITRE).await;
    let id = creer(&app, &mut g.bob, espace, "groupe").await;
    let jour = time::paris_date(demain_midi()).format("%Y-%m-%d");
    let jour = format!("/e/ecole/calendar?view=day&date={jour}");
    let jour = g.alice.web.get(&jour).await.body;
    assert!(jour.matches("/moment?").count() >= 2, "{jour}");
    assert!(jour.contains(&format!("evenement={id}\"")), "{jour}");

    let effacer = format!("/calendar/events/{id}/delete");
    let page = ouvrir(&mut g.alice, espace, Some(id)).await;
    assert!(page.contains("Créé par Inès Robert"), "{page}");
    assert!(page.contains(&effacer), "{page}");
    // Le formulaire de la note garde lequel c'est.
    assert!(page.contains(&format!(r#"name="evenement" value="{id}""#)));
    let cours = ouvrir(&mut g.alice, espace, None).await;
    assert!(!cours.contains("Créé par") && !cours.contains(&effacer));

    // Redevenu privé, son numéro dans l'adresse ne dit plus rien.
    let adresse = format!("/calendar/events/{id}");
    envoyer(&mut g.bob, &adresse, espace, TITRE, "moi").await;
    let page = ouvrir(&mut g.alice, espace, Some(id)).await;
    assert!(!page.contains("Créé par") && !page.contains(&effacer));
}

#[tokio::test]
async fn en_lecture_seule_on_reprend_et_on_supprime_le_sien() {
    let (app, espace, mut g) = depart().await;
    let app = app.avec_paiement().await;
    for qui in [&mut g.alice, &mut g.bob] {
        qui.web.suivre(&app);
    }
    let id = creer(&app, &mut g.bob, espace, "groupe").await;
    let adresse = format!("/calendar/events/{id}");
    let (prive, effacer) = (format!("{adresse}/prive"), format!("{adresse}/delete"));
    let bouton = "Ne plus le montrer au groupe";
    assert!(!g.bob.web.get(&adresse).await.body.contains(bouton));
    sqlx::query("UPDATE users SET essai_jusqu_au = 1")
        .execute(&app.state.db)
        .await
        .unwrap();

    // La propriétaire du groupe, en lecture seule elle aussi, ne touche pas à celui de Bob.
    let page = ouvrir(&mut g.alice, espace, Some(id)).await;
    assert!(page.contains("Créé par") && !page.contains(&effacer));
    for geste in [&prive, &effacer] {
        let r = g.alice.web.post(geste, &[]).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{geste}");
    }
    assert_eq!(etat(&app, id).await, Some((espace, true)));

    // Bob : enregistrer est refusé, reprendre et supprimer restent possibles.
    let page = g.bob.web.get(&adresse).await.body;
    assert!(page.contains(bouton) && page.contains(&prive));
    let champs = [("title", "Autre"), ("visible", "moi")];
    let r = g.bob.web.post(&adresse, &champs).await;
    assert_ne!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(etat(&app, id).await, Some((espace, true)));
    let r = g.bob.web.post(&prive, &[]).await;
    assert_eq!(r.location(), adresse);
    assert_eq!(etat(&app, id).await, Some((espace, false)));
    assert_eq!(nombre(&app, &mut g.alice).await, 0);
    let r = g.bob.web.post(&effacer, &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(etat(&app, id).await, None);
}
