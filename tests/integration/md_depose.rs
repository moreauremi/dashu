//! Un `.md` envoyé depuis le site devient une note, et « même nom » (SPEC, « Un
//! fichier Markdown devient une note »).

use crate::common::{ALICE, BOB, Client, TestApp, TestResponse, token};
use crate::notes_direct::{open, recv, send, step};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

const JETEES: &str = "SELECT count(*) FROM notes WHERE deleted_at IS NOT NULL";

/// Envoie un fichier comme la page ; `suite` : « &remplace=… » ou rien.
pub(crate) async fn deposer(
    c: &mut Client,
    nom: &str,
    texte: &[u8],
    space: i64,
    suite: &str,
) -> TestResponse {
    let debut = c.start_upload_in(nom, texte.len(), space).await;
    assert_eq!(debut.status, StatusCode::CREATED, "{}", debut.body);
    c.put_site(&debut.body, texte, suite).await
}

pub(crate) fn bilan(r: &TestResponse) -> Value {
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    serde_json::from_str(&r.body).unwrap()
}

/// La question posée pour ces noms, ou `None`.
pub(crate) async fn question(c: &mut Client, noms: &[&str], space: i64) -> Option<Value> {
    let demande = json!({ "noms": noms, "space": space, "folder": null });
    let r = c.post_json("/files/memes-noms", &demande).await;
    match r.status {
        StatusCode::NO_CONTENT => None,
        StatusCode::OK => Some(serde_json::from_str(&r.body).unwrap()),
        autre => panic!("{autre} : {}", r.body),
    }
}

async fn compte(app: &TestApp, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Notes et fichiers en place (hors corbeille).
async fn en_place(app: &TestApp) -> (i64, i64) {
    (
        compte(app, "SELECT count(*) FROM notes WHERE deleted_at IS NULL").await,
        compte(app, "SELECT count(*) FROM files WHERE deleted_at IS NULL").await,
    )
}

async fn titres(app: &TestApp) -> Vec<String> {
    let ids: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM notes WHERE deleted_at IS NULL ORDER BY id")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    let mut titres = Vec::new();
    for id in ids {
        titres.push(app.note_text(id).await.0);
    }
    titres
}

/// La base refuse une écriture, comme un disque plein ; ou s'en remet.
async fn panne(app: &TestApp, sql: &'static str) {
    sqlx::query(sql).execute(&app.state.db).await.unwrap();
}

const PANNE_NOTES: &str =
    "CREATE TRIGGER panne BEFORE INSERT ON notes BEGIN SELECT RAISE(ABORT, 'panne'); END";
const PANNE_FICHIERS: &str =
    "CREATE TRIGGER panne BEFORE INSERT ON files BEGIN SELECT RAISE(ABORT, 'panne'); END";
const FIN_DE_PANNE: &str = "DROP TRIGGER panne";

#[tokio::test]
async fn un_md_envoye_du_site_devient_une_note_une_seule_fois() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let texte = b"# Plan\n<script>alert(1)</script><img src=x onerror=alert(1)>";
    let debut = alice
        .start_upload_in("Cours.markdown", texte.len(), ecole)
        .await;
    let premier = alice.put_site(&debut.body, texte, "").await;
    let dit = bilan(&premier);
    assert_eq!(dit["jours"], 30);
    assert_eq!(dit["raison"], Value::Null);
    assert_eq!(dit["garde"], false);
    assert_eq!(dit["lieu"], "École");
    let note = dit["note"].as_i64().unwrap();
    assert_eq!(app.note_text(note).await.0, "Cours");
    // Le même nettoyage que pour toute note.
    let page = alice.get(&format!("/notes/{note}")).await;
    assert_eq!(page.status, StatusCode::OK);
    for piege in [
        "<script>alert(1)",
        "<img src=x onerror",
        "<img src=\"x\" onerror",
    ] {
        assert!(!page.body.contains(piege), "{piege}");
    }

    // La réponse s'est perdue : la fin redemandée rend la même note.
    let encore = alice.put_site(&debut.body, texte, "").await;
    assert_eq!(bilan(&encore)["note"], note);
    assert_eq!(en_place(&app).await, (1, 0));

    // L'original ressorti de la corbeille n'en donne pas une seconde non plus.
    let id = premier.header("x-file-id").to_string();
    alice
        .post(&format!("/settings/trash/fichier/{id}/restore"), &[])
        .await;
    assert_eq!(en_place(&app).await, (1, 1));
    let encore = alice.put_site(&debut.body, texte, "").await;
    assert_eq!(bilan(&encore)["note"], note);
    assert_eq!(en_place(&app).await, (1, 1));

    // La note à la corbeille à son tour : « déjà reçu », rien n'est recréé.
    alice.post(&format!("/files/{id}/delete"), &[]).await;
    alice.post(&format!("/notes/{note}/delete"), &[]).await;
    let encore = alice.put_site(&debut.body, texte, "").await;
    assert_eq!(encore.status, StatusCode::GONE);
    assert_eq!(en_place(&app).await, (0, 0));
}

