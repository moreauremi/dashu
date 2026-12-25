//! Notes sur téléphone (étape 2 de la refonte iOS) : la note en lecture puis en
//! édition, la feuille « … » (mêmes routes que le bureau) et l'export Word. Le HTML du bureau reste dans la
//! page (le CSS choisit) : on vérifie les deux.

use crate::common::{ALICE, BOB, TestApp, between, note_id};
use crate::notes_telechargement::fake_worker;
use axum::http::StatusCode;
use dashu::tools::JobSpec;
use std::path::Path;

async fn creer(app: &TestApp, titre: &str, texte: &str) -> i64 {
    let mut alice = app.logged_in(ALICE).await;
    let id = note_id(&alice.post("/notes", &[]).await);
    alice
        .post(
            &format!("/notes/{id}"),
            &[("title", titre), ("body_md", texte)],
        )
        .await;
    id
}

#[tokio::test]
async fn la_note_s_ouvre_en_lecture_et_sa_feuille_reprend_les_routes_du_bureau() {
    let app = TestApp::new().await;
    let id = creer(&app, "Réseaux : VLAN", "Un trunk").await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get(&format!("/notes/{id}")).await;
    assert_eq!(page.status, StatusCode::OK);
    // Une note qui a du texte s'ouvre en lecture ; Modifier et « … » sont là.
    assert!(
        page.body
            .contains(r#"<div class="editor-page" data-mode="lecture">"#)
    );
    assert!(page.body.contains("data-edit-toggle>Modifier</button>"));
    assert!(page.body.contains(r#"data-sheet-open="sheet-note""#));
    // Le « < » est le lien de retour du bureau, avec le nom de la page.
    assert!(
        page.body
            .contains(r#"href="/e/perso/files?dossier=espace" data-retour"#)
    );

    let feuille = between(&page.body, r#"id="sheet-note""#, "</dialog>").unwrap();
    // Épingler : la route et la cible du bureau.
    assert!(feuille.contains(&format!(
        r##"hx-post="/notes/{id}/pin" hx-target="#pin-btn""##
    )));
    assert!(feuille.contains(">Épingler</span>"));
    // Déplacer : la fenêtre « Ranger ».
    assert!(feuille.contains(&format!(r#"hx-get="/destinations?note={id}""#)));
    assert!(feuille.contains(r#"popovertarget="picker""#));
    // Exporter en Word, puis Supprimer en dernier.
    assert!(feuille.contains(&format!(r#"href="/notes/{id}/download.docx""#)));
    assert!(feuille.find("Exporter en Word") < feuille.find(">Supprimer<"));
    assert!(feuille.contains(r#"data-sheet-open="sheet-supprimer""#));
    // La confirmation : le formulaire du bureau, sans confirmation du navigateur.
    let suppression = between(&page.body, r#"id="sheet-supprimer""#, "</dialog>").unwrap();
    assert!(suppression.contains(&format!(r#"action="/notes/{id}/delete""#)));
    assert!(suppression.contains(r#"name="next" value="/e/perso/files?dossier=espace""#));
    assert!(!suppression.contains("hx-confirm"));
    // La barre de mise en forme : les commandes de l'éditeur.
    let barre = between(&page.body, r#"class="fmt-bar""#, "</div>").unwrap();
    for cmd in ["h1", "strong", "em", "bullet", "ordered", "task", "code"] {
        assert!(barre.contains(&format!(r#"data-fmt="{cmd}""#)), "{cmd}");
    }
    // Le bureau garde ses icônes.
    assert!(page.body.contains(r#"id="pin-btn""#));
    assert!(
        page.body
            .contains(&format!(r#"action="/notes/{id}/delete" hx-confirm"#))
    );

    // Une note vide s'ouvre en édition (la création passe par « + »).
    let vide = note_id(&alice.post("/notes", &[]).await);
    let neuve = alice.get(&format!("/notes/{vide}")).await;
    assert!(
        neuve
            .body
            .contains(r#"<div class="editor-page" data-mode="edition">"#)
    );
}

/// Faux service : un Word.
fn fake_docx(spec: &JobSpec, dir: &Path) -> Result<(), String> {
    std::fs::write(dir.join(&spec.output), b"PK faux").map_err(|e| e.to_string())
}

#[tokio::test]
async fn la_note_s_exporte_en_word_avec_son_titre() {
    let app = TestApp::new().await;
    let id = creer(&app, "Réseaux : VLAN", "Un trunk transporte des VLAN.").await;
    let (worker, seen) = fake_worker(app.work_dir.clone(), fake_docx);
    let mut alice = app.logged_in(ALICE).await;
    let docx = alice.get(&format!("/notes/{id}/download.docx")).await;
    assert_eq!(docx.status, StatusCode::OK, "{}", docx.body);
    assert_eq!(docx.header("content-type"), dashu::notes::export::DOCX_MIME);
    assert!(docx.header("content-disposition").contains(".docx"));
    assert_eq!(docx.bytes, b"PK faux");
    let vus = seen.lock().unwrap().clone();
    assert_eq!(vus.len(), 1);
    assert!(
        vus[0]
            .1
            .contains("# Réseaux : VLAN\n\nUn trunk transporte des VLAN.\n"),
        "{}",
        vus[0].1
    );

    // Pas la note d'un autre compte (404 : on ne dit pas qu'elle existe), ni
    // sans être connecté (renvoi vers la connexion).
    let mut bob = app.logged_in(BOB).await;
    let refus = bob.get(&format!("/notes/{id}/download.docx")).await;
    assert_eq!(refus.status, StatusCode::NOT_FOUND);
    let anonyme = app
        .client()
        .get(&format!("/notes/{id}/download.docx"))
        .await;
    assert_eq!(anonyme.status, StatusCode::SEE_OTHER);
    assert_eq!(anonyme.location(), "/login");
    assert_eq!(seen.lock().unwrap().len(), 1, "aucune tâche pour un refus");
    worker.abort();
}

/// Alice écrit une note dans l'espace `slug`.
async fn creer_dans(app: &TestApp, slug: &str, titre: &str, texte: &str) -> i64 {
    let mut alice = app.logged_in(ALICE).await;
    let id = note_id(&alice.post(&format!("/e/{slug}/notes"), &[]).await);
    alice
        .post(
            &format!("/notes/{id}"),
            &[("title", titre), ("body_md", texte)],
        )
        .await;
    id
}

#[tokio::test]
async fn le_word_d_une_note_suit_les_espaces_et_nettoie_le_nom() {
    let app = TestApp::new().await;
    let (worker, seen) = fake_worker(app.work_dir.clone(), fake_docx);
    let partagee = creer_dans(&app, "ecole", "Cours", "Pour Bob").await;
    let privee = creer_dans(&app, "entreprise", "Dossier privé", "Rien pour Bob").await;
    // Un titre qui tente de casser l'en-tête et le Markdown : guillemet,
    // retours à la ligne, un second titre.
    let piege = creer_dans(&app, "ecole", "A\"; X-Evil: 1\r\n\n# Injecté\u{7}", "Texte").await;
    app.share_space(ALICE, "ecole", BOB).await;
    let mut bob = app.logged_in(BOB).await;

    // Le membre de l'espace partagé l'exporte ; l'autre espace, non.
    let ok = bob.get(&format!("/notes/{partagee}/download.docx")).await;
    assert_eq!(ok.status, StatusCode::OK, "{}", ok.body);
    let ferme = bob.get(&format!("/notes/{privee}/download.docx")).await;
    assert_eq!(ferme.status, StatusCode::NOT_FOUND);
    assert!(!ferme.body.contains("Rien pour Bob"));
    assert_eq!(seen.lock().unwrap().len(), 1, "aucune tâche pour un refus");

    // Le nom du fichier reste sur une ligne, sans guillemet nu ; le texte confié
    // à la conversion n'a qu'une ligne de titre.
    let mut alice = app.logged_in(ALICE).await;
    let r = alice.get(&format!("/notes/{piege}/download.docx")).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let disposition = r.header("content-disposition");
    assert!(
        disposition.starts_with("attachment; filename=\""),
        "{disposition}"
    );
    assert!(!disposition.contains(['\r', '\n']), "{disposition:?}");
    let fallback = between(disposition, "filename=\"", "\";").unwrap();
    assert!(
        !fallback.contains('"') && fallback.ends_with(".docx"),
        "{disposition}"
    );
    assert!(
        disposition.contains("filename*=UTF-8''A%22%3B%20X-Evil%3A%201#%20Inject%C3%A9.docx"),
        "{disposition}"
    );
    let source = seen.lock().unwrap().last().unwrap().1.clone();
    assert_eq!(source, "# A\"; X-Evil: 1# Injecté\n\nTexte\n");
    worker.abort();
}
