//! Notes sur téléphone (étape 2 de la refonte iOS) : la liste par date et la
//! page Dossiers, la note en lecture puis en édition, la feuille « … » (mêmes
//! routes que le bureau) et l'export Word. Le HTML du bureau reste dans la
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

async fn vieillir(app: &TestApp, id: i64, jours: i64) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    sqlx::query("UPDATE notes SET updated_at = ? WHERE id = ?")
        .bind(now - jours * 86_400)
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
}

/// Les identifiants des lignes de la partie « téléphone » de la page.
fn lignes_ios(body: &str) -> Vec<i64> {
    let ios = body
        .split(r#"<div class="ios-notes">"#)
        .nth(1)
        .unwrap_or("");
    ios.split(r#"class="ios-row ios-note" href="/notes/"#)
        .skip(1)
        .map(|s| s.split('"').next().unwrap().parse().unwrap())
        .collect()
}

#[tokio::test]
async fn la_liste_du_telephone_est_rangee_par_date() {
    let app = TestApp::new().await;
    let epinglee = creer(&app, "Épinglée", "Texte un").await;
    let recente = creer(&app, "Récente", "Texte deux").await;
    let ancienne = creer(&app, "Ancienne", "Texte trois").await;
    vieillir(&app, ancienne, 30).await;
    let mut alice = app.logged_in(ALICE).await;
    alice.post(&format!("/notes/{epinglee}/pin"), &[]).await;

    let page = alice.get("/notes").await;
    assert_eq!(page.status, StatusCode::OK);
    let ios = page
        .body
        .split(r#"<div class="ios-notes">"#)
        .nth(1)
        .unwrap();
    let pos = |t: &str| ios.find(t).unwrap_or_else(|| panic!("{t} absent"));
    // Deux sections, dans l'ordre, et chaque note dans la sienne (les plus récentes d'abord).
    let (e, t) = (
        pos(r#"<h2 class="ios-label">Épinglées</h2>"#),
        pos(r#"<h2 class="ios-label">Toutes les notes</h2>"#),
    );
    assert!(e < t);
    assert_eq!(lignes_ios(&page.body), [epinglee, recente, ancienne]);
    assert!(pos(&format!("/notes/{epinglee}\"")) < t);
    assert!(pos(&format!("/notes/{recente}\"")) > t);
    assert!(pos(&format!("/notes/{ancienne}\"")) > pos(&format!("/notes/{recente}\"")));
    // Une ligne : titre, extrait, puis l'espace et la date ; ni <b> ni <strong> (des tests
    // de l'agenda comptent ces balises).
    assert!(ios.contains(r#"<span class="ios-n">Récente</span>"#));
    assert!(ios.contains(r#"<span class="ios-s">Texte deux</span>"#));
    assert!(ios.contains(r#"Perso · <span class="ios-d">à l&#39;instant</span>"#));
    // Le titre de la page et le nombre de notes, dans l'en-tête de verre.
    assert!(page.body.contains(r#"<div class="mnav-t" data-fixe>"#));
    assert!(page.body.contains("3 notes"));
    assert!(!ios.contains("<b>") && !ios.contains("<strong>"));
    // Le « + » et la feuille « Depuis un modèle » : mêmes routes que le bureau.
    assert!(
        page.body
            .contains(r#"<form class="ios-plus" method="post" action="/notes" data-note-rapide>"#)
    );
    assert!(page.body.contains(r#"data-sheet-open="sheet-modeles""#));
    let feuille = between(&page.body, r#"id="sheet-modeles""#, "</dialog>").unwrap();
    assert!(feuille.contains(r#"action="/notes/modeles/utiliser""#));
    assert!(feuille.contains(r#"href="/notes/modeles""#));
    // Le bureau garde sa liste (par dossier) et son menu.
    assert!(page.body.contains(r#"class="note-row" href="/notes/"#));
    assert!(page.body.contains(r#"id="pm-modeles""#));
    // Sans dossier, pas de ligne « Dossiers ».
    assert!(!ios.contains("Tous les dossiers"));
}

#[tokio::test]
async fn la_recherche_garde_une_liste_sans_sections() {
    let app = TestApp::new().await;
    let trouvee = creer(&app, "Trunk", "Un trunk transporte des VLAN").await;
    creer(&app, "Autre", "Rien à voir").await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/notes?q=trunk").await;
    assert_eq!(lignes_ios(&page.body), [trouvee]);
    let ios = page
        .body
        .split(r#"<div class="ios-notes">"#)
        .nth(1)
        .unwrap();
    assert!(!ios.contains(r#"class="ios-label""#));
    // Aucun résultat : le message habituel.
    let rien = alice.get("/notes?q=introuvable").await;
    assert!(rien.body.contains("Aucune note ne correspond"));
}

#[tokio::test]
async fn les_dossiers_se_listent_sur_leur_page() {
    let app = TestApp::new().await;
    let id = creer(&app, "Fiche", "Texte").await;
    let mut alice = app.logged_in(ALICE).await;
    let perso = app.space_id(ALICE, "perso").await;
    alice
        .post(
            "/folders",
            &[("name", "Réseaux"), ("space_id", &perso.to_string())],
        )
        .await;
    let dossier: i64 = sqlx::query_scalar("SELECT id FROM folders WHERE name = 'Réseaux'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    alice
        .post(
            &format!("/notes/{id}/folder"),
            &[("folder_id", &dossier.to_string())],
        )
        .await;

    // La ligne « Dossiers » de la liste pousse la page.
    let liste = alice.get("/notes").await;
    assert!(liste.body.contains(r#"href="/notes?dossiers=1""#));
    assert!(liste.body.contains("Tous les dossiers"));

    let page = alice.get("/notes?dossiers=1").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains(r#"<h1>Dossiers</h1>"#));
    let ios = page
        .body
        .split(r#"<div class="ios-notes">"#)
        .nth(1)
        .unwrap();
    assert!(ios.contains(&format!(r#"href="/notes?dossier={dossier}""#)));
    assert!(ios.contains(r#"<span class="ios-d">1</span>"#));
    // Pas de notes sur cette page, et un autre compte ne voit pas ce dossier.
    assert!(lignes_ios(&page.body).is_empty());
    let mut bob = app.logged_in(BOB).await;
    assert!(!bob.get("/notes?dossiers=1").await.body.contains("Réseaux"));

    // Le dossier ouvert : son nom dans l'en-tête de verre, son chemin en grand titre du bureau.
    let ouvert = alice.get(&format!("/notes?dossier={dossier}")).await;
    assert!(ouvert.body.contains(r#"<h1>Réseaux</h1>"#));
    assert!(ouvert.body.contains(r#"<h1>Perso / Réseaux</h1>"#));
    assert_eq!(lignes_ios(&ouvert.body), [id]);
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
    assert!(page.body.contains(r#"href="/notes" data-retour"#));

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
    assert!(suppression.contains(r#"name="next" value="/notes""#));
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