#[tokio::test]
async fn un_envoi_coupe_puis_repris_ou_double_ne_perd_ni_ne_double_rien() {
    let app = TestApp::new().await;
    let mut a = app.logged_in(ALICE).await;
    let mut b = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;

    // Coupé entre l'arrivée du fichier et la conversion : il est là, en fichier.
    let debut = a.start_upload_in("coupe.md", 4, ecole).await;
    let r = a.put_chunk(&debut.body, 0, b"abcd", true).await;
    assert_eq!(r.status, StatusCode::CREATED);
    assert_eq!(en_place(&app).await, (0, 1));
    let reprise = a.put_site(&debut.body, b"abcd", "").await;
    assert!(bilan(&reprise)["note"].is_i64());
    assert_eq!(en_place(&app).await, (1, 0));

    // La même fin, deux fois en même temps, plusieurs fois.
    for i in 0..5 {
        let debut = a.start_upload_in(&format!("double {i}.md"), 4, ecole).await;
        let (x, y) = tokio::join!(
            a.put_site(&debut.body, b"abcd", ""),
            b.put_site(&debut.body, b"abcd", "")
        );
        for r in [&x, &y] {
            assert!(
                matches!(
                    r.status,
                    StatusCode::CREATED | StatusCode::SERVICE_UNAVAILABLE
                ),
                "{} {}",
                r.status,
                r.body
            );
        }
        let fin = a.put_site(&debut.body, b"abcd", "").await;
        assert!(bilan(&fin)["note"].is_i64());
        assert_eq!(en_place(&app).await, (2 + i, 0));
    }

    // Deux envois différents du même nom en même temps : les deux restent.
    let un = a.start_upload_in("jumeau.md", 2, ecole).await;
    let deux = b.start_upload_in("Jumeau.md", 2, ecole).await;
    let (x, y) = tokio::join!(
        a.put_site(&un.body, b"un", ""),
        b.put_site(&deux.body, b"de", "")
    );
    assert_ne!(bilan(&x)["note"], bilan(&y)["note"]);
    let titres = titres(&app).await;
    let numerotes = titres.iter().filter(|t| t.ends_with(" (2)")).count();
    assert_eq!(numerotes, 1, "{titres:?}");
}

