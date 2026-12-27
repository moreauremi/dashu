//! Exporter mes données (SPEC, « Réglages en menus », lot 6) : une archive
//! ZIP lisible par un outil standard (le module `zipfile` de Python, qui
//! vérifie aussi chaque somme CRC-32), qui contient ce qu'elle annonce, et
//! rien d'un autre compte.

use std::collections::HashMap;

use crate::common::{ALICE, BOB, TestApp};
use axum::http::StatusCode;

/// Lit l'archive avec Python : `None` si Python n'est pas là. Rend le
/// contenu de chaque entrée, par nom.
pub(crate) fn read_zip(bytes: &[u8]) -> Option<HashMap<String, Vec<u8>>> {
    let dir = std::env::temp_dir().join(format!("dashu-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Un fichier par appel : deux tests en parallèle ont parfois la même taille.
    static APPELS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let appel = APPELS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = dir.join(format!("archive-{appel}.zip"));
    std::fs::write(&path, bytes).unwrap();
    let script = r#"
import json, sys, zipfile, base64
with zipfile.ZipFile(sys.argv[1]) as z:
    bad = z.testzip()
    if bad is not None:
        raise SystemExit("CRC faux : " + bad)
    print(json.dumps({n: base64.b64encode(z.read(n)).decode() for n in z.namelist()}))
"#;
    let output = std::process::Command::new("python3")
        .args(["-I", "-c", script])
        .arg(&path)
        .output()
        .ok()?;
    assert!(
        output.status.success(),
        "archive illisible : {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let entries: HashMap<String, String> = serde_json::from_slice(&output.stdout).unwrap();
    use base64::Engine as _;
    Some(
        entries
            .into_iter()
            .map(|(name, data)| {
                (
                    name,
                    base64::engine::general_purpose::STANDARD
                        .decode(data)
                        .unwrap(),
                )
            })
            .collect(),
    )
}

async fn note(
    app: &TestApp,
    owner: &str,
    slug: &str,
    folder: Option<i64>,
    title: &str,
    body: &str,
) -> i64 {
    let user = app.user_id(owner).await;
    let space = app.space_id(owner, slug).await;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO notes (user_id, space_id, folder_id, title, body_md, encrypted, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, 0, 0, 0) RETURNING id",
    )
    .bind(user)
    .bind(space)
    .bind(folder)
    .bind(title)
    .bind(body)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    app.seal_plain_notes().await;
    id
}

#[tokio::test]
async fn l_archive_contient_ce_qu_elle_annonce_et_rien_d_un_autre() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let alice_id = app.user_id(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;

    // Une note dans un dossier, une autre au même titre (nom unique), une
    // dans la corbeille.
    let folder: i64 = sqlx::query_scalar(
        "INSERT INTO folders (user_id, space_id, parent_id, name, created_at)
         VALUES (?, ?, NULL, 'Réseaux : TD', 0) RETURNING id",
    )
    .bind(alice_id)
    .bind(ecole)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    note(
        &app,
        ALICE,
        "ecole",
        Some(folder),
        "VLAN",
        "Un VLAN découpe un commutateur.",
    )
    .await;
    note(&app, ALICE, "ecole", Some(folder), "vlan", "Deuxième note.").await;
    let gone = note(&app, ALICE, "perso", None, "Supprimée", "x").await;
    alice.post(&format!("/notes/{gone}/delete"), &[]).await;

    // Un fichier envoyé dans Perso, une tâche, un événement.
    let uploaded = alice.upload("photo.txt", b"contenu du fichier").await;
    assert!(uploaded.status.is_success(), "{}", uploaded.body);
    alice
        .post("/tasks", &[("title", "Rendre le TP; vite")])
        .await;
    for sql in [
        "UPDATE tasks SET note = 'Avec le schéma', due_time = '09:30', priority = 'high', repeat = 'weekdays'
          WHERE user_id = ?",
        "INSERT INTO task_items (task_id, title, done, position)
         SELECT t.id, i.title, i.done, i.position FROM tasks t,
                (SELECT 'Relire' AS title, 0 AS done, 1 AS position UNION ALL SELECT 'Écrire', 1, 0) i
          WHERE t.user_id = ?",
        "INSERT INTO note_templates (user_id, name, body_md, created_at)
         VALUES (?, 'Compte rendu', '## Présents', 0)",
    ] {
        sqlx::query(sql)
            .bind(alice_id)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    sqlx::query(
        "INSERT INTO events (user_id, space_id, title, starts_at, ends_at, created_at, updated_at)
         VALUES (?, ?, 'Cours, réseau', 1765184400, 1765188000, 0, 0)",
    )
    .bind(alice_id)
    .bind(ecole)
    .execute(&app.state.db)
    .await
    .unwrap();

    // Bob : sa note, et un espace à lui qu'Alice a rejoint.
    note(&app, BOB, "perso", None, "Secret de Bob", "x").await;
    app.share_space(BOB, "ecole", ALICE).await;
    note(&app, BOB, "ecole", None, "Note de Bob partagée", "x").await;
    // Un événement d'Alice chez Bob : elle seule le voit, il va dans son export.
    sqlx::query(
        "INSERT INTO events (user_id, space_id, title, starts_at, ends_at, created_at, updated_at)
         VALUES (?, ?, 'Rendez-vous privé', 0, 3600, 0, 0)",
    )
    .bind(alice_id)
    .bind(app.space_id(BOB, "ecole").await)
    .execute(&app.state.db)
    .await
    .unwrap();

    let response = alice.get("/settings/donnees/export.zip").await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.header("content-type"), "application/zip");
    assert!(
        response
            .header("content-disposition")
            .starts_with("attachment")
    );
    assert!(response.header("content-disposition").contains("survol-"));
    assert!(
        response.header("content-encoding").is_empty(),
        "jamais recompressée"
    );

    let Some(entries) = read_zip(&response.bytes) else {
        eprintln!("python3 absent : archive non vérifiée");
        return;
    };
    let mut names: Vec<&String> = entries.keys().collect();
    names.sort();
    let has = |name: &str| entries.contains_key(name);
    assert!(has("LISEZMOI.txt"), "{names:?}");
    assert!(has("taches.csv") && has("agenda.ics"), "{names:?}");
    assert!(has("notes/École/Réseaux _ TD/VLAN.md"), "{names:?}");
    assert!(has("notes/École/Réseaux _ TD/vlan (2).md"), "{names:?}");
    assert!(has("fichiers/Perso/photo.txt"), "{names:?}");
    assert_eq!(entries["fichiers/Perso/photo.txt"], b"contenu du fichier");
    let md = String::from_utf8(entries["notes/École/Réseaux _ TD/VLAN.md"].clone()).unwrap();
    assert_eq!(md, "# VLAN\n\nUn VLAN découpe un commutateur.\n");
    let csv = String::from_utf8(entries["taches.csv"].clone()).unwrap();
    assert!(csv.contains("\"Rendre le TP; vite\""), "{csv}");
    assert!(csv.contains(";09:30;haute;"), "{csv}");
    assert!(
        csv.contains(";Avec le schéma;\"[x] Écrire\n[ ] Relire\"\r\n"),
        "{csv}"
    );
    assert_eq!(entries["modeles/Compte rendu.md"], "## Présents".as_bytes());
    let ics = String::from_utf8(entries["agenda.ics"].clone()).unwrap();
    assert!(ics.contains("SUMMARY:Cours\\, réseau\r\n"), "{ics}");
    assert!(ics.contains("DTSTART:20251208T090000Z\r\n"), "{ics}");
    assert!(ics.contains("SUMMARY:Rendez-vous privé\r\n"), "{ics}");

    // Rien de Bob, ni de la corbeille.
    let everything: String = entries
        .iter()
        .map(|(name, data)| format!("{name}\n{}\n", String::from_utf8_lossy(data)))
        .collect();
    for absent in ["Secret de Bob", "Note de Bob partagée", "Supprimée"] {
        assert!(!everything.contains(absent), "{absent} dans l'archive");
    }
    assert!(!has("erreurs.txt"));

    // L'export de Bob ne contient pas ce qu'Alice a dans l'espace rejoint.
    let response = bob.get("/settings/donnees/export.zip").await;
    let Some(entries) = read_zip(&response.bytes) else {
        return;
    };
    assert!(
        entries
            .keys()
            .any(|n| n.ends_with("Note de Bob partagée.md"))
    );
    assert!(!entries.keys().any(|n| n.contains("VLAN")));
    assert!(!String::from_utf8_lossy(&entries["agenda.ics"]).contains("Rendez-vous"));
}

#[tokio::test]
async fn un_export_a_la_fois_et_un_fichier_absent_est_signale() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let alice_id = app.user_id(ALICE).await;

    app.state.exports.lock().unwrap().insert(alice_id);
    let response = alice.get("/settings/donnees/export.zip").await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    assert_eq!(response.location(), "/settings/donnees");
    assert!(
        alice
            .get("/settings/donnees")
            .await
            .body
            .contains("Un export est déjà en cours")
    );
    app.state.exports.lock().unwrap().remove(&alice_id);

    // Un fichier en base mais absent du disque : noté, l'export continue.
    alice.upload("present.txt", b"ici").await;
    alice.upload("perdu.txt", b"parti").await;
    let key: String = sqlx::query_scalar("SELECT storage_key FROM files WHERE name = 'perdu.txt'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    std::fs::remove_file(app.files_dir.join(&key[..2]).join(&key)).unwrap();
    let response = alice.get("/settings/donnees/export.zip").await;
    assert_eq!(response.status, StatusCode::OK);
    let Some(entries) = read_zip(&response.bytes) else {
        return;
    };
    assert_eq!(entries["fichiers/Perso/present.txt"], b"ici");
    let errors = String::from_utf8(entries["erreurs.txt"].clone()).unwrap();
    assert!(errors.contains("fichiers/Perso/perdu.txt"), "{errors}");
    // L'export fini, il peut repartir.
    assert!(app.state.exports.lock().unwrap().is_empty());
}

#[tokio::test]
async fn il_faut_etre_connecte() {
    let app = TestApp::new().await;
    let mut visitor = app.client();
    let response = visitor.get("/settings/donnees/export.zip").await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    assert!(response.location().starts_with("/login"));
}
