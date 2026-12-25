//! La liste de l'onglet Fichiers (SPEC, « Page Fichiers ») : tout ce que
//! l'endroit contient, notes et fichiers mêlés, page par page ; et jamais ce
//! que le compte ne peut pas lire.

use crate::common::{ALICE, BOB, Client, TestApp, between, note_id};
use axum::http::StatusCode;

async fn note(client: &mut Client, slug: &str, titre: &str, texte: &str) -> i64 {
    let created = client
        .with_header("x-espace", slug)
        .post("/notes", &[])
        .await;
    let id = note_id(&created);
    client
        .post(
            &format!("/notes/{id}"),
            &[("title", titre), ("body_md", texte)],
        )
        .await;
    id
}

async fn dossier(app: &TestApp, client: &mut Client, nom: &str, place: (&str, i64)) -> i64 {
    client
        .post(
            "/folders",
            &[("name", nom), (place.0, &place.1.to_string())],
        )
        .await;
    sqlx::query_scalar("SELECT id FROM folders WHERE name = ?")
        .bind(nom)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn sql(app: &TestApp, requete: &str) {
    sqlx::query(requete).execute(&app.state.db).await.unwrap();
}

/// `n` fichiers rangés dans l'espace, du plus récent au plus ancien, un par heure.
async fn fichiers(app: &TestApp, user: i64, space: i64, n: i64) {
    sqlx::query(
        "WITH RECURSIVE i(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM i WHERE n < ?3)
         INSERT INTO files (user_id, space_id, name, mime, size, sha256, storage_key, created_at, updated_at)
         SELECT ?1, ?2, printf('cours-%04d.pdf', n), 'application/pdf', 10, '',
                printf('cle-%d-%04d', ?2, n), unixepoch() - n * 3600, unixepoch() - n * 3600 FROM i",
    )
    .bind(user)
    .bind(space)
    .bind(n)
    .execute(&app.state.db)
    .await
    .unwrap();
}

/// Les lignes de la page, dans l'ordre : `/notes/3`, `/files/7`…
fn lignes(page: &str) -> Vec<String> {
    page.split("<li class=\"file-row")
        .skip(1)
        .map(|li| between(li, "href=\"", "\"").unwrap().to_string())
        .collect()
}

/// L'adresse de « Voir la suite ».
fn suite(page: &str) -> Option<String> {
    let lien = between(page, "<div class=\"note-more\">", "</div>")?;
    Some(
        between(lien, "href=\"", "\"")?
            .replace("&#38;", "&")
            .replace("&amp;", "&"),
    )
}

/// Toutes les lignes, en suivant les suites comme le fait htmx.
async fn tout_lire(client: &mut Client, path: &str) -> (Vec<String>, usize) {
    let mut page = client.get(path).await;
    let (mut vues, mut pages) = (Vec::new(), 0);
    loop {
        assert_eq!(page.status, StatusCode::OK, "{}", page.body);
        vues.extend(lignes(&page.body));
        pages += 1;
        let Some(lien) = suite(&page.body) else {
            return (vues, pages);
        };
        page = client.get_fragment(&lien).await;
        assert!(!page.body.contains("<html"), "un fragment");
    }
}

#[tokio::test]
async fn un_endroit_montre_tout_ce_qu_il_contient_par_date() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let reseaux = dossier(&app, &mut alice, "Réseaux", ("space_id", ecole)).await;
    let tp = dossier(&app, &mut alice, "TP", ("parent_id", reseaux)).await;
    let vlan = note(&mut alice, "ecole", "TP VLAN", "Créer deux réseaux.").await;
    let vrac = note(&mut alice, "ecole", "Vrac", "").await;
    let perso = note(&mut alice, "perso", "Courses", "du pain").await;
    alice
        .upload_in_folder("ospf.pdf", b"%PDF ospf", reseaux)
        .await;
    sql(
        &app,
        &format!("UPDATE notes SET folder_id = {tp}, updated_at = 3000 WHERE id = {vlan}"),
    )
    .await;
    sql(
        &app,
        &format!("UPDATE notes SET updated_at = 1000 WHERE id = {vrac}"),
    )
    .await;
    sql(
        &app,
        &format!("UPDATE notes SET updated_at = 4000 WHERE id = {perso}"),
    )
    .await;
    sql(&app, "UPDATE files SET updated_at = 2000").await;
    let (vlan, vrac, perso) = (
        format!("/notes/{vlan}"),
        format!("/notes/{vrac}"),
        format!("/notes/{perso}"),
    );

    // L'espace : ses sous-dossiers compris, notes et fichiers mêlés.
    let page = alice.get("/e/ecole/files").await.body;
    let vues = lignes(&page);
    assert_eq!(vues.len(), 3);
    assert_eq!((&vues[0], &vues[2]), (&vlan, &vrac));
    assert!(vues[1].starts_with("/files/"));
    // Chaque ligne dit où elle est, quand la page ne le dit pas ; et son type en clair.
    let ligne = between(&page, &format!("href=\"{vlan}\""), "</li>").unwrap();
    assert!(ligne.contains("Réseaux / TP"), "{ligne}");
    assert!(ligne.contains("Créer deux réseaux."), "l'extrait");
    assert!(ligne.contains("Note · "));
    let ligne = between(&page, &format!("href=\"{vrac}\""), "</li>").unwrap();
    assert!(!ligne.contains("file-place") && !ligne.contains("space-of"));
    // Quelques éléments : ni filtres ni périodes.
    assert!(!page.contains("aria-label=\"Filtrer\"") && !page.contains("id=\"t-"));

    // Un dossier : lui et ses sous-dossiers, le chemin part de lui.
    let page = alice
        .get(&format!("/e/ecole/files?dossier={reseaux}"))
        .await
        .body;
    assert_eq!(lignes(&page).len(), 2);
    let ligne = between(&page, &format!("href=\"{vlan}\""), "</li>").unwrap();
    assert!(ligne.contains("</svg>TP</span>"), "{ligne}");

    // La racine : tous les espaces, chacun nommé ; Perso n'a pas de tuile.
    let page = alice.get("/e/perso/files").await.body;
    assert_eq!(lignes(&page).len(), 4);
    assert_eq!(lignes(&page)[0], perso);
    let ligne = between(&page, &format!("href=\"{vlan}\""), "</li>").unwrap();
    assert!(ligne.contains("</span>École / Réseaux / TP</span>"));
    assert!(!page.contains("href=\"/e/perso/files?dossier=espace\""));

    // Un espace archivé n'est plus à la racine, ni dans la recherche.
    let archive = format!("/settings/spaces/{ecole}/archive");
    alice.post(&archive, &[]).await;
    let page = alice.get("/e/perso/files").await.body;
    assert_eq!(lignes(&page), [perso.as_str()]);
    let page = alice.get("/e/perso/files?dossier=racine&q=vlan").await.body;
    assert!(page.contains("Rien ne correspond à «") && !page.contains(&vlan));
}