#[tokio::test]
async fn un_md_qui_ne_peut_pas_devenir_une_note_reste_un_fichier_et_le_dit() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    // Les tests plafonnent un envoi à 64 Ko : la taille est grossie en base.
    let debut = alice.start_upload_in("Livre.md", 2, ecole).await;
    alice.put_chunk(&debut.body, 0, b"ab", true).await;
    sqlx::query("UPDATE files SET size = 900000")
        .execute(&app.state.db)
        .await
        .unwrap();
    let r = alice.put_site(&debut.body, b"ab", "").await;
    let dit = bilan(&r);
    assert_eq!(
        (&dit["note"], &dit["raison"]),
        (&Value::Null, &json!("long"))
    );
    let page = alice
        .get(&format!("/e/ecole/files/{}", r.header("x-file-id")))
        .await;
    assert!(page.body.contains("Ce fichier reste un fichier"));
    assert!(
        page.body
            .contains("Il est trop long pour devenir une note (")
    );
    assert!(!page.body.contains("<span>Modifier</span>"));

    let r = deposer(&mut alice, "Vieux.md", &[0xff, 0xfe, b'a'], ecole, "").await;
    assert_eq!(bilan(&r)["raison"], "utf8");
    let page = alice
        .get(&format!("/e/ecole/files/{}", r.header("x-file-id")))
        .await;
    assert!(page.body.contains("est pas en UTF-8"));

    // La base refuse la note : le fichier est intact, et « Modifier » marche ensuite.
    panne(&app, PANNE_NOTES).await;
    let r = deposer(&mut alice, "Intact.md", b"# Garde", ecole, "").await;
    let dit = bilan(&r);
    assert_eq!(
        (&dit["note"], &dit["raison"]),
        (&Value::Null, &json!("autre"))
    );
    panne(&app, FIN_DE_PANNE).await;
    assert_eq!(en_place(&app).await, (0, 3));
    let fichier = format!("/e/ecole/files/{}", r.header("x-file-id"));
    let contenu = alice.get(&format!("{fichier}/download")).await;
    assert_eq!(contenu.body, "# Garde");
    let page = alice.get(&fichier).await;
    assert!(page.body.contains("<span>Modifier</span>"));
    assert!(!page.body.contains("Ce fichier reste un fichier"));

    // Partagé par un lien : la page dit quoi faire.
    sqlx::query(
        "INSERT INTO share_links (user_id, file_id, token_hash, created_at, expires_at)
         VALUES (?, ?, 'x', 0, 9999999999)",
    )
    .bind(app.user_id(ALICE).await)
    .bind(r.header("x-file-id").parse::<i64>().unwrap())
    .execute(&app.state.db)
    .await
    .unwrap();
    let page = alice.get(&fichier).await;
    assert!(page.body.contains("retire le lien pour le modifier ici"));
    assert!(!page.body.contains("<span>Modifier</span>"));

    // Un PDF n'a rien à dire, un fichier de Convertir reste un fichier.
    let r = deposer(&mut alice, "Sujet.pdf", b"%PDF-1.4", ecole, "").await;
    assert_eq!(bilan(&r)["raison"], Value::Null);
    let r = alice.upload_to_tools("Brouillon.md", b"# B").await;
    let page = alice
        .get(&format!("/files/{}", r.header("x-file-id")))
        .await;
    assert!(
        page.body
            .contains("garde-le dans un dossier pour le modifier ici")
    );
    assert_eq!(compte(&app, "SELECT count(*) FROM notes").await, 0);
}

#[tokio::test]
async fn l_api_garde_le_fichier_et_son_nom() {
    let app = TestApp::new().await;
    let t = token(&app, ALICE, "Test").await;
    for _ in 0..2 {
        let corps = json!({ "name": "plan.md", "size": 2, "space": "ecole" });
        let (_, debut) = app
            .api(Method::POST, "/api/v1/files/uploads", Some(corps), Some(&t))
            .await;
        let chemin = format!(
            "/api/v1/files/uploads/{}?offset=0&site=1",
            debut["upload"].as_str().unwrap()
        );
        let (status, _, fin) = app
            .api_bytes(Method::PUT, &chemin, Some(b"ab".to_vec()), Some(&t))
            .await;
        assert_eq!(status, StatusCode::CREATED);
        let fin: Value = serde_json::from_slice(&fin).unwrap();
        assert_eq!(fin["name"], "plan.md");
    }
    assert_eq!(en_place(&app).await, (0, 2));
}

