//! « Donner accès à cette conversation » (src/messagerie/partage.rs) : la note et
//! le fichier d'un message s'ouvrent en lecture à qui peut lire ce message, tant
//! que son auteur peut encore les donner, et nulle part ailleurs dans Survol.

use std::sync::atomic::{AtomicU32, Ordering};

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::api_contenu::tool;
use crate::app_connexion::{remplir, routes};
use crate::common::{ALICE, BOB, Client, TestApp, TestResponse, between, token};
use crate::md_depose::deposer;
use crate::messagerie::{API, compter, corps, ecoles, envoyer, groupe, ouvrir, repondre};
use crate::messagerie_cartes::{Cas, cartes, cas, demander};
use crate::messagerie_perso::{CARO, executer, navigateur};
use crate::notes_direct::note_in;
use crate::organisations::{A1, A2, B1};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nune photo de vacances";
const TEXTE: &str = "# Programme\n\nzqtexte ![plan](/files/1/raw) [le devis](/files/1)";

/// Un groupe d'Alice, Bob et Caro. Dans Entreprise, à Alice seule : une note et
/// une image avec sa vignette, dont `message` porte les deux liens.
struct Pret {
    c: Cas,
    note: i64,
    fichier: i64,
    message: i64,
}

fn lien(app: &TestApp, chemin: &str) -> String {
    format!("{}{chemin}", app.state.config.base_url)
}

async fn ecrire(qui: &mut Client, conversation: i64, texte: &str) -> i64 {
    static CLE: AtomicU32 = AtomicU32::new(0);
    let cle = format!("cle-acces-{}", CLE.fetch_add(1, Ordering::Relaxed));
    let r = envoyer(qui, conversation, texte, &cle).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    corps(&r)["id"].as_i64().unwrap()
}