#[tokio::test]
async fn la_suite_arrive_page_par_page() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (id, ecole) = (app.user_id(ALICE).await, app.space_id(ALICE, "ecole").await);
    fichiers(&app, id, ecole, 120).await;
    let epinglee = note(&mut alice, "ecole", "À lire", "").await;
    sql(
        &app,
        &format!("UPDATE notes SET pinned = 1, updated_at = 5 WHERE id = {epinglee}"),
    )
    .await;
    alice.post("/space", &[("slug", "ecole")]).await;

    let page = alice.get("/files").await.body;
    assert_eq!(lignes(&page).len(), 30);
    // L'épinglée d'abord, malgré sa date ; puis les périodes.
    assert_eq!(lignes(&page)[0], format!("/notes/{epinglee}"));
    assert!(page.contains("id=\"t-epingles\">Épinglés</h2>"));
    assert!(page.contains("Voir la suite (encore 91)"));
    // La suite complète la section déjà affichée, au lieu d'en ouvrir une autre.
    let lien = suite(&page).unwrap();
    let fragment = alice.get_fragment(&lien).await.body;
    assert_eq!(lignes(&fragment).len(), 50);
    assert!(fragment.contains("hx-swap-oob=\"beforeend:#l-"));

    // 30, 50 puis 41 : chacun une fois, dans les deux tris.
    let (vues, pages) = tout_lire(&mut alice, "/files?tri=nom").await;
    assert_eq!(pages, 3);
    let mut uniques = vues.clone();
    uniques.sort();
    uniques.dedup();
    assert_eq!((vues.len(), uniques.len()), (121, 121));
    // Le tri choisi est gardé d'une visite à l'autre.
    let gardee = alice.get("/files").await.body;
    assert_eq!(lignes(&gardee), vues[..30]);
    assert!(gardee.contains("aria-current=\"true\">Nom, de A à Z"));
    let (vues, pages) = tout_lire(&mut alice, "/files?tri=date").await;
    assert_eq!((vues.len(), pages), (121, 3));

    // Sans JavaScript, la suite est une page entière.
    let page = alice.get(&lien).await.body;
    assert!(page.contains("<html"));
    assert_eq!(lignes(&page), vues[30..80]);
    // Une adresse abîmée se refuse.
    let faux = alice.get("/files?apres=1.2").await;
    assert_eq!(faux.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn la_suite_d_un_compte_ne_montre_rien_a_un_autre() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    for i in 1..=35 {
        note(&mut alice, "perso", &format!("Secret {i:02}"), "zebre").await;
    }
    // Une recherche se pagine comme la liste.
    let (vues, pages) = tout_lire(&mut alice, "/files?type=notes&q=zebre").await;
    assert_eq!((vues.len(), pages), (35, 2));
    let lien = suite(&alice.get("/files?type=notes").await.body).unwrap();
    // Le curseur d'Alice ne mène nulle part chez Bob.
    let mut bob = app.logged_in(BOB).await;
    let chez_bob = bob.get_fragment(&lien).await;
    assert_eq!(chez_bob.status, StatusCode::OK);
    assert!(lignes(&chez_bob.body).is_empty() && !chez_bob.body.contains("Secret"));
}

