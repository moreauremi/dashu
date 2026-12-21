//! Liste des notes : 50 par page, suite par curseur (défilement infini htmx,
//! « Voir plus » sans JavaScript), filtres et recherche sur toutes les notes.

use crate::common::{ALICE, BOB, TestApp, between, note_id};
use axum::http::StatusCode;

/// Les identifiants des notes d'une page, dans l'ordre où elle les montre.
fn ids(body: &str) -> Vec<i64> {
    body.split("class=\"note-row\" href=\"/notes/")
        .skip(1)
        .map(|s| s.split('"').next().unwrap().parse().unwrap())
        .collect()
}

/// L'adresse de « Voir plus », si la page en a un.
fn suite(body: &str) -> Option<String> {
    let apres = body.split("class=\"note-more\"").nth(1)?;
    between(apres, "href=\"", "\"").map(|h| h.replace("&#38;", "&"))
}

async fn creer(alice: &mut crate::common::Client, titre: &str, texte: &str) -> i64 {
    let id = note_id(&alice.post("/notes", &[]).await);
    alice
        .post(
            &format!("/notes/{id}"),
            &[("title", titre), ("body_md", texte)],
        )
        .await;
    id
}

/// Suit les pages comme le fait htmx (fragments) et rend tous les identifiants vus.
async fn tout_lire(alice: &mut crate::common::Client, premiere: &str) -> (Vec<i64>, usize) {
    let page = alice.get(premiere).await;
    assert_eq!(page.status, StatusCode::OK);
    let mut vus = ids(&page.body);
    let mut next = suite(&page.body);
    let mut pages = 1;
    while let Some(url) = next {
        let fragment = alice.get_fragment(&url).await;
        assert_eq!(fragment.status, StatusCode::OK);
        assert!(
            !fragment.body.contains("<html"),
            "un fragment, pas une page : {url} {}",
            &fragment.body[fragment.body.find("<main").unwrap_or(0)..]
                [..700.min(fragment.body.len())]
        );
        vus.extend(ids(&fragment.body));
        next = suite(&fragment.body);
        pages += 1;
    }
    (vus, pages)
}

#[tokio::test]
async fn la_liste_se_lit_par_pages_de_cinquante() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut notes = Vec::new();
    for i in 1..=120 {
        let texte = if [5, 70, 115].contains(&i) {
            "un zebre passe"
        } else {
            "texte"
        };
        notes.push(creer(&mut alice, &format!("Note {i:03}"), texte).await);
    }
    // Les plus récentes d'abord ; à secondes égales, l'identifiant le plus grand.
    let mut attendu = notes.clone();
    attendu.reverse();

    let premiere = alice.get("/notes").await;
    assert_eq!(
        ids(&premiere.body),
        attendu[..50],
        "50 premières, dans l'ordre"
    );
    // Un seul menu « … » pour toute la liste, un bouton par ligne.
    assert_eq!(premiere.body.matches("id=\"pm-actions-note\"").count(), 1);
    assert_eq!(premiere.body.matches("data-note=\"").count(), 50);
    assert!(premiere.body.contains("Voir plus"));

    // Trois pages (50, 50, 20), chaque note une fois, la dernière sans « Voir plus ».
    let (vus, pages) = tout_lire(&mut alice, "/notes").await;
    assert_eq!((vus, pages), (attendu.clone(), 3));

    // Sans JavaScript, la suite est une page entière qui reprend après la 50e.
    let lien = suite(&premiere.body).unwrap();
    let page2 = alice.get(&lien).await;
    assert!(page2.body.contains("<html"));
    assert_eq!(ids(&page2.body), attendu[50..100]);

    // La recherche porte sur toutes les notes, pas sur la page.
    let (zebre, pages) = tout_lire(&mut alice, "/notes?q=zebre").await;
    assert_eq!(pages, 1);
    assert_eq!(zebre.len(), 3);
    assert!(
        zebre
            .iter()
            .all(|id| [notes[4], notes[69], notes[114]].contains(id))
    );
    // Une recherche qui trouve tout se pagine aussi, sans doublon.
    let (toutes, pages) = tout_lire(&mut alice, "/notes?q=note").await;
    assert_eq!(pages, 3);
    let mut tries = toutes.clone();
    tries.sort_unstable();
    tries.dedup();
    assert_eq!(tries.len(), 120);

    // Le filtre par tag aussi : une note de la dernière page est trouvée.
    let ancienne = notes[0];
    alice
        .post(&format!("/notes/{ancienne}/tags"), &[("name", "rare")])
        .await;
    let (par_tag, pages) = tout_lire(&mut alice, "/notes?tag=rare").await;
    assert_eq!((par_tag, pages), (vec![ancienne], 1));

    // Un curseur qui n'en est pas un est refusé.
    let mauvais = alice.get("/notes?apres=abc").await;
    assert_eq!(mauvais.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn un_dossier_garde_son_groupe_sur_toutes_les_pages() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut notes = Vec::new();
    for i in 1..=70 {
        notes.push(creer(&mut alice, &format!("Note {i:03}"), "texte").await);
    }
    let espace = app.space_id(ALICE, "perso").await;
    alice
        .post(
            "/folders",
            &[("name", "Cours"), ("space_id", &espace.to_string())],
        )
        .await;
    let dossier: i64 = sqlx::query_scalar("SELECT id FROM folders WHERE name = 'Cours'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    // Les 60 plus anciennes vont dans « Cours » ; 10 restent sans dossier.
    for id in &notes[..60] {
        let ok = alice
            .post(
                &format!("/notes/{id}/folder"),
                &[("folder_id", &dossier.to_string())],
            )
            .await;
        assert_eq!(ok.status, StatusCode::OK);
    }

    // Sans dossier d'abord (10 notes), puis les 60 du dossier ; 2 pages.
    let page = alice.get("/notes").await;
    let vues = ids(&page.body);
    assert_eq!(vues.len(), 50);
    assert!(vues[..10].iter().all(|id| notes[60..].contains(id)));
    assert!(page.body.contains("note-group-title"));
    // Le total du dossier est celui de toute la liste, pas celui de la page.
    assert!(page.body.contains("<span class=\"chip-count\">60</span>"));
    let suite_url = suite(&page.body).unwrap();
    // htmx : la suite du groupe se glisse dans sa liste (hors bande), sans nouveau titre.
    let fragment = alice.get_fragment(&suite_url).await;
    assert!(fragment.body.contains("hx-swap-oob=\"beforeend:#g1\""));
    assert!(!fragment.body.contains("note-group-title"));
    assert_eq!(ids(&fragment.body).len(), 20);

    // Le dossier ouvert filtre sur toutes ses notes, sans plafond.
    let (dans, pages) = tout_lire(&mut alice, &format!("/notes?dossier={dossier}")).await;
    assert_eq!((dans.len(), pages), (60, 2));
    assert!(dans.iter().all(|id| notes[..60].contains(id)));
}

#[tokio::test]
async fn la_suite_ne_montre_que_les_notes_du_compte() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    for i in 1..=60 {
        creer(&mut alice, &format!("Secret {i:02}"), "texte").await;
    }
    let lien = suite(&alice.get("/notes").await.body).unwrap();
    let mut bob = app.logged_in(BOB).await;
    // Le curseur d'Alice ne mène nulle part chez Bob : sa liste est la sienne.
    let chez_bob = bob.get_fragment(&lien).await;
    assert_eq!(chez_bob.status, StatusCode::OK);
    assert!(ids(&chez_bob.body).is_empty());
    assert!(!chez_bob.body.contains("Secret"));
    assert!(!bob.get("/notes").await.body.contains("Voir plus"));
}
