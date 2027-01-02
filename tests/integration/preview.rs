//! Aperçu des fichiers (v2, étape 3) : vignettes dans la liste, page
//! d'aperçu, lecture d'une vidéo par morceaux, textes montrés sans jamais
//! être exécutés.

use crate::common::{ALICE, BOB, Client, TestApp};
use axum::http::StatusCode;
use dashu::tools::{self, worker};

/// Envoie un fichier et renvoie son identifiant.
async fn upload(client: &mut Client, name: &str, content: &[u8]) -> i64 {
    client.get("/files?dossier=espace").await;
    let sent = client.upload(name, content).await;
    assert_eq!(sent.status, StatusCode::CREATED, "{}", sent.body);
    let page = client.get("/files?dossier=espace").await.body;
    let at = page
        .find(&format!("<span>{name}</span>"))
        .unwrap_or_else(|| panic!("{name} absent de la liste"));
    let before = &page[..at];
    let marker = "class=\"file-name\" href=\"/files/";
    let start = before.rfind(marker).unwrap() + marker.len();
    before[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap()
}

/// Une vraie image PNG en dégradé (petite une fois compressée).
fn gradient_png(width: u32, height: u32) -> Vec<u8> {
    let image = image::RgbImage::from_fn(width, height, |x, _| {
        image::Rgb([(x * 255 / width) as u8, 120, 200])
    });
    let mut png = Vec::new();
    image::DynamicImage::ImageRgb8(image)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

#[tokio::test]
async fn la_liste_redemande_les_vignettes_manquantes_puis_les_montre() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let id = upload(&mut alice, "plage.png", &gradient_png(600, 400)).await;

    // La liste nomme la ligne et redemande d'un seul appel.
    let page = alice.get("/files?dossier=espace").await.body;
    assert!(page.contains(&format!("id=\"thumb-{id}\"")), "{page}");
    assert!(page.contains(&format!(
        "hx-get=\"/files/thumbs?ids={id}&amp;n=0\" hx-trigger=\"every 1s\""
    )));

    // Tâche de vignette en file : on redemande, une fois de plus.
    app.copies_faites().await;
    let encore = alice
        .get_fragment(&format!("/files/thumbs?ids={id}&n=3"))
        .await;
    assert!(
        encore.body.contains(&format!("ids={id}&amp;n=4")),
        "{}",
        encore.body
    );
    assert!(!encore.body.contains("hx-swap-oob"));
    // Trop de fois : la page s'arrête.
    let assez = alice
        .get_fragment(&format!("/files/thumbs?ids={id}&n=120"))
        .await;
    assert!(!assez.body.contains("hx-get"), "{}", assez.body);

    // La vignette arrive : elle prend la place de l'icône, et le suivi se tait.
    let job: i64 =
        sqlx::query_scalar("SELECT id FROM jobs WHERE kind = 'thumbnail' AND file_id = ?")
            .bind(id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let dir = tools::job_dir(&app.work_dir, job);
    std::fs::write(dir.join("started"), "").unwrap();
    let converter = worker::Tools { zscale: false };
    worker::process_job(&dir, &|spec, dir, progress| {
        converter.convert(spec, dir, progress)
    });
    tools::collect(&app.state).await.unwrap();
    let prete = alice
        .get_fragment(&format!("/files/thumbs?ids={id}&n=5"))
        .await;
    assert!(
        prete
            .body
            .contains(&format!("id=\"thumb-{id}\" hx-swap-oob=\"outerHTML\"")),
        "{}",
        prete.body
    );
    assert!(prete.body.contains(&format!("src=\"/files/{id}/thumb\"")));
    assert!(prete.body.contains("<div id=\"thumb-poll\" hidden></div>"));

    // Un fichier qu'on ne voit pas n'existe pas : rien, et plus de suivi.
    let autre = bob
        .get_fragment(&format!("/files/thumbs?ids={id}&n=0"))
        .await;
    assert_eq!(autre.status, StatusCode::OK);
    assert!(
        !autre.body.contains("<img") && !autre.body.contains("hx-get"),
        "{}",
        autre.body
    );
}

/// Fichier effacé pendant sa copie de fond : SQLite redonne le numéro de sa tâche à la
/// suivante, que la fin de l'ancienne copie ne doit ni publier ni effacer.
#[cfg(unix)]
#[tokio::test]
async fn numero_de_tache_redonne_pendant_une_copie() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let tache = async |file: i64| -> Option<i64> {
        sqlx::query_scalar("SELECT id FROM jobs WHERE kind = 'thumbnail' AND file_id = ?")
            .bind(file)
            .fetch_optional(&app.state.db)
            .await
            .unwrap()
    };
    let attente = app.state.copies.lock().await;
    let un = upload(&mut alice, "un.png", &gradient_png(60, 40)).await;
    let job = tache(un).await.unwrap();
    // Son contenu devient un tube : la copie commence, puis attend la suite.
    let contenu = app.stored_files().pop().unwrap();
    std::fs::remove_file(&contenu).unwrap();
    let tube = std::process::Command::new("mkfifo").arg(&contenu).status();
    assert!(tube.unwrap().success());
    drop(attente);
    let suite = tokio::task::spawn_blocking(move || {
        std::fs::OpenOptions::new()
            .write(true)
            .open(contenu)
            .unwrap()
    })
    .await
    .unwrap();
    let dir = tools::job_dir(&app.work_dir, job);
    while std::fs::read_dir(&dir).unwrap().count() < 2 {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }

    sqlx::query("DELETE FROM files WHERE id = ?")
        .bind(un)
        .execute(&app.state.db)
        .await
        .unwrap();
    let image = gradient_png(80, 50);
    let deux = upload(&mut alice, "deux.png", &image).await;
    assert_eq!(tache(deux).await, Some(job), "même numéro");
    drop(suite);
    app.copies_faites().await;
    assert_eq!(tache(deux).await, Some(job), "la tâche neuve est effacée");
    assert!(dir.join("job.json").exists());
    assert_eq!(std::fs::read(dir.join("input.png")).unwrap(), image);
}

/// Une vignette rangée pendant que la page la redemande est rendue, ou redemandée :
/// jamais oubliée (l'icône resterait jusqu'au rechargement).
#[tokio::test]
async fn une_vignette_rangee_pendant_la_demande_n_est_pas_oubliee() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let id = upload(&mut alice, "plage.png", &gradient_png(60, 40)).await;
    app.copies_faites().await;
    let poser = async |thumb: i64, tache: &str| {
        sqlx::query("UPDATE files SET thumb = ? WHERE id = ?")
            .bind(thumb)
            .bind(id)
            .execute(&app.state.db)
            .await
            .unwrap();
        sqlx::query("UPDATE jobs SET status = ? WHERE file_id = ?")
            .bind(tache)
            .bind(id)
            .execute(&app.state.db)
            .await
            .unwrap();
    };
    // D'autres numéros après le sien : la demande dure, comme avec trente photos.
    let autres: String = (900_000..900_029).map(|n| format!(",{n}")).collect();
    let url = format!("/files/thumbs?ids={id}{autres}&n=0");
    for essai in 0..60 {
        poser(0, "queued").await;
        let (page, ()) = tokio::join!(alice.get_fragment(&url), async {
            tokio::time::sleep(std::time::Duration::from_micros(150 * essai)).await;
            poser(1, "done").await;
        });
        assert!(
            page.body.contains("<img") || page.body.contains("hx-get"),
            "essai {essai} : vignette oubliée : {}",
            page.body
        );
    }
}