#[tokio::test]
async fn les_filtres_et_la_recherche() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (id, ecole) = (app.user_id(ALICE).await, app.space_id(ALICE, "ecole").await);
    fichiers(&app, id, ecole, 9).await;
    let piege = note(
        &mut alice,
        "ecole",
        "<b>Routage</b>",
        "Le <script>alert(1)</script> routage statique.",
    )
    .await;
    note(&mut alice, "perso", "Recette", "Une tarte.").await;
    alice.post("/space", &[("slug", "ecole")]).await;

    let page = alice.get("/files?type=notes").await.body;
    assert_eq!(lignes(&page), [format!("/notes/{piege}")]);
    assert!(page.contains("1 élément dans École\u{a0}: 1 note"));
    let page = alice.get("/files?type=fichiers").await.body;
    assert_eq!(lignes(&page).len(), 9);
    // Un filtre garde la recherche, et la recherche garde le filtre.
    assert!(page.contains("name=\"type\" value=\"fichiers\""));
    let page = alice.get("/files?type=fichiers&q=routage").await.body;
    assert!(page.contains("Rien ne correspond") && page.contains("Retirer les filtres"));

    // Le texte des notes se cherche ; le mot trouvé est surligné, le reste échappé.
    let page = alice.get("/files?q=routage").await.body;
    assert!(page.contains("1 résultat dans École\u{a0}: 1 note"));
    let ligne = between(&page, &format!("href=\"/notes/{piege}\""), "</li>").unwrap();
    assert!(ligne.matches("<mark>").count() >= 2, "{ligne}");
    assert!(!page.contains("<script>alert") && !ligne.contains("<b>"));
    // Le nom d'un fichier aussi.
    let page = alice.get("/files?q=cours").await.body;
    assert_eq!(lignes(&page).len(), 9);
    assert!(page.contains("<mark>cours</mark>"));
    // Ailleurs : rien ici, et le chemin pour chercher partout.
    let page = alice.get("/files?q=tarte").await.body;
    assert!(page.contains("Rien ne correspond"));
    assert!(page.contains("Chercher dans tous les espaces"));
    let page = alice.get("/files?dossier=racine&q=tarte").await.body;
    assert_eq!(lignes(&page).len(), 1);
}

#[tokio::test]
async fn jamais_ce_que_le_compte_ne_peut_pas_lire() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let secrete = note(&mut alice, "ecole", "Zèbre du prof", "un zebre").await;
    note(&mut alice, "perso", "Journal zebre", "zebre").await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let start = alice.start_upload_in("zebre.pdf", 4, ecole).await;
    alice.put_chunk(&start.body, 0, b"%PDF", true).await;
    let adresses = [
        "/e/perso/files",
        "/e/perso/files?dossier=racine&q=zebre",
        "/e/perso/files?dossier=racine&type=notes",
        "/e/perso/files?dossier=racine&tri=nom",
        "/e/perso/files?dossier=racine&apres=0.0.0.0",
    ];

    // Un non-membre : rien, ni ligne, ni nombre, ni tag.
    async fn rien(bob: &mut Client, adresses: &[&str]) {
        for adresse in adresses {
            let page = bob.get(adresse).await;
            assert_eq!(page.status, StatusCode::OK);
            assert!(lignes(&page.body).is_empty(), "{adresse}");
            assert!(!page.body.contains("Zèbre du prof"), "{adresse}");
            assert!(!page.body.contains("zebre.pdf"), "{adresse}");
        }
    }
    rien(&mut bob, &adresses).await;

    // Membre d'École : ce qu'Alice y a mis, avec son nom ; pas son Perso.
    let slug = app.share_space(ALICE, "ecole", BOB).await;
    let page = bob.get("/e/perso/files?dossier=racine&q=zebre").await.body;
    assert_eq!(lignes(&page).len(), 2);
    assert!(!page.contains("Journal"));
    let page = bob.get(&format!("/e/{slug}/files")).await.body;
    assert_eq!(lignes(&page).len(), 2);
    assert!(page.contains("Écrite par ") && page.contains("Envoyé par "));
    // Alice ne se lit pas elle-même comme auteur.
    let page = alice.get("/e/ecole/files").await.body;
    assert!(!page.contains("Écrite par ") && !page.contains("Envoyé par "));

    // Retiré de l'espace : plus rien, tout de suite, même à la suite d'une page.
    let id_bob = app.user_id(BOB).await;
    sql(
        &app,
        &format!("DELETE FROM space_members WHERE user_id = {id_bob}"),
    )
    .await;
    rien(&mut bob, &adresses).await;
    let page = bob.get(&format!("/e/{slug}/files?q=zebre")).await;
    assert!(!page.body.contains("zebre.pdf") && !page.body.contains("Zèbre du prof"));

    // À la corbeille, ou dans Temporaire : pas dans la liste.
    alice.post(&format!("/notes/{secrete}/delete"), &[]).await;
    alice.upload_to_tools("brouillon-zebre.pdf", b"%PDF").await;
    let page = alice
        .get("/e/perso/files?dossier=racine&q=zebre")
        .await
        .body;
    assert_eq!(lignes(&page).len(), 2, "le PDF d'École et le journal");
    assert!(!page.contains("brouillon-zebre"));
}