#[tokio::test]
async fn meme_nom_la_question_puis_garder_ou_remplacer() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    assert!(
        question(&mut alice, &["TP VLAN.md", "x.pdf"], ecole)
            .await
            .is_none()
    );
    let premiere = bilan(&deposer(&mut alice, "TP VLAN.md", b"un", ecole, "").await);
    let ancienne = format!("note-{}", premiere["note"]);

    // Un fichier : la note « X » est le fichier « x.md ».
    let q = question(&mut alice, &["tp vlan.md"], ecole).await.unwrap();
    assert_eq!(q["doubles"], json!([{ "i": 0, "ancien": ancienne }]));
    let html = q["html"].as_str().unwrap();
    for texte in [
        "TP VLAN",
        "existe déjà dans",
        "C'est une note",
        "tp vlan (2)",
        "l'ancienne",
        "Ne pas envoyer",
    ] {
        assert!(html.contains(texte), "{texte} : {html}");
    }
    let rang = |valeur: &str| html.find(&format!("value=\"{valeur}\"")).unwrap();
    assert!(rang("garder") < rang("remplacer"), "le choix sûr d'abord");

    // Garder les deux.
    let r = deposer(&mut alice, "TP VLAN.md", b"deux", ecole, "").await;
    assert!(bilan(&r)["note"].is_i64());
    assert_eq!(titres(&app).await, ["TP VLAN", "TP VLAN (2)"]);

    // Remplacer : l'ancienne est à la corbeille, avec son texte.
    let suite = format!("&remplace={ancienne}");
    let r = deposer(&mut alice, "TP VLAN.md", b"trois", ecole, &suite).await;
    assert_eq!(bilan(&r)["garde"], false);
    assert_eq!(titres(&app).await, ["TP VLAN (2)", "TP VLAN"]);
    let partie = premiere["note"].as_i64().unwrap();
    assert_eq!(app.note_text(partie).await.1, "un");
    assert_eq!(compte(&app, JETEES).await, 1);

    // Un autre type de fichier, et un nom hostile échappé.
    let mechant = "<img src=x onerror=alert(1)>.pdf";
    let r = deposer(&mut alice, mechant, b"%PDF", ecole, "").await;
    let pdf = r.header("x-file-id").to_string();
    let q = question(&mut alice, &[mechant], ecole).await.unwrap();
    assert!(!q["html"].as_str().unwrap().contains("<img"), "{q}");
    assert_eq!(q["doubles"][0]["ancien"], format!("fichier-{pdf}"));

    // Un lot : une seule question, les autres comptés.
    let noms = ["neuf.txt", "tp vlan.markdown", mechant, "b.txt"];
    let q = question(&mut alice, &noms, ecole).await.unwrap();
    let html = q["html"].as_str().unwrap();
    assert_eq!(html.matches("<dialog").count(), 1);
    assert!(
        html.contains("2 des 4 fichiers existent déjà ici"),
        "{html}"
    );
    assert!(html.contains("Envoyer seulement les 2 nouveaux"));
    assert!(!html.contains("<img"));
    assert_eq!(q["doubles"][0]["i"], 1);
    assert_eq!(q["doubles"][1]["i"], 2);
}

#[tokio::test]
async fn remplacer_ne_jette_rien_si_le_nouveau_n_est_pas_enregistre() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let r = deposer(&mut alice, "Plan.md", b"ancien", ecole, "").await;
    let suite = format!("&remplace=note-{}", bilan(&r)["note"]);
    panne(&app, PANNE_FICHIERS).await;
    let r = deposer(&mut alice, "Plan.md", b"nouveau", ecole, &suite).await;
    assert!(r.status.is_server_error(), "{}", r.status);
    assert_eq!(en_place(&app).await, (1, 0), "l'ancienne est toujours là");
    panne(&app, FIN_DE_PANNE).await;
    assert_eq!(titres(&app).await, ["Plan"]);
}