#[tokio::test]
async fn la_vignette_est_faite_a_l_arrivee_puis_affichee() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let id = upload(&mut alice, "plage.png", &gradient_png(600, 400)).await;

    // Pas encore de vignette : l'icône du type.
    let page = alice.get("/files?dossier=espace").await.body;
    assert!(!page.contains(&format!("src=\"/files/{id}/thumb\"")));
    assert!(page.contains("file-thumb-icon"));
    assert_eq!(
        alice.get(&format!("/files/{id}/thumb")).await.status,
        StatusCode::NOT_FOUND
    );

    // Une tâche de vignette attend le service de conversion.
    app.copies_faites().await;
    let job: i64 =
        sqlx::query_scalar("SELECT id FROM jobs WHERE kind = 'thumbnail' AND file_id = ?")
            .bind(id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let dir = tools::job_dir(&app.work_dir, job);
    std::fs::write(dir.join("started"), "").unwrap();
    let converter = worker::Tools { zscale: false };
    worker::process_job(&dir, &|spec, dir, progress| {
        converter.convert(spec, dir, progress)
    });
    assert!(
        dir.join("done").exists(),
        "{:?}",
        std::fs::read_to_string(dir.join("error"))
    );
    tools::collect(&app.state).await.unwrap();

    let page = alice.get("/files?dossier=espace").await.body;
    assert!(page.contains(&format!("src=\"/files/{id}/thumb\"")));
    let thumb = alice.get(&format!("/files/{id}/thumb")).await;
    assert_eq!(thumb.status, StatusCode::OK);
    assert_eq!(thumb.header("content-type"), "image/jpeg");
    let small = image::load_from_memory(&thumb.bytes).unwrap();
    assert_eq!((small.width(), small.height()), (256, 171));

    // Sur un ordinateur partagé, le navigateur ne garde ni l'image ni sa vignette.
    let mut partage = app.client();
    crate::ordinateur_partage::connecter(&mut partage, ALICE, true).await;
    for suite in ["thumb", "raw", "download"] {
        let image = partage.get(&format!("/files/{id}/{suite}")).await;
        assert_eq!(image.status, StatusCode::OK, "{suite}");
        assert_eq!(image.header("cache-control"), "no-store", "{suite}");
    }

    // L'effacer pour de bon (depuis la corbeille) efface aussi sa vignette.
    assert_eq!(app.stored_files().len(), 2);
    alice.post(&format!("/files/{id}/delete"), &[]).await;
    assert_eq!(app.stored_files().len(), 2);
    alice
        .post(&format!("/settings/trash/fichier/{id}/erase"), &[])
        .await;
    assert!(app.stored_files().is_empty(), "{:?}", app.stored_files());
}