/// Une image déposée par `qui`, sa vignette faite.
async fn image(app: &TestApp, qui: &mut Client, espace: i64) -> i64 {
    let r = deposer(qui, "plage.png", PNG, espace, "").await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let id: i64 = r.header("x-file-id").parse().unwrap();
    let cle: String = sqlx::query_scalar(
        "UPDATE files SET thumb = 1, preview = 1 WHERE id = ? RETURNING storage_key",
    )
    .bind(id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let contenu = app
        .stored_files()
        .into_iter()
        .find(|f| f.file_name().is_some_and(|n| n == cle.as_str()))
        .unwrap();
    std::fs::write(contenu.with_extension("thumb.jpg"), b"zqvignette").unwrap();
    std::fs::write(contenu.with_extension("preview.jpg"), b"zqapercu").unwrap();
    id
}

async fn pret() -> Pret {
    let mut c = cas().await;
    let espace = c.app.space_id(ALICE, "entreprise").await;
    let note = note_in(&c.app, ALICE, "entreprise", TEXTE).await;
    let fichier = image(&c.app, &mut c.alice, espace).await;
    let texte = format!(
        "Voici {} et {}",
        lien(&c.app, &format!("/notes/{note}")),
        lien(&c.app, &format!("/files/{fichier}"))
    );
    let message = ecrire(&mut c.alice, c.groupe, &texte).await;
    Pret {
        c,
        note,
        fichier,
        message,
    }
}

/// [`pret`], les deux accès donnés.
async fn donne() -> Pret {
    let mut p = pret().await;
    for chemin in [
        format!("/notes/{}", p.note),
        format!("/files/{}", p.fichier),
    ] {
        assert_eq!(
            donner(&mut p.c.alice, p.message, &chemin).await,
            StatusCode::NO_CONTENT
        );
    }
    p
}

async fn donner(qui: &mut Client, message: i64, lien: &str) -> StatusCode {
    qui.post_json(
        &format!("{API}/messages/{message}/access"),
        &json!({ "link": lien }),
    )
    .await
    .status
}

async fn retirer(qui: &mut Client, message: i64, lien: &str) -> StatusCode {
    qui.post_json(
        &format!("{API}/messages/{message}/access/remove"),
        &json!({ "link": lien }),
    )
    .await
    .status
}

async fn lignes(app: &TestApp) -> i64 {
    compter(app, "SELECT count(*) FROM message_acces").await
}

/// Lit-il la note, par sa carte et sa page ? Jamais l'une sans l'autre.
async fn lit_la_note(qui: &mut Client, note: i64) -> bool {
    let page = qui.get(&format!("/messages/acces/notes/{note}")).await;
    let carte = cartes(qui, &format!("/notes/{note}")).await[0].clone();
    let ouvert = page.status == StatusCode::OK;
    assert!(
        ouvert || page.status == StatusCode::NOT_FOUND,
        "{}",
        page.status
    );
    let par_acces = carte["href"] == format!("/messages/acces/notes/{note}");
    assert_eq!(ouvert, par_acces, "{carte}");
    ouvert
}

/// Lit-il le fichier : carte, page, image du fil, original, téléchargement ?
async fn lit_le_fichier(qui: &mut Client, fichier: i64) -> bool {
    let carte = cartes(qui, &format!("/files/{fichier}")).await[0].clone();
    let ouvert = carte["href"] == format!("/messages/acces/files/{fichier}");
    let attendu = if ouvert {
        StatusCode::OK
    } else {
        StatusCode::NOT_FOUND
    };
    for suite in ["", "/image", "/raw", "/download"] {
        let r = qui
            .get(&format!("/messages/acces/files/{fichier}{suite}"))
            .await;
        assert_eq!(r.status, attendu, "{suite}");
    }
    ouvert
}

async fn lit(qui: &mut Client, note: i64, fichier: i64) -> bool {
    let (n, f) = (
        lit_la_note(qui, note).await,
        lit_le_fichier(qui, fichier).await,
    );
    assert_eq!(n, f, "la note et le fichier suivent la même règle");
    n
}

fn sans_trace(r: &TestResponse) {
    assert_eq!(r.header("cache-control"), "private, no-store");
}

#[tokio::test]
async fn l_acces_donne_ouvre_en_lecture_et_rien_de_plus_dans_la_page() {
    let mut p = pret().await;
    let (note, fichier) = (p.note, p.fichier);
    let liens = format!("/notes/{note} /files/{fichier}");
    // Avant l'envoi, Alice apprend qu'elle peut donner accès ; une carte pour
    // lire n'en dit rien.
    let r = demander(
        &mut p.c.alice,
        &format!("/conversations/{}", p.c.groupe),
        &liens,
    )
    .await;
    for carte in corps(&r)["cards"].as_array().unwrap() {
        assert_eq!(carte["can_give"], true, "{carte}");
        assert_eq!(carte["cannot_open"].as_array().unwrap().len(), 2);
    }
    assert!(cartes(&mut p.c.alice, &liens).await[0]["can_give"].is_null());
    // Le lien seul n'ouvre rien.
    assert!(!lit(&mut p.c.caro, note, fichier).await);

    // Par le chemin court ou par l'adresse entière ; deux fois, une seule ligne.
    let entier = lien(&p.c.app, &format!("/files/{fichier}"));
    for l in [format!("/notes/{note}"), entier.clone(), entier] {
        assert_eq!(
            donner(&mut p.c.alice, p.message, &l).await,
            StatusCode::NO_CONTENT
        );
    }
    assert_eq!(lignes(&p.c.app).await, 2);
    assert!(lit(&mut p.c.caro, note, fichier).await);
    assert!(lit(&mut p.c.bob, note, fichier).await);
    // Alice garde ses cartes ordinaires.
    let siennes = cartes(&mut p.c.alice, &liens).await;
    assert_eq!(siennes[0]["href"], format!("/notes/{note}"));
    // Ce que Caro a reçu ne se donne pas plus loin.
    let r = demander(
        &mut p.c.caro,
        &format!("/conversations/{}", p.c.groupe),
        &liens,
    )
    .await;
    assert_eq!(corps(&r)["cards"], json!([null, null]));

    let vues = cartes(&mut p.c.caro, &liens).await;
    assert_eq!(
        vues[0],
        json!({ "kind": "note", "title": "Projet", "space": null,
                "href": format!("/messages/acces/notes/{note}") })
    );
    assert_eq!(
        vues[1],
        json!({ "kind": "file", "title": "plage.png", "space": null, "size": PNG.len(), "thumb": true,
                "href": format!("/messages/acces/files/{fichier}") })
    );

    let page = p.c.caro.get(&format!("/messages/acces/notes/{note}")).await;
    sans_trace(&page);
    assert!(page.body.contains("zqtexte") && page.body.contains("Projet"));
    assert!(page.body.contains("[Image non partagée]") && page.body.contains("le devis"));
    // Le contenu seulement : la barre porte les espaces de Caro, dont le sien, « Entreprise ».
    let contenu = between(&page.body, "<main", "</main>").expect("contenu");
    assert!(!contenu.contains("/files/1/raw"));
    assert!(!contenu.contains("Entreprise"));
    assert!(
        !page.body.contains(&format!("\"/notes/{note}")),
        "aucune action de la page ordinaire"
    );

    let page =
        p.c.caro
            .get(&format!("/messages/acces/files/{fichier}"))
            .await;
    sans_trace(&page);
    assert!(page.body.contains("plage.png") && page.body.contains("Télécharger"));
    assert!(
        page.body
            .contains(&format!("src=\"/messages/acces/files/{fichier}/raw\""))
    );
    let contenu = between(&page.body, "<main", "</main>").expect("contenu");
    assert!(!contenu.contains("Entreprise"));
    assert!(!page.body.contains(&format!("\"/files/{fichier}")));
    for (suite, genre, contenu) in [
        ("image", "image/jpeg", b"zqvignette".as_slice()),
        ("raw", "image/png", PNG),
        ("download", "application/octet-stream", PNG),
    ] {
        let r =
            p.c.caro
                .get(&format!("/messages/acces/files/{fichier}/{suite}"))
                .await;
        sans_trace(&r);
        assert_eq!((r.header("content-type"), &r.bytes[..]), (genre, contenu));
        assert_eq!(
            r.header("content-security-policy"),
            "default-src 'none'; sandbox"
        );
    }
    // Une partie, une partie impossible : rien ne reste non plus. Un refus est
    // la page « introuvable » de tout le site, qui ne dit rien du fichier.
    for (id, partie, statut) in [
        (fichier, "bytes=0-3", StatusCode::PARTIAL_CONTENT),
        (fichier, "bytes=9999-", StatusCode::RANGE_NOT_SATISFIABLE),
        (999_999, "bytes=0-3", StatusCode::NOT_FOUND),
    ] {
        let r =
            p.c.caro
                .get_range(&format!("/messages/acces/files/{id}/raw"), partie)
                .await;
        assert_eq!(r.status, statut);
        if statut == StatusCode::NOT_FOUND {
            assert!(
                r.body.contains("Cette page n'existe pas, ou plus.")
                    || r.body.contains("Cette page n&#39;existe pas, ou plus.")
            );
        } else {
            sans_trace(&r);
        }
    }
    // La page ordinaire d'un membre garde ses durées.
    let r = p.c.alice.get(&format!("/files/{fichier}/raw")).await;
    assert_eq!(r.header("cache-control"), "private, max-age=3600");
    let r = p.c.alice.get(&format!("/files/{fichier}/thumb")).await;
    assert_eq!(r.header("cache-control"), "private, max-age=86400");

    // Sans vignette, ou d'un type qui ne s'affiche pas : télécharger seulement.
    executer(
        &p.c.app,
        "UPDATE files SET thumb = 0, mime = 'image/svg+xml'",
    )
    .await;
    for (suite, statut) in [
        ("", StatusCode::OK),
        ("/image", StatusCode::NOT_FOUND),
        ("/raw", StatusCode::NOT_FOUND),
        ("/download", StatusCode::OK),
    ] {
        let r =
            p.c.caro
                .get(&format!("/messages/acces/files/{fichier}{suite}"))
                .await;
        assert_eq!(r.status, statut, "{suite}");
        assert!(!r.body.contains("/raw\""));
    }
    // Sans session : la page de connexion.
    let r =
        p.c.app
            .client()
            .get(&format!("/messages/acces/notes/{note}"))
            .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
}

/// Toutes les adresses de la note et du fichier, lues dans les sources : pour
/// Caro, les mêmes réponses que pour un numéro qui n'existe pas.
#[tokio::test]
async fn les_adresses_ordinaires_restent_introuvables() {
    let mut p = donne().await;
    let caro = &mut p.c.caro;
    let mut vues = 0;
    for (chemin, methodes) in routes(include_str!("../../src/lib.rs")) {
        let id = match chemin.split('/').nth(1) {
            Some("files") if chemin.starts_with("/files/{") => p.fichier,
            Some("notes") if chemin.starts_with("/notes/{") => p.note,
            _ => continue,
        };
        for methode in methodes {
            let mut statuts = Vec::new();
            for id in [id, 999_999] {
                let adresse = remplir(&chemin, &id.to_string());
                let r = match methode {
                    Method::GET => caro.get(&adresse).await,
                    Method::POST => caro.post(&adresse, &[]).await,
                    _ => caro.json(methode.clone(), &adresse, &json!({})).await,
                };
                assert!(!r.body.contains("zqtexte") && !r.body.contains("plage.png"));
                statuts.push(r.status);
            }
            assert_eq!(statuts[0], statuts[1], "{methode} {chemin}");
            assert!(!statuts[0].is_success(), "{methode} {chemin}");
            vues += 1;
        }
    }
    assert!(vues > 25, "{vues}");
    // Les plus parlantes, avec un vrai corps.
    for (adresse, corps) in [
        (format!("/files/{}/share", p.fichier), vec![("duree", "24")]),
        (format!("/files/{}/copier", p.fichier), vec![]),
        (
            format!("/files/{}/rename", p.fichier),
            vec![("name", "a.png")],
        ),
        (
            format!("/notes/{}", p.note),
            vec![("title", "a"), ("body_md", "b")],
        ),
        (format!("/notes/{}/delete", p.note), vec![]),
        (format!("/files/{}/delete", p.fichier), vec![]),
    ] {
        let r = caro.post(&adresse, &corps).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{adresse}");
    }
    for adresse in [
        format!("/notes/{}", p.note),
        format!("/files/{}", p.fichier),
        format!("/files/{}/raw", p.fichier),
        format!("/files/{}/thumb", p.fichier),
        format!("/files/{}/preview", p.fichier),
        format!("/files/{}/download", p.fichier),
    ] {
        assert_eq!(
            caro.get(&adresse).await.status,
            StatusCode::NOT_FOUND,
            "{adresse}"
        );
    }
    for liste in [
        "/cmd/recherche?q=zqtexte",
        "/cmd/recherche?q=plage",
        "/cmd/recherche?q=Projet",
        "/notes",
        "/files",
    ] {
        let r = caro.get(liste).await;
        assert!(!r.body.contains(&format!("/notes/{}\"", p.note)), "{liste}");
        assert!(!r.body.contains("plage.png"), "{liste}");
    }
    let zip = caro.get("/settings/donnees/export.zip").await;
    if let Some(entrees) = crate::export::read_zip(&zip.bytes) {
        for (nom, contenu) in &entrees {
            let texte = String::from_utf8_lossy(contenu);
            assert!(
                !nom.contains("plage") && !texte.contains("zqtexte"),
                "{nom}"
            );
        }
    }
    // API v1 et connecteur de Claude.
    let jeton = token(&p.c.app, CARO, "essai").await;
    for chemin in [
        format!("/api/v1/notes/{}", p.note),
        format!("/api/v1/files/{}", p.fichier),
        format!("/api/v1/files/{}/download", p.fichier),
    ] {
        let (statut, _) = p.c.app.api(Method::GET, &chemin, None, Some(&jeton)).await;
        assert_eq!(statut, StatusCode::NOT_FOUND, "{chemin}");
    }
    for (outil, id) in [("lire_note", p.note), ("lire_fichier", p.fichier)] {
        let r = tool(&p.c.app, &jeton, outil, json!({ "id": id })).await;
        assert_eq!(r["isError"], true, "{outil} : {r}");
    }
    // Rien de tout cela n'a changé la note ni fermé l'accès.
    assert_eq!(p.c.app.note_text(p.note).await.1, TEXTE);
    assert!(lit(caro, p.note, p.fichier).await);
}

/// Chaque condition de la règle, fausse à son tour, ferme tout ; redevenue
/// vraie, elle rouvre.
#[tokio::test]
async fn chaque_condition_ferme_a_elle_seule() {
    let mut p = donne().await;
    let (note, fichier, m, g) = (p.note, p.fichier, p.message, p.c.groupe);
    let alice = p.c.app.user_id(ALICE).await;
    let caro = p.c.app.user_id(CARO).await;
    let membre = |qui: i64, quoi: &str| {
        format!(
            "UPDATE conversation_membres SET {quoi} WHERE conversation_id = {g} AND user_id = {qui}"
        )
    };
    for (ferme, rouvre) in [
        (
            format!("UPDATE users SET suspended_at = 1 WHERE id = {alice}"),
            format!("UPDATE users SET suspended_at = NULL WHERE id = {alice}"),
        ),
        (
            format!("UPDATE users SET messages_retrait_le = 2 WHERE id = {alice}"),
            format!("UPDATE users SET messages_retrait_le = NULL WHERE id = {alice}"),
        ),
        (
            membre(alice, "etat = 'invite'"),
            membre(alice, "etat = 'actif'"),
        ),
        (
            membre(caro, "etat = 'invite'"),
            membre(caro, "etat = 'actif'"),
        ),
        // Arrivé après le message.
        (
            membre(alice, &format!("depuis_id = {m}")),
            membre(alice, "depuis_id = 0"),
        ),
        (
            membre(caro, &format!("depuis_id = {m}")),
            membre(caro, "depuis_id = 0"),
        ),
        (
            format!("UPDATE messages SET supprime_at = 1 WHERE id = {m}"),
            format!("UPDATE messages SET supprime_at = NULL WHERE id = {m}"),
        ),
        (
            format!(
                "INSERT INTO blocages (user_id, bloque_id, created_at) VALUES ({alice}, {caro}, 0)"
            ),
            "DELETE FROM blocages".into(),
        ),
        (
            format!(
                "INSERT INTO blocages (user_id, bloque_id, created_at) VALUES ({caro}, {alice}, 0)"
            ),
            "DELETE FROM blocages".into(),
        ),
    ] {
        executer(&p.c.app, &ferme).await;
        assert!(!lit(&mut p.c.caro, note, fichier).await, "{ferme}");
        // Un blocage ne ferme qu'entre les deux ; ce qui touche Caro, que pour Caro.
        let bob = ferme.contains("blocages") || ferme.contains(&format!("user_id = {caro}"));
        assert_eq!(lit(&mut p.c.bob, note, fichier).await, bob, "{ferme}");
        executer(&p.c.app, &rouvre).await;
        assert!(lit(&mut p.c.caro, note, fichier).await, "{rouvre}");
    }
    // Messagerie fermée chez le lecteur : la page aussi.
    executer(
        &p.c.app,
        &format!("UPDATE users SET messages_retrait_le = 2 WHERE id = {caro}"),
    )
    .await;
    for page in [format!("notes/{note}"), format!("files/{fichier}/download")] {
        let r = p.c.caro.get(&format!("/messages/acces/{page}")).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
    executer(
        &p.c.app,
        &format!("UPDATE users SET messages_retrait_le = NULL WHERE id = {caro}"),
    )
    .await;
    // Un fichier de Temporaire, ou venu du téléchargeur, ne se lit pas par là.
    for (ferme, rouvre) in [
        ("expires_at = 4000000000", "expires_at = NULL"),
        ("from_link = 1", "from_link = 0"),
    ] {
        executer(
            &p.c.app,
            &format!("UPDATE files SET {ferme} WHERE id = {fichier}"),
        )
        .await;
        assert!(!lit_le_fichier(&mut p.c.caro, fichier).await, "{ferme}");
        executer(
            &p.c.app,
            &format!("UPDATE files SET {rouvre} WHERE id = {fichier}"),
        )
        .await;
        assert!(lit_le_fichier(&mut p.c.caro, fichier).await);
    }
    // Outil éteint chez Caro : ses pages sont introuvables, celles-ci aussi.
    for outil in ["notes", "files"] {
        executer(
            &p.c.app,
            &format!(
                "INSERT INTO tool_grants (user_id, tool, granted_at) VALUES ({caro}, '{outil}', 0)"
            ),
        )
        .await;
        let ouvert = match outil {
            "notes" => lit_la_note(&mut p.c.caro, note).await,
            _ => lit_le_fichier(&mut p.c.caro, fichier).await,
        };
        assert!(!ouvert, "{outil}");
        executer(&p.c.app, "DELETE FROM tool_grants").await;
    }
    assert!(lit(&mut p.c.caro, note, fichier).await);
}

#[tokio::test]
async fn corbeille_rangement_effacement() {
    let mut p = donne().await;
    let (note, fichier) = (p.note, p.fichier);
    // Rangés dans un autre espace d'Alice : l'accès suit.
    let ecole = p.c.app.space_id(ALICE, "ecole").await;
    for table in ["notes", "files"] {
        executer(
            &p.c.app,
            &format!("UPDATE {table} SET space_id = {ecole} WHERE id IN ({note}, {fichier})"),
        )
        .await;
    }
    assert!(lit(&mut p.c.caro, note, fichier).await);
    // À la corbeille : fermé ; restaurés : rouvert.
    for (page, genre, id) in [("notes", "note", note), ("files", "fichier", fichier)] {
        let r = p.c.alice.post(&format!("/{page}/{id}/delete"), &[]).await;
        assert!(r.status.is_redirection(), "{} {}", r.status, r.body);
        let ouvert = match genre {
            "note" => lit_la_note(&mut p.c.caro, id).await,
            _ => lit_le_fichier(&mut p.c.caro, id).await,
        };
        assert!(!ouvert, "{genre}");
        // « Tout retirer » n'est pas proposé pendant ce temps.
        let nombre = format!("/messages/acces/{page}/{id}/messages");
        assert_eq!(p.c.alice.get(&nombre).await.status, StatusCode::NOT_FOUND);
        p.c.alice
            .post(&format!("/settings/trash/{genre}/{id}/restore"), &[])
            .await;
    }
    assert!(lit(&mut p.c.caro, note, fichier).await);
    // Effacés : plus de ligne, un numéro qui resservirait n'en hérite pas.
    executer(&p.c.app, &format!("DELETE FROM notes WHERE id = {note}")).await;
    executer(&p.c.app, &format!("DELETE FROM files WHERE id = {fichier}")).await;
    assert_eq!(lignes(&p.c.app).await, 0);
}

#[tokio::test]
async fn message_modifie_supprime_retire_ou_trop_vieux() {
    let mut p = donne().await;
    let (note, fichier, m) = (p.note, p.fichier, p.message);
    let message = format!("{API}/messages/{m}");
    // Modifié en gardant les liens : rien ne change ; sans l'un d'eux : fermé.
    let garde = format!(
        "Bis {} {}",
        lien(&p.c.app, &format!("/files/{fichier}")),
        lien(&p.c.app, &format!("/notes/{note}"))
    );
    let r =
        p.c.alice
            .json(Method::PATCH, &message, &json!({ "text": garde }))
            .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(lit(&mut p.c.caro, note, fichier).await);
    let sans_note = format!("Ter {}", lien(&p.c.app, &format!("/files/{fichier}")));
    p.c.alice
        .json(Method::PATCH, &message, &json!({ "text": sans_note }))
        .await;
    assert!(!lit_la_note(&mut p.c.caro, note).await);
    assert!(lit_le_fichier(&mut p.c.caro, fichier).await);
    // Le lien remis ne rouvre rien : il faut le donner de nouveau.
    p.c.alice
        .json(Method::PATCH, &message, &json!({ "text": garde }))
        .await;
    assert!(!lit_la_note(&mut p.c.caro, note).await);

    assert_eq!(p.c.alice.delete(&message).await.status, StatusCode::OK);
    assert_eq!(lignes(&p.c.app).await, 0);
    assert!(!lit(&mut p.c.caro, note, fichier).await);

    // Retiré après un signalement, puis à douze mois.
    for retrait in [true, false] {
        let m = ecrire(&mut p.c.alice, p.c.groupe, &garde).await;
        donner(&mut p.c.alice, m, &format!("/notes/{note}")).await;
        assert!(lit_la_note(&mut p.c.caro, note).await);
        if retrait {
            assert!(
                dashu::messagerie::retirer_signale(&p.c.app.state, m)
                    .await
                    .unwrap()
            );
        } else {
            let dans_un_an = dashu::time::now() + 366 * 86_400;
            dashu::messagerie::purger(&p.c.app.state.db, dans_un_an)
                .await
                .unwrap();
        }
        assert_eq!(lignes(&p.c.app).await, 0);
        assert!(!lit_la_note(&mut p.c.caro, note).await);
    }
}

#[tokio::test]
async fn departs_et_compte_supprime() {
    let mut p = donne().await;
    let (note, fichier, g) = (p.note, p.fichier, p.c.groupe);
    let quitter = format!("{API}/conversations/{g}/leave");
    // Caro part et revient : le message d'avant ne se lit plus.
    p.c.caro.post_json(&quitter, &json!({})).await;
    assert!(!lit(&mut p.c.caro, note, fichier).await);
    assert!(lit(&mut p.c.bob, note, fichier).await);
    let caro = p.c.app.user_id(CARO).await;
    let r =
        p.c.alice
            .post_json(
                &format!("{API}/conversations/{g}/members"),
                &json!({ "users": [caro] }),
            )
            .await;
    assert!(r.status.is_success(), "{}", r.body);
    repondre(&mut p.c.caro, g, true).await;
    assert!(!lit(&mut p.c.caro, note, fichier).await);
    // Alice part : fermé pour tous.
    p.c.alice.post_json(&quitter, &json!({})).await;
    assert!(!lit(&mut p.c.bob, note, fichier).await);

    // Le compte d'Alice disparaît, avec sa note et son fichier.
    let mut p = donne().await;
    assert!(lit(&mut p.c.bob, p.note, p.fichier).await);
    let alice = p.c.app.user_id(ALICE).await;
    executer(&p.c.app, &format!("DELETE FROM users WHERE id = {alice}")).await;
    assert_eq!(lignes(&p.c.app).await, 0);
    assert!(!lit(&mut p.c.bob, p.note, p.fichier).await);
}

/// Dans l'espace partagé École (à Alice, avec Bob) : seuls l'auteur de l'élément
/// et le propriétaire de l'espace donnent accès.
#[tokio::test]
async fn seuls_l_auteur_et_le_proprietaire_donnent() {
    let mut c = cas().await;
    let ecole = c.app.space_id(ALICE, "ecole").await;
    let de_bob: i64 = sqlx::query_scalar(
        "INSERT INTO notes (user_id, space_id, title, body_md, encrypted, created_at, updated_at)
         VALUES (?, ?, 'De Bob', 'zqbob', 0, 0, 0) RETURNING id",
    )
    .bind(c.app.user_id(BOB).await)
    .bind(ecole)
    .fetch_one(&c.app.state.db)
    .await
    .unwrap();
    c.app.seal_plain_notes().await;
    let (d_alice, de_bob_lien) = (c.liens[0].clone(), format!("/notes/{de_bob}"));
    let texte = format!(
        "Voir {} {}",
        lien(&c.app, &d_alice),
        lien(&c.app, &de_bob_lien)
    );

    // Bob voit la note d'Alice, sans pouvoir la donner ; la sienne, oui.
    let avant = demander(
        &mut c.bob,
        &format!("/conversations/{}", c.groupe),
        &format!("{d_alice} {de_bob_lien} {}", c.liens[2]),
    )
    .await;
    let peut: Vec<Value> = corps(&avant)["cards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|carte| carte["can_give"].clone())
        .collect();
    assert_eq!(peut, [false, true, false]);
    let m = ecrire(&mut c.bob, c.groupe, &texte).await;
    assert_eq!(donner(&mut c.bob, m, &d_alice).await, StatusCode::NOT_FOUND);
    assert_eq!(
        donner(&mut c.bob, m, &de_bob_lien).await,
        StatusCode::NO_CONTENT
    );
    assert!(lit_la_note(&mut c.caro, de_bob).await);
    assert!(!lit_la_note(&mut c.caro, c.note).await);

    // Le propriétaire de l'espace retire à tous le don fait par Bob.
    let (nombre, tout) = (
        format!("/messages/acces/notes/{de_bob}/messages"),
        format!("/messages/acces/notes/{de_bob}/retirer"),
    );
    assert_eq!(corps(&c.alice.get(&nombre).await), json!({ "count": 1 }));
    let r = c.alice.post(&tout, &[]).await;
    assert_eq!(
        (r.status, r.location()),
        (StatusCode::SEE_OTHER, de_bob_lien.as_str())
    );
    assert_eq!(lignes(&c.app).await, 0);
    assert!(!lit_la_note(&mut c.caro, de_bob).await);
    assert_eq!(
        donner(&mut c.bob, m, &de_bob_lien).await,
        StatusCode::NO_CONTENT
    );
    assert!(lit_la_note(&mut c.caro, de_bob).await);

    // Bob sort de l'espace : ce qu'il a donné se ferme, sa note y reste.
    let bob = c.app.user_id(BOB).await;
    executer(
        &c.app,
        &format!("DELETE FROM space_members WHERE space_id = {ecole} AND user_id = {bob}"),
    )
    .await;
    assert!(!lit_la_note(&mut c.caro, de_bob).await);

    // Le propriétaire donne la note d'un autre.
    let m = ecrire(&mut c.alice, c.groupe, &texte).await;
    assert_eq!(
        donner(&mut c.alice, m, &de_bob_lien).await,
        StatusCode::NO_CONTENT
    );
    assert!(lit_la_note(&mut c.caro, de_bob).await);
}

#[tokio::test]
async fn les_autres_dons_sont_introuvables() {
    let mut p = pret().await;
    let (note, fichier, m) = (
        format!("/notes/{}", p.note),
        format!("/files/{}", p.fichier),
        p.message,
    );
    let absent = format!("/notes/{}", p.c.note);
    for lien in [
        absent.as_str(),
        p.c.liens[2].as_str(),
        p.c.liens[3].as_str(),
        "/spaces/1",
        "/notes/999999",
        "https://autre.test/notes/1",
        "",
    ] {
        assert_eq!(
            donner(&mut p.c.alice, m, lien).await,
            StatusCode::NOT_FOUND,
            "{lien}"
        );
    }
    // Le message d'un autre, ou qui n'existe pas.
    let copie = format!("Moi aussi {}", lien(&p.c.app, &note));
    let de_caro = ecrire(&mut p.c.caro, p.c.groupe, &copie).await;
    for qui in [&mut p.c.caro, &mut p.c.bob] {
        assert_eq!(donner(qui, m, &note).await, StatusCode::NOT_FOUND);
    }
    for message in [de_caro, 999_999] {
        assert_eq!(
            donner(&mut p.c.alice, message, &note).await,
            StatusCode::NOT_FOUND
        );
    }
    // Caro a écrit le lien, sans avoir la note.
    assert_eq!(
        donner(&mut p.c.caro, de_caro, &note).await,
        StatusCode::NOT_FOUND
    );
    for etat in [
        "expires_at = 4000000000",
        "from_link = 1, expires_at = NULL",
    ] {
        executer(
            &p.c.app,
            &format!("UPDATE files SET {etat} WHERE id = {}", p.fichier),
        )
        .await;
        assert_eq!(
            donner(&mut p.c.alice, m, &fichier).await,
            StatusCode::NOT_FOUND,
            "{etat}"
        );
        let avant = demander(
            &mut p.c.alice,
            &format!("/conversations/{}", p.c.groupe),
            &fichier,
        )
        .await;
        assert_eq!(corps(&avant)["cards"][0]["can_give"], false);
    }
    assert_eq!(lignes(&p.c.app).await, 0);
    // Le message supprimé ne donne plus rien.
    p.c.alice.delete(&format!("{API}/messages/{m}")).await;
    assert_eq!(
        donner(&mut p.c.alice, m, &note).await,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn voir_et_retirer_ses_acces_meme_en_lecture_seule() {
    let mut p = donne().await;
    let (note, fichier, m) = (p.note, p.fichier, p.message);
    let (lien_note, lien_fichier) = (format!("/notes/{note}"), format!("/files/{fichier}"));
    let donnes = format!("{API}/conversations/{}/access", p.c.groupe);
    let vus = corps(&p.c.alice.get(&donnes).await);
    assert_eq!(vus["given"].as_array().unwrap().len(), 1);
    assert_eq!(vus["given"][0]["message"], m);
    let mut liens: Vec<&str> = vus["given"][0]["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l.as_str().unwrap())
        .collect();
    liens.sort_unstable();
    assert_eq!(liens, [lien_fichier.as_str(), lien_note.as_str()]);
    // Les autres n'apprennent pas qui a donné, ni ne retirent.
    assert_eq!(corps(&p.c.caro.get(&donnes).await), json!({ "given": [] }));
    assert_eq!(
        retirer(&mut p.c.caro, m, &lien_note).await,
        StatusCode::NOT_FOUND
    );
    for (page, id) in [("notes", note), ("files", fichier)] {
        let nombre = format!("/messages/acces/{page}/{id}/messages");
        let tout = format!("/messages/acces/{page}/{id}/retirer");
        assert_eq!(corps(&p.c.alice.get(&nombre).await), json!({ "count": 1 }));
        for qui in [&mut p.c.bob, &mut p.c.caro] {
            assert_eq!(qui.get(&nombre).await.status, StatusCode::NOT_FOUND);
            assert_eq!(qui.post(&tout, &[]).await.status, StatusCode::NOT_FOUND);
        }
    }
    assert!(lit(&mut p.c.caro, note, fichier).await);

    // Alice en lecture seule, hors du groupe, Messages fermé : elle retire
    // encore, sans pouvoir donner.
    let app = p.c.app.avec_paiement().await;
    let mut alice = navigateur(&app, ALICE).await;
    let mut caro = navigateur(&app, CARO).await;
    executer(
        &app,
        &format!("UPDATE users SET essai_jusqu_au = 1 WHERE email = '{ALICE}'"),
    )
    .await;
    let refus = donner(&mut alice, m, &lien_note).await;
    assert_eq!(refus, StatusCode::FORBIDDEN);
    assert_eq!(
        retirer(&mut alice, m, &lien_note).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        retirer(&mut alice, m, &lien_note).await,
        StatusCode::NO_CONTENT
    );
    assert!(!lit_la_note(&mut caro, note).await);
    assert!(lit_le_fichier(&mut caro, fichier).await);
    assert_eq!(donner(&mut alice, m, &lien_note).await, refus);
    assert_eq!(lignes(&app).await, 1);
    executer(
        &app,
        &format!("UPDATE users SET messages_retrait_le = 2 WHERE email = '{ALICE}'"),
    )
    .await;
    let r = alice
        .post(&format!("/messages/acces/files/{fichier}/retirer"), &[])
        .await;
    assert_eq!(
        (r.status, r.location()),
        (StatusCode::SEE_OTHER, lien_fichier.as_str())
    );
    assert_eq!(lignes(&app).await, 0);
}

/// Ce qu'un autre membre ajoute à la note donnée ne s'ouvre pas avec elle.
#[tokio::test]
async fn une_image_ajoutee_a_la_note_ne_s_ouvre_pas() {
    let mut p = donne().await;
    let espace = p.c.app.space_id(ALICE, "entreprise").await;
    let autre = image(&p.c.app, &mut p.c.alice, espace).await;
    let r = p
        .c
        .alice
        .post(
            &format!("/notes/{}", p.note),
            &[
                ("title", "Projet"),
                ("body_md", &format!("zqneuf ![x](/files/{autre}/raw) <img src=\"/files/{autre}/thumb\"> [doc](/files/{autre})")),
            ],
        )
        .await;
    assert!(!r.status.is_client_error(), "{}", r.body);
    let page =
        p.c.caro
            .get(&format!("/messages/acces/notes/{}", p.note))
            .await;
    assert!(
        page.body.contains("zqneuf"),
        "l'accès suit le texte d'aujourd'hui"
    );
    assert!(
        !page.body.contains(&format!("/files/{autre}/")),
        "{}",
        page.body
    );
    assert!(!lit_le_fichier(&mut p.c.caro, autre).await);
    for suite in ["", "/raw", "/thumb", "/download"] {
        let r = p.c.caro.get(&format!("/files/{autre}{suite}")).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{suite}");
    }
}

/// Dans une école, la même règle ; l'autre école n'a rien, et une école qui
/// ferme Messages ferme aussi ces accès.
#[tokio::test]
async fn dans_une_ecole_et_jamais_dans_l_autre() {
    let app = ecoles().await;
    let (mut aline, mut bruno) = (ouvrir(&app, A1).await, ouvrir(&app, A2).await);
    let mut zoe = ouvrir(&app, B1).await;
    let g = groupe(&app, &mut aline, "Projet", &[A2]).await;
    repondre(&mut bruno, g, true).await;
    let note = note_in(&app, A1, "perso", "zqtexte").await;
    let chemin = format!("/notes/{note}");
    let m = ecrire(&mut aline, g, &format!("Lis {}", lien(&app, &chemin))).await;
    assert_eq!(donner(&mut aline, m, &chemin).await, StatusCode::NO_CONTENT);
    assert!(lit_la_note(&mut bruno, note).await);
    assert!(!lit_la_note(&mut zoe, note).await);
    executer(&app, "UPDATE organisations SET messagerie_ouverte = 0").await;
    let page = format!("/messages/acces/notes/{note}");
    assert_eq!(bruno.get(&page).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn l_export_dit_les_acces_donnes() {
    let mut p = donne().await;
    ecrire(&mut p.c.alice, p.c.groupe, "sans lien").await;
    let zip = p.c.alice.get("/settings/donnees/export.zip").await;
    if let Some(entrees) = crate::export::read_zip(&zip.bytes) {
        let csv = String::from_utf8(entrees["messages.csv"].clone()).unwrap();
        assert!(
            csv.starts_with("\u{feff}conversation;date;message;accès donné\r\n"),
            "{csv}"
        );
        assert!(
            csv.contains(&format!(";/notes/{} /files/{}\r\n", p.note, p.fichier)),
            "{csv}"
        );
        assert!(csv.contains(";sans lien;\r\n"), "{csv}");
    }
}