#[tokio::test]
async fn remplacer_exige_les_droits_et_le_meme_nom_au_meme_endroit() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let perso = app.space_id(ALICE, "perso").await;
    let chez_bob = app.space_id(BOB, "perso").await;
    let r = deposer(&mut alice, "Secret.md", b"a", ecole, "").await;
    let note = bilan(&r)["note"].clone();
    let r = deposer(&mut alice, "Secret.pdf", b"a", ecole, "").await;
    let pdf = r.header("x-file-id").to_string();

    // Bob ne voit ni l'espace ni l'existence de quoi que ce soit.
    let demande = json!({ "noms": ["Secret.md"], "space": ecole, "folder": null });
    let r = bob.post_json("/files/memes-noms", &demande).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let noms = ["Secret.md", "Secret.pdf"];
    assert!(question(&mut bob, &noms, chez_bob).await.is_none());
    for (nom, suite) in [
        ("Secret.md", format!("&remplace=note-{note}")),
        ("Secret.pdf", format!("&remplace=fichier-{pdf}")),
        ("a.txt", "&remplace=espace-1".into()),
        ("b.txt", "&remplace=note-abc".into()),
    ] {
        let r = deposer(&mut bob, nom, b"b", chez_bob, &suite).await;
        assert_eq!(bilan(&r)["garde"], false, "rien n'est dit de chez Alice");
    }
    assert_eq!(compte(&app, JETEES).await, 0);

    // Alice elle-même : un autre nom, ou un autre endroit, ne part pas.
    let suite = format!("&remplace=note-{note}");
    let r = deposer(&mut alice, "Autre.md", b"x", ecole, &suite).await;
    assert_eq!(bilan(&r)["garde"], true);
    let r = deposer(&mut alice, "Secret.md", b"x", perso, &suite).await;
    assert_eq!(bilan(&r)["garde"], true);
    assert_eq!(compte(&app, JETEES).await, 0);

    // Membre, Bob voit la question, avec l'auteur.
    app.share_space(ALICE, "ecole", BOB).await;
    let q = question(&mut bob, &["secret.md"], ecole).await.unwrap();
    assert!(q["html"].as_str().unwrap().contains("écrite par"), "{q}");
    let q = question(&mut alice, &["secret.md"], ecole).await.unwrap();
    assert!(!q["html"].as_str().unwrap().contains("écrite par"));

    // L'espace quitté entre l'ouverture de l'envoi et sa fin : rien ne bouge.
    let debut = bob.start_upload_in("Secret.md", 1, ecole).await;
    assert_eq!(debut.status, StatusCode::CREATED);
    sqlx::query("DELETE FROM space_members WHERE user_id = ?")
        .bind(app.user_id(BOB).await)
        .execute(&app.state.db)
        .await
        .unwrap();
    let r = bob.put_site(&debut.body, b"b", &suite).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = bob.post_json("/files/memes-noms", &demande).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(compte(&app, JETEES).await, 0);

    // À la corbeille, un nom est libre et la question n'en parle plus.
    alice.post(&format!("/notes/{note}/delete"), &[]).await;
    assert_eq!(compte(&app, JETEES).await, 1);
    assert!(question(&mut alice, &["Secret.md"], ecole).await.is_none());
}

#[tokio::test]
async fn une_note_ouverte_ailleurs_n_est_pas_remplacee() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let bob = app.logged_in(BOB).await;
    app.share_space(ALICE, "ecole", BOB).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let r = deposer(&mut alice, "Plan.md", b"ancien", ecole, "").await;
    let note = bilan(&r)["note"].as_i64().unwrap();
    let addr = app.serve().await;
    let mut b = open(addr, &bob, note, None).await.unwrap();
    recv(&mut b).await;
    // Bob tape : rien n'est encore enregistré.
    let tape = json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "b" });
    send(&mut b, tape).await;

    let suite = format!("&remplace=note-{note}");
    let r = deposer(&mut alice, "Plan.md", b"nouveau", ecole, &suite).await;
    let dit = bilan(&r);
    assert_eq!(dit["garde"], true, "la page le dit");
    assert!(dit["note"].is_i64());
    assert_eq!(titres(&app).await, ["Plan", "Plan (2)"]);
}

/// Fichiers coupé, sa page montre encore les notes : l'envoi et la question,
/// eux, n'existent plus.
#[tokio::test]
async fn fichiers_coupe_ni_question_ni_envoi() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    deposer(&mut alice, "Plan.md", b"ancien", ecole, "").await;
    let debut = alice.start_upload_in("Plan.md", 1, ecole).await;
    alice.post("/settings/modules/files", &[]).await;
    assert_eq!(alice.get("/files").await.status, StatusCode::OK);

    let demande = json!({ "noms": ["Plan.md"], "space": ecole });
    let r = alice.post_json("/files/memes-noms", &demande).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = alice.put_site(&debut.body, b"b", "").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(titres(&app).await, ["Plan"]);
}