/// Les tâches d'un fichier, par sorte : leur numéro et leur dossier.
async fn taches(app: &TestApp, file: i64) -> Vec<(String, std::path::PathBuf)> {
    let jobs: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, kind FROM jobs WHERE file_id = ? ORDER BY kind")
            .bind(file)
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    jobs.into_iter()
        .map(|(id, kind)| (kind, tools::job_dir(&app.work_dir, id)))
        .collect()
}

#[tokio::test]
async fn l_envoi_repond_avant_la_copie_pour_la_vignette() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let png = gradient_png(600, 400);

    // Une autre copie est en cours : celle-ci attend, pas l'envoi.
    let autre = app.state.copies.lock().await;
    let id = upload(&mut alice, "plage.png", &png).await;
    let dir = taches(&app, id).await.remove(0).1;
    assert!(!dir.join("job.json").exists() && !dir.join("input.png").exists());
    // Le relevé ne la prend pas pour une tâche perdue.
    tools::collect(&app.state).await.unwrap();
    drop(autre);

    app.copies_faites().await;
    assert_eq!(std::fs::read(dir.join("input.png")).unwrap(), png);
    std::fs::write(dir.join("started"), "").unwrap();
    worker::process_job(&dir, &|spec, dir, progress| {
        worker::Tools { zscale: false }.convert(spec, dir, progress)
    });
    tools::collect(&app.state).await.unwrap();
    let thumb = alice.get(&format!("/files/{id}/thumb")).await;
    assert_eq!(thumb.status, StatusCode::OK);
}

#[tokio::test]
async fn un_arret_avant_la_copie_ne_perd_ni_vignette_ni_regle() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    sqlx::query("UPDATE spaces SET auto_mp4 = 1")
        .execute(&app.state.db)
        .await
        .unwrap();

    // Jamais rendu : ce serveur-là s'arrête avant toute copie.
    let _arrete = app.state.copies.lock().await;
    alice.get("/files?dossier=espace").await;
    let sent = alice.upload("clip.mov", b"une video").await;
    let clip: i64 = sent.header("x-file-id").parse().unwrap();
    let coupee = upload(&mut alice, "coupee.png", &gradient_png(60, 40)).await;
    let perdue = upload(&mut alice, "perdue.png", &gradient_png(60, 40)).await;
    let dir = taches(&app, coupee).await.remove(0).1;
    std::fs::write(dir.join("input.png"), b"debut").unwrap();
    std::fs::remove_dir_all(&taches(&app, perdue).await[0].1).unwrap();

    let config = (*app.state.config).clone();
    let relance = dashu::AppState::new(config, app.state.db.clone()).unwrap();
    tools::rattraper(&relance).await.unwrap();
    app.copies_faites().await;
    tools::collect(&relance).await.unwrap();

    for (file, name, kinds) in [
        (clip, "input.mov", &["convert", "thumbnail"][..]),
        (coupee, "input.png", &["thumbnail"]),
        (perdue, "input.png", &["thumbnail"]),
    ] {
        let original = alice.get(&format!("/files/{file}/download")).await.bytes;
        let taches = taches(&app, file).await;
        assert_eq!(taches.iter().map(|t| &t.0).collect::<Vec<_>>(), kinds);
        for (kind, dir) in taches {
            assert!(dir.join("job.json").exists(), "{kind} {name}");
            assert_eq!(std::fs::read(dir.join(name)).unwrap(), original, "{kind}");
        }
    }
    let rates: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs WHERE status <> 'queued'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(rates, 0);
}