#[tokio::test]
async fn le_module_notes_coupe_ne_laisse_que_les_fichiers() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.upload("zebre.pdf", b"%PDF").await;
    note(&mut alice, "perso", "Journal zebre", "zebre").await;
    alice.post("/settings/modules/notes", &[]).await;
    for adresse in [
        "/files",
        "/files?type=notes",
        "/files?dossier=racine&q=zebre",
        "/files?dossier=racine&tri=nom",
    ] {
        let page = alice.get(adresse).await.body;
        assert_eq!(lignes(&page).len(), 1, "{adresse}");
        assert!(!page.contains("Journal"), "{adresse}");
        assert!(!page.contains("action=\"/notes"), "{adresse}");
    }
}

#[tokio::test]
async fn un_compte_neuf_est_invite_a_commencer() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = alice.get("/files").await.body;
    assert!(page.contains("Tes notes et tes fichiers, au même endroit"));
    assert!(page.contains("id=\"file-results\" data-neuf"));
    assert!(!page.contains("role=\"search\"") && !page.contains("dossier=temporaire\""));
    assert!(page.contains("href=\"/e/ecole/files?dossier=espace\""));

    // Un espace vide n'est pas un compte neuf.
    let page = alice.get("/e/ecole/files").await.body;
    assert!(page.contains("Rien dans École pour l'instant"));
    assert!(page.contains("role=\"search\""));

    // Le premier fichier ramène la page complète.
    alice.upload("a.pdf", b"%PDF").await;
    let page = alice.get("/e/perso/files").await.body;
    assert!(!page.contains("data-neuf") && page.contains("role=\"search\""));
    assert!(page.contains("dossier=temporaire\""));
}

/// Mesure, à lancer à la main (`--ignored --nocapture`, en `--release` pour
/// des durées réelles) : l'onglet Fichiers à 300 puis 2 000 éléments.
#[tokio::test]
#[ignore = "mesure"]
async fn mesure_de_la_liste() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (id, ecole) = (app.user_id(ALICE).await, app.space_id(ALICE, "ecole").await);
    let mut notes = 0;
    for total in [300, 2000] {
        sql(&app, "DELETE FROM files").await;
        fichiers(&app, id, ecole, total / 2).await;
        while notes < total / 2 {
            notes += 1;
            let texte = "un texte de cours ".repeat(100);
            note(&mut alice, "ecole", &format!("Cours {notes}"), &texte).await;
        }
        sql(
            &app,
            "UPDATE notes SET updated_at = unixepoch() - id * 3600",
        )
        .await;
        for adresse in [
            "/e/ecole/files",
            "/e/ecole/files?dossier=racine",
            "/e/ecole/files?q=cours",
        ] {
            assert_eq!(alice.get(adresse).await.status, StatusCode::OK);
            let mut durees = Vec::new();
            let mut poids = 0;
            for _ in 0..15 {
                let debut = std::time::Instant::now();
                poids = alice.get(adresse).await.body.len();
                durees.push(debut.elapsed().as_micros());
            }
            durees.sort_unstable();
            println!(
                "MESURE {total} {adresse} : {} us, {} Ko",
                durees[7],
                poids / 1024
            );
        }
    }
}