#[tokio::test]
async fn un_fichier_efface_avant_sa_copie_ne_laisse_rien() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.get("/tools").await;

    let autre = app.state.copies.lock().await;
    let sent = alice.upload_to_tools("x.png", &gradient_png(60, 40)).await;
    let id: i64 = sent.header("x-file-id").parse().unwrap();
    let dir = taches(&app, id).await.remove(0).1;
    assert!(dir.exists());
    alice.post(&format!("/files/{id}/delete"), &[]).await;
    drop(autre);

    app.copies_faites().await;
    assert!(!dir.exists());
    assert!(taches(&app, id).await.is_empty());
}

#[tokio::test]
async fn une_photo_s_affiche_en_grand() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let png = gradient_png(300, 200);
    let id = upload(&mut alice, "photo.png", &png).await;

    let page = alice.get(&format!("/files/{id}")).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains(&format!("<img src=\"/files/{id}/raw\"")));
    assert!(
        page.body
            .contains(&format!("href=\"/files/{id}/download\""))
    );

    let raw = alice.get(&format!("/files/{id}/raw")).await;
    assert_eq!(raw.status, StatusCode::OK);
    assert_eq!(raw.bytes, png);
    assert_eq!(raw.header("content-type"), "image/png");
    assert!(raw.header("content-disposition").starts_with("inline;"));
    assert_eq!(
        raw.header("content-security-policy"),
        "default-src 'none'; sandbox"
    );
    assert_eq!(raw.header("x-content-type-options"), "nosniff");
}

#[tokio::test]
async fn une_video_se_lit_par_morceaux() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let content: Vec<u8> = (0..1000u32).map(|i| (i % 256) as u8).collect();
    let id = upload(&mut alice, "clip.mp4", &content).await;

    let page = alice.get(&format!("/files/{id}")).await.body;
    assert!(page.contains(&format!(
        "<video controls playsinline preload=\"metadata\" src=\"/files/{id}/raw\""
    )));

    let whole = alice.get(&format!("/files/{id}/raw")).await;
    assert_eq!(whole.status, StatusCode::OK);
    assert_eq!(whole.header("accept-ranges"), "bytes");
    assert_eq!(whole.header("content-type"), "video/mp4");

    let part = alice
        .get_range(&format!("/files/{id}/raw"), "bytes=100-199")
        .await;
    assert_eq!(part.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(part.header("content-range"), "bytes 100-199/1000");
    assert_eq!(part.header("content-length"), "100");
    assert_eq!(part.bytes, content[100..200]);

    let tail = alice
        .get_range(&format!("/files/{id}/raw"), "bytes=990-")
        .await;
    assert_eq!(tail.bytes, content[990..]);

    let beyond = alice
        .get_range(&format!("/files/{id}/raw"), "bytes=5000-")
        .await;
    assert_eq!(beyond.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(beyond.header("content-range"), "bytes */1000");
}

#[tokio::test]
async fn un_svg_ou_un_html_s_affiche_comme_du_texte() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    for (name, content) in [
        ("dessin.svg", "<svg onload=\"alert(1)\"></svg>"),
        ("page.html", "<script>alert(document.cookie)</script>"),
    ] {
        let id = upload(&mut alice, name, content.as_bytes()).await;
        let page = alice.get(&format!("/files/{id}")).await.body;
        assert!(page.contains("<pre class=\"file-preview-text\">"));
        assert!(page.contains("&lt;"), "{page}");
        assert!(!page.contains(content), "jamais tel quel dans la page");
        // Et jamais servi pour être affiché par le navigateur.
        assert_eq!(
            alice.get(&format!("/files/{id}/raw")).await.status,
            StatusCode::NOT_FOUND
        );
    }
}

#[tokio::test]
async fn un_markdown_est_mis_en_forme_et_nettoye() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let id = upload(
        &mut alice,
        "cours.md",
        b"# Les VLAN\n\nUn **r\xc3\xa9seau** virtuel.\n\n<script>alert(1)</script>\n",
    )
    .await;
    let page = alice.get(&format!("/files/{id}")).await.body;
    assert!(page.contains("<h1"), "{page}");
    assert!(page.contains("<strong>réseau</strong>"));
    assert!(!page.contains("<script>alert(1)"));
}

#[tokio::test]
async fn un_long_texte_est_coupe() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    // 64 Ko au plus dans les tests : sous les 200 Ko de l'aperçu.
    let id = upload(&mut alice, "journal.log", &b"ligne\n".repeat(1000)).await;
    let page = alice.get(&format!("/files/{id}")).await.body;
    assert!(page.contains("ligne\nligne"));
    assert!(!page.contains("200 premiers Ko"));
}

#[tokio::test]
async fn un_pdf_se_lit_dans_la_page() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut content = b"%PDF-1.4\n".to_vec();
    content.extend((0..1000u32).map(|i| (i % 256) as u8));
    let id = upload(&mut alice, "cours.pdf", &content).await;

    // Le lecteur, tout de suite : il ne dépend pas du service de conversion.
    let page = alice.get(&format!("/files/{id}")).await.body;
    assert!(
        page.contains(&format!("data-pdf=\"/files/{id}/raw\"")),
        "{page}"
    );
    assert!(!page.contains("Aperçu en préparation"));
    assert!(page.contains("data-decoders=\"/static/js/pdfjs/\""));

    // pdf.js et son worker sont servis, avec leur empreinte ; les décodeurs
    // des PDF scannés sous leur nom exact (pdf.js les demande ainsi).
    for asset in ["js/pdf.js", "js/pdf-worker.js"] {
        let url = dashu::assets::url(asset);
        assert!(page.contains(url), "{asset} absent de la page");
        let served = alice.get(url).await;
        assert_eq!(served.status, StatusCode::OK, "{url}");
        assert!(served.header("content-type").starts_with("text/javascript"));
    }
    for decoder in ["jbig2_nowasm_fallback.js", "openjpeg_nowasm_fallback.js"] {
        let served = alice.get(&format!("/static/js/pdfjs/{decoder}")).await;
        assert_eq!(served.status, StatusCode::OK, "{decoder}");
        assert!(served.header("content-type").starts_with("text/javascript"));
    }

    // Le PDF part comme une simple donnée, que lit pdf.js : le navigateur ne
    // l'affiche jamais lui-même, même ouvert à la main.
    let raw = alice.get(&format!("/files/{id}/raw")).await;
    assert_eq!(raw.status, StatusCode::OK);
    assert_eq!(raw.bytes, content);
    assert_eq!(raw.header("content-type"), "application/octet-stream");
    assert!(raw.header("content-disposition").starts_with("attachment;"));
    assert_eq!(
        raw.header("content-security-policy"),
        "default-src 'none'; sandbox"
    );
    assert_eq!(raw.header("x-content-type-options"), "nosniff");
    assert_eq!(raw.header("accept-ranges"), "bytes");

    // Par morceaux : pdf.js lit d'abord la fin d'un gros PDF (sa table des
    // objets), puis les pages qu'il montre.
    let tail = alice
        .get_range(&format!("/files/{id}/raw"), "bytes=-100")
        .await;
    assert_eq!(tail.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(tail.bytes, content[content.len() - 100..]);
    assert_eq!(tail.header("content-type"), "application/octet-stream");

    // Un autre compte n'y a pas accès.
    let mut bob = app.logged_in(BOB).await;
    assert_eq!(
        bob.get(&format!("/files/{id}/raw")).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn une_photo_heic_attend_son_apercu() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let id = upload(&mut alice, "photo.heic", b"\0\0\0\x18ftypheic").await;
    let page = alice.get(&format!("/files/{id}")).await.body;
    assert!(page.contains("Aperçu en préparation"));
    // Le HEIC n'est montré que par son grand aperçu en JPEG.
    assert_eq!(
        alice.get(&format!("/files/{id}/raw")).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn un_type_inconnu_n_a_pas_d_apercu() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let id = upload(&mut alice, "archive.zip", b"PK").await;
    let page = alice.get(&format!("/files/{id}")).await.body;
    assert!(page.contains("Pas d'aperçu pour ce type de fichier"));
    // Pas de vignette possible : marqué tout de suite.
    let thumb: i64 = sqlx::query_scalar("SELECT thumb FROM files WHERE id = ?")
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(thumb, -1);
}

#[tokio::test]
async fn l_apercu_d_un_autre_compte_est_introuvable() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let id = upload(&mut alice, "photo.png", &gradient_png(50, 50)).await;
    let mut bob = app.logged_in(BOB).await;
    for path in ["", "/raw", "/thumb", "/preview"] {
        assert_eq!(
            bob.get(&format!("/files/{id}{path}")).await.status,
            StatusCode::NOT_FOUND,
            "/files/{id}{path}"
        );
    }
}
