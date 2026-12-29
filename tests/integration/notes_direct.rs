//! Notes en temps réel (SPEC, « Notes en temps réel ») : le canal WebSocket
//! `/notes/{id}/live`, sur un vrai serveur local. Le serveur arbitre les
//! étapes de ProseMirror sans les lire : les tests en envoient de fausses,
//! seules comptent leur numérotation et leur diffusion.

use std::net::SocketAddr;
use std::time::Duration;

use crate::common::{ALICE, API_TOKEN, BOB, Client, PASSWORD, TestApp, between};
use axum::http::{Method, StatusCode};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

pub(crate) type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Ouvre le canal d'une note avec les cookies de `client`. `origin` : l'en-tête
/// `Origin` (celui du serveur par défaut). Une poignée de main refusée rend
/// son statut HTTP.
pub(crate) async fn open(
    addr: SocketAddr,
    client: &Client,
    note: i64,
    origin: Option<&str>,
) -> Result<Ws, StatusCode> {
    open_avec(addr, client, note, origin, "").await
}

/// La même, telle que l'ouvre la page d'aujourd'hui : elle sait mettre en place un
/// texte écrit ailleurs.
async fn open_page(addr: SocketAddr, client: &Client, note: i64) -> Ws {
    open_avec(addr, client, note, None, "?photos=1&textes=1")
        .await
        .unwrap()
}

async fn open_avec(
    addr: SocketAddr,
    client: &Client,
    note: i64,
    origin: Option<&str>,
    capacites: &str,
) -> Result<Ws, StatusCode> {
    let mut request = format!("ws://{addr}/notes/{note}/live{capacites}")
        .into_client_request()
        .unwrap();
    let headers = request.headers_mut();
    let cookies = client.cookie_header();
    if !cookies.is_empty() {
        headers.insert("cookie", cookies.parse().unwrap());
    }
    let own = format!("http://{addr}");
    if let Some(origin) = origin.or(Some(own.as_str())).filter(|o| !o.is_empty()) {
        headers.insert("origin", origin.parse().unwrap());
    }
    match tokio_tungstenite::connect_async(request).await {
        Ok((ws, _)) => Ok(ws),
        Err(tungstenite::Error::Http(response)) => {
            Err(StatusCode::from_u16(response.status().as_u16()).unwrap())
        }
        Err(other) => panic!("connexion : {other}"),
    }
}

/// Prochain message JSON (les signes de vie sont sautés). `Null` si le canal
/// se ferme ; échec au bout de 3 secondes.
pub(crate) async fn recv(ws: &mut Ws) -> Value {
    loop {
        let next = tokio::time::timeout(Duration::from_secs(3), ws.next())
            .await
            .expect("aucun message reçu");
        match next {
            Some(Ok(Message::Text(text))) => return serde_json::from_str(&text).unwrap(),
            Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return Value::Null,
            Some(Ok(_)) => continue,
        }
    }
}

/// Prochain message d'un type donné (les autres, comme `peers`, sont sautés).
pub(crate) async fn recv_type(ws: &mut Ws, kind: &str) -> Value {
    loop {
        let message = recv(ws).await;
        if message.is_null() || message["type"] == kind {
            return message;
        }
    }
}

/// Rien ne doit arriver (hors `peers`) pendant un court instant.
async fn silent(ws: &mut Ws) {
    let wait = tokio::time::timeout(Duration::from_millis(300), async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Text(text))) => {
                    let message: Value = serde_json::from_str(&text).unwrap();
                    if message["type"] != "peers" {
                        return message;
                    }
                }
                Some(Ok(_)) => continue,
                _ => return Value::Null,
            }
        }
    })
    .await;
    if let Ok(message) = wait {
        panic!("message inattendu : {message}");
    }
}

pub(crate) async fn send(ws: &mut Ws, message: Value) {
    ws.send(Message::Text(message.to_string().into()))
        .await
        .unwrap();
}

/// Une fausse étape ProseMirror (le serveur ne la lit pas).
pub(crate) fn step(n: usize) -> Value {
    json!({ "stepType": "replace", "from": n, "to": n, "slice": { "content": [] } })
}

/// Une note dans l'espace `slug` de `owner`.
pub(crate) async fn note_in(app: &TestApp, owner: &str, slug: &str, body: &str) -> i64 {
    let user = app.user_id(owner).await;
    let space = app.space_id(owner, slug).await;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO notes (user_id, space_id, title, body_md, encrypted, created_at, updated_at)
         VALUES (?, ?, 'Projet', ?, 0, 0, 0) RETURNING id",
    )
    .bind(user)
    .bind(space)
    .bind(body)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    app.seal_plain_notes().await;
    id
}

async fn note_row(app: &TestApp, id: i64) -> (String, String, i64) {
    let revision: i64 = sqlx::query_scalar("SELECT revision FROM notes WHERE id = ?")
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let (title, body) = app.note_text(id).await;
    (title, body, revision)
}

/// Alice et Bob connectés, École d'Alice partagée avec Bob, une note dedans.
async fn setup() -> (TestApp, SocketAddr, Client, Client, i64) {
    let app = TestApp::new().await;
    let alice = app.logged_in(ALICE).await;
    let bob = app.logged_in(BOB).await;
    app.share_space(ALICE, "ecole", BOB).await;
    let note = note_in(&app, ALICE, "ecole", "Bonjour").await;
    let addr = app.serve().await;
    (app, addr, alice, bob, note)
}

#[tokio::test]
async fn refus_sans_session_d_une_autre_origine_ou_sans_acces() {
    let (app, addr, alice, bob, note) = setup().await;

    let anonymous = app.client();
    let refused = open(addr, &anonymous, note, None).await.err();
    assert!(
        matches!(
            refused,
            Some(StatusCode::SEE_OTHER | StatusCode::UNAUTHORIZED)
        ),
        "sans session : {refused:?}"
    );

    // Une page d'un autre site, ou sans en-tête Origin.
    assert_eq!(
        open(addr, &alice, note, Some("https://dashu.dev"))
            .await
            .err(),
        Some(StatusCode::FORBIDDEN)
    );
    assert_eq!(
        open(addr, &alice, note, Some("")).await.err(),
        Some(StatusCode::FORBIDDEN)
    );

    // Une note d'Entreprise (non partagé) : Bob n'y a pas accès.
    let private = note_in(&app, ALICE, "entreprise", "Secret").await;
    assert_eq!(
        open(addr, &bob, private, None).await.err(),
        Some(StatusCode::NOT_FOUND)
    );
    assert!(open(addr, &alice, private, None).await.is_ok());
}

#[tokio::test]
async fn les_etapes_sont_numerotees_et_diffusees() {
    let (_app, addr, alice, bob, note) = setup().await;

    let mut a = open(addr, &alice, note, None).await.unwrap();
    let init = recv(&mut a).await;
    assert_eq!(init["type"], "init");
    assert_eq!(init["version"], 0);
    assert_eq!(init["doc"], "Bonjour");
    assert_eq!(init["title"], "Projet");

    let mut b = open(addr, &bob, note, None).await.unwrap();
    assert_eq!(recv(&mut b).await["version"], 0);
    // Alice apprend que Bob est là.
    let peers = recv_type(&mut a, "peers").await;
    assert_eq!(peers["peers"].as_array().unwrap().len(), 2);

    // Alice envoie deux étapes : tout le monde les reçoit, elle comprise
    // (c'est sa confirmation).
    send(
        &mut a,
        json!({ "type": "steps", "version": 0, "steps": [step(1), step(2)], "clientID": "a" }),
    )
    .await;
    for ws in [&mut a, &mut b] {
        let steps = recv_type(ws, "steps").await;
        assert_eq!(steps["from"], 0);
        assert_eq!(steps["steps"], json!([step(1), step(2)]));
        assert_eq!(steps["clientIDs"], json!(["a", "a"]));
    }

    // Bob envoie sur la version 0, dépassée : ignoré.
    send(
        &mut b,
        json!({ "type": "steps", "version": 0, "steps": [step(9)], "clientID": "b" }),
    )
    .await;
    silent(&mut a).await;

    // Recalé sur la version 2, il passe.
    send(
        &mut b,
        json!({ "type": "steps", "version": 2, "steps": [step(3)], "clientID": "b" }),
    )
    .await;
    let steps = recv_type(&mut a, "steps").await;
    assert_eq!(steps["from"], 2);
    assert_eq!(steps["clientIDs"], json!(["b"]));

    // Une page qui arrive maintenant reçoit tout depuis la version 0.
    let mut late = open(addr, &alice, note, None).await.unwrap();
    let init = recv(&mut late).await;
    assert_eq!(init["version"], 3);
    assert_eq!(init["doc"], "Bonjour");
    assert_eq!(init["steps"], json!([step(1), step(2), step(3)]));
    assert_eq!(init["clientIDs"], json!(["a", "a", "b"]));
}

#[tokio::test]
async fn seule_la_derniere_version_est_enregistree() {
    let (app, addr, alice, bob, note) = setup().await;
    let (_, _, revision) = note_row(&app, note).await;
    let mut a = open(addr, &alice, note, None).await.unwrap();
    recv(&mut a).await;
    let mut b = open(addr, &bob, note, None).await.unwrap();
    recv(&mut b).await;

    send(
        &mut a,
        json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "a" }),
    )
    .await;
    recv_type(&mut a, "steps").await;
    recv_type(&mut b, "steps").await;

    // Le Markdown de la version 0 n'est plus le dernier : ignoré.
    send(
        &mut b,
        json!({ "type": "save", "version": 0, "doc": "Vieux", "title": "Vieux" }),
    )
    .await;
    silent(&mut a).await;
    assert_eq!(note_row(&app, note).await.1, "Bonjour");

    // Celui de la version 1 est écrit, et tout le monde le sait.
    send(
        &mut a,
        json!({ "type": "save", "version": 1, "doc": "Bonjour !\r\n", "title": "  Projet BTS " }),
    )
    .await;
    for ws in [&mut a, &mut b] {
        let saved = recv_type(ws, "saved").await;
        assert_eq!(saved["version"], 1);
        assert_eq!(saved["revision"], revision + 1);
    }
    assert_eq!(
        note_row(&app, note).await,
        ("Projet BTS".into(), "Bonjour !\n".into(), revision + 1)
    );

    // En quittant la page : les dernières étapes et le Markdown obtenu, en
    // un seul message.
    send(
        &mut b,
        json!({ "type": "steps", "version": 1, "steps": [step(2)], "clientID": "b",
                "doc": "Bonjour à tous", "title": "Projet BTS" }),
    )
    .await;
    let saved = recv_type(&mut a, "saved").await;
    assert_eq!(saved["version"], 2);
    assert_eq!(note_row(&app, note).await.1, "Bonjour à tous");

    // L'API et la recherche voient le texte enregistré.
    let (status, body) = app
        .api(
            Method::GET,
            &format!("/api/v1/notes/{note}"),
            None,
            Some(API_TOKEN),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["body_md"], "Bonjour à tous");
}

/// Un envoi refait (réponse lente, page quittée) reprend des étapes déjà
/// reçues : elles ne comptent qu'une fois, et rien ne passe par-dessus celles
/// d'un autre.
#[tokio::test]
async fn un_envoi_refait_ne_compte_qu_une_fois() {
    let (app, addr, alice, bob, note) = setup().await;
    let mut a = open(addr, &alice, note, None).await.unwrap();
    recv(&mut a).await;
    let mut b = open(addr, &bob, note, None).await.unwrap();
    recv(&mut b).await;

    send(
        &mut a,
        json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "a" }),
    )
    .await;
    assert_eq!(recv_type(&mut b, "steps").await["from"], 0);
    send(
        &mut a,
        json!({ "type": "steps", "version": 0, "steps": [step(1), step(2)], "clientID": "a",
                "doc": "Bonjour à deux", "title": "Projet" }),
    )
    .await;
    let steps = recv_type(&mut b, "steps").await;
    assert_eq!(steps["from"], 1);
    assert_eq!(steps["steps"], json!([step(2)]));
    assert_eq!(steps["clientIDs"], json!(["a"]));
    assert_eq!(recv_type(&mut b, "saved").await["version"], 2);
    assert_eq!(note_row(&app, note).await.1, "Bonjour à deux");

    // Bob est passé devant : l'envoi d'Alice, fait sans lui, est refusé.
    send(
        &mut b,
        json!({ "type": "steps", "version": 2, "steps": [step(3)], "clientID": "b" }),
    )
    .await;
    assert_eq!(recv_type(&mut b, "steps").await["from"], 2);
    send(
        &mut a,
        json!({ "type": "steps", "version": 2, "steps": [step(4), step(5)], "clientID": "a",
                "doc": "Sans Bob", "title": "Projet" }),
    )
    .await;
    silent(&mut b).await;
    assert_eq!(note_row(&app, note).await.1, "Bonjour à deux");
}

/// `PATCH /api/v1/notes/{id}`, comme l'appellent Hermès et le connecteur Claude.
async fn ecrire(app: &TestApp, note: i64, corps: Value) -> Value {
    let (status, rendu) = app
        .api(
            Method::PATCH,
            &format!("/api/v1/notes/{note}"),
            Some(corps),
            Some(API_TOKEN),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{rendu}");
    rendu
}

#[tokio::test]
async fn un_texte_ecrit_ailleurs_est_mis_en_place_par_une_page() {
    let (app, addr, alice, bob, note) = setup().await;
    let mut a = open_page(addr, &alice, note).await;
    recv(&mut a).await;
    let mut b = open_page(addr, &bob, note).await;
    recv(&mut b).await;
    // Alice donne signe de vie en dernier : c'est à elle que le texte est confié.
    send(&mut a, json!({ "type": "cursor", "cursor": { "head": 1 } })).await;
    recv_type(&mut b, "cursor").await;

    let depart = std::time::Instant::now();
    let pages = async {
        let texte = recv_type(&mut a, "texte").await;
        assert_eq!(
            (&texte["version"], &texte["doc"]),
            (&json!(0), &json!("Écrit par Hermès"))
        );
        // Bob tape au même moment : son étape attend, elle n'est ni acceptée ni perdue.
        send(
            &mut b,
            json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "b" }),
        )
        .await;
        send(&mut b, json!({ "type": "cursor", "cursor": { "head": 2 } })).await;
        recv_type(&mut a, "cursor").await;
        send(
            &mut a,
            json!({ "type": "steps", "relay": texte["id"], "version": 0, "steps": [step(7)], "clientID": "a" }),
        )
        .await;
        let recues = recv_type(&mut b, "steps").await;
        assert_eq!(recues["steps"], json!([step(7)]));
        assert_eq!(
            recues["clientIDs"],
            json!([format!("ailleurs-{}", texte["id"])])
        );
        let saved = recv_type(&mut b, "saved").await;
        assert_eq!(
            (&saved["version"], &saved["revision"]),
            (&json!(1), &json!(1))
        );
        // Recalée, l'étape de Bob passe.
        send(
            &mut b,
            json!({ "type": "steps", "version": 1, "steps": [step(1)], "clientID": "b" }),
        )
        .await;
        assert_eq!(recv_type(&mut b, "steps").await["from"], 1);
        // Une seconde réponse au même texte ne compte pas.
        send(
            &mut a,
            json!({ "type": "steps", "relay": texte["id"], "version": 2, "steps": [step(7)], "clientID": "a" }),
        )
        .await;
        silent(&mut b).await;
    };
    let (rendu, ()) = tokio::join!(
        async {
            let rendu = ecrire(&app, note, json!({ "body_md": "Écrit par Hermès" })).await;
            assert!(depart.elapsed() < Duration::from_millis(900));
            rendu
        },
        pages
    );
    assert_eq!(
        (&rendu["body_md"], &rendu["revision"]),
        (&json!("Écrit par Hermès"), &json!(1))
    );
}

#[tokio::test]
async fn les_mots_pas_encore_enregistres_se_reunissent_avec_un_texte_ecrit_ailleurs() {
    let (app, addr, alice, _bob, note) = setup().await;
    let mut a = open_page(addr, &alice, note).await;
    recv(&mut a).await;
    send(
        &mut a,
        json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "a" }),
    )
    .await;
    recv_type(&mut a, "steps").await;

    let page = async {
        let texte = recv_type(&mut a, "texte").await;
        assert_eq!(texte["version"], 0);
        // Elle en est à la version 1 : elle enregistre d'abord, et reçoit le texte réuni.
        send(
            &mut a,
            json!({ "type": "save", "version": 1, "doc": "Bonjour à tous", "title": "Projet" }),
        )
        .await;
        // La révision annoncée reste celle d'avant : la page n'a pas encore ce texte.
        assert_eq!(recv_type(&mut a, "saved").await["revision"], 0);
        let texte = recv_type(&mut a, "texte").await;
        assert_eq!(
            (&texte["version"], &texte["doc"]),
            (&json!(1), &json!("Bonjour à tous\n\nDe Hermès"))
        );
        send(
            &mut a,
            json!({ "type": "steps", "relay": texte["id"], "version": 1, "steps": [step(9)], "clientID": "a" }),
        )
        .await;
        assert_eq!(recv_type(&mut a, "saved").await["revision"], 2);
    };
    let (rendu, ()) = tokio::join!(ecrire(&app, note, json!({ "append": "De Hermès" })), page);
    assert_eq!(rendu["body_md"], "Bonjour à tous\n\nDe Hermès");
    assert_eq!(rendu["revision"], 2);
}

/// Une page chargée avant la mise à jour ne sait pas mettre le texte en place : ses
/// enregistrements se réunissent avec lui, et la page suivante le met en place.
#[tokio::test]
async fn une_modification_exterieure_n_est_pas_ecrasee() {
    let (app, addr, alice, bob, note) = setup().await;
    let mut a = open(addr, &alice, note, None).await.unwrap();
    recv(&mut a).await;
    ecrire(&app, note, json!({ "append": "Écrit par Hermès" })).await;

    for (version, texte) in [(0, "Bonjour Alice"), (1, "Bonjour Alice et Bob")] {
        send(
            &mut a,
            json!({ "type": "steps", "version": version, "steps": [step(1)], "clientID": "a",
                    "doc": texte, "title": "Projet" }),
        )
        .await;
        let saved = recv_type(&mut a, "saved").await;
        assert_eq!(
            saved["revision"], 0,
            "repliée sur le formulaire, elle n'écrase rien"
        );
        assert_eq!(
            note_row(&app, note).await.1,
            format!("{texte}\n\nÉcrit par Hermès")
        );
    }

    let mut b = open_page(addr, &bob, note).await;
    assert_eq!(recv(&mut b).await["version"], 2);
    let texte = recv_type(&mut b, "texte").await;
    assert_eq!(texte["doc"], "Bonjour Alice et Bob\n\nÉcrit par Hermès");
    send(
        &mut b,
        json!({ "type": "steps", "relay": texte["id"], "version": 2, "steps": [step(9)], "clientID": "b" }),
    )
    .await;
    assert_eq!(recv_type(&mut a, "steps").await["steps"], json!([step(9)]));
    assert_eq!(recv_type(&mut a, "saved").await["revision"], 3);
}

/// Écrite en base par un autre chemin que l'API, au moment même d'un enregistrement.
#[tokio::test]
async fn un_enregistrement_relit_la_note_changee_en_base() {
    let (app, addr, alice, _bob, note) = setup().await;
    let mut a = open(addr, &alice, note, None).await.unwrap();
    recv(&mut a).await;
    let mut tx = app.state.db.begin().await.unwrap();
    sqlx::query("UPDATE notes SET title = 'Projet', body_md = 'Bonjour\n\nAilleurs', encrypted = 0, revision = 5 WHERE id = ?")
        .bind(note)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    app.seal_plain_notes().await;
    send(
        &mut a,
        json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "a",
                "doc": "Bonjour Alice", "title": "Projet" }),
    )
    .await;
    assert_eq!(recv_type(&mut a, "saved").await["version"], 1);
    assert_eq!(note_row(&app, note).await.1, "Bonjour Alice\n\nAilleurs");
}

#[tokio::test]
async fn claude_remplace_d_apres_une_lecture_depassee() {
    let (app, addr, alice, _bob, note) = setup().await;
    let chemin = format!("/api/v1/notes/{note}");
    let lire = || app.api(Method::GET, &chemin, None, Some(API_TOKEN));
    let (_, lue) = lire().await;
    let mut a = open(addr, &alice, note, None).await.unwrap();
    recv(&mut a).await;
    send(
        &mut a,
        json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "a",
                "doc": "Bonjour\n\nUn mot d'Alice", "title": "Projet d'Alice" }),
    )
    .await;
    recv_type(&mut a, "saved").await;
    drop(a);

    // Avec la révision lue : refusé, comme avant. Sans : seul ce qu'il a changé s'applique,
    // et le titre qu'il renvoie tel quel n'efface pas le nouveau.
    let corps = json!({ "title": "Projet", "body_md": "Bonjour à tous" });
    let mut avec = corps.clone();
    avec["revision"] = lue["revision"].clone();
    let (status, _) = app
        .api(Method::PATCH, &chemin, Some(avec), Some(API_TOKEN))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let rendu = ecrire(&app, note, corps).await;
    assert_eq!(rendu["body_md"], "Bonjour à tous\n\nUn mot d'Alice");
    assert_eq!(rendu["title"], "Projet d'Alice");

    // Il l'a vu et renvoie le même texte : le mot d'Alice est bien à enlever.
    let rendu = ecrire(&app, note, json!({ "body_md": "Bonjour à tous" })).await;
    assert_eq!(rendu["body_md"], "Bonjour à tous");
    // Un texte tout neuf remplace le dernier qu'il a lu.
    let rendu = ecrire(&app, note, json!({ "body_md": "Neuf" })).await;
    assert_eq!(rendu["body_md"], "Neuf");
}

/// Le serveur a redémarré depuis la lecture de Claude : il ne sait plus ce que d'autres ont ajouté, donc n'écrit rien
/// d'après une révision dépassée.
#[tokio::test]
async fn claude_relit_si_sa_lecture_est_oubliee() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    let jeton = crate::common::token(&app, ALICE, "Claude").await;
    let note = note_in(&app, ALICE, "ecole", "Bonjour").await;
    ecrire(&app, note, json!({ "append": "Un mot d'Alice" })).await;
    let app = app.restarted(&[("ALLOWED_EMAILS", ALICE)]).await;
    // Une autre conversation du même compte vient de la lire : ce n'est pas sa lecture.
    crate::api_contenu::tool(&app, &jeton, "lire_note", json!({ "id": note })).await;
    let remplacer = |revision: i64| {
        let corps = json!({ "id": note, "body_md": "Bonjour à tous", "revision": revision });
        crate::api_contenu::tool(&app, &jeton, "remplacer_note", corps)
    };
    let refus = remplacer(0).await;
    assert_eq!(refus["isError"], true, "{refus}");
    assert!(refus.to_string().contains("relis-la"), "{refus}");
    assert_eq!(note_row(&app, note).await.1, "Bonjour\n\nUn mot d'Alice");
    let rendu = remplacer(1).await;
    assert_eq!(rendu["isError"], false, "{rendu}");
    assert_eq!(note_row(&app, note).await.1, "Bonjour à tous");
}

/// Deux conversations de Claude ont lu la note à deux moments : la première, qui la réécrit entièrement, part de sa
/// lecture et non de la dernière, et le mot de Bob reste.
#[tokio::test]
async fn chaque_conversation_de_claude_part_de_sa_lecture() {
    let (app, _addr, _alice, _bob, note) = setup().await;
    let claude = crate::common::token(&app, ALICE, "Claude").await;
    let bob = crate::common::token(&app, BOB, "Claude").await;
    let outil = crate::api_contenu::tool;
    outil(&app, &claude, "lire_note", json!({ "id": note })).await;
    let corps = json!({ "id": note, "append": "Un mot de Bob" });
    assert_eq!(
        outil(&app, &bob, "modifier_note", corps).await["isError"],
        false
    );
    outil(&app, &claude, "lire_note", json!({ "id": note })).await;
    let corps = json!({ "id": note, "body_md": "Texte tout neuf", "revision": 0 });
    let rendu = outil(&app, &claude, "remplacer_note", corps).await;
    assert_eq!(rendu["isError"], false, "{rendu}");
    let texte = note_row(&app, note).await.1;
    assert!(
        texte.contains("Texte tout neuf") && texte.contains("Un mot de Bob"),
        "{texte}"
    );
}

/// Déplacée vers un espace partagé et réécrite d'un même envoi, la note encore ouverte : les nouveaux lecteurs ne
/// reçoivent rien du texte d'avant, que la session gardait.
#[tokio::test]
async fn les_nouveaux_lecteurs_ne_recoivent_pas_le_texte_d_avant() {
    let (app, addr, alice, bob, _) = setup().await;
    let note = note_in(&app, ALICE, "perso", "Un secret").await;
    let mut a = open_page(addr, &alice, note).await;
    recv(&mut a).await;
    ecrire(
        &app,
        note,
        json!({ "space": "ecole", "body_md": "Pour tous" }),
    )
    .await;
    assert!(!recv_type(&mut a, "reset").await.is_null());
    let mut b = open_page(addr, &bob, note).await;
    let init = recv(&mut b).await;
    assert_eq!(
        (&init["doc"], &init["steps"]),
        (&json!("Pour tous"), &json!([]))
    );
    assert!(!init.to_string().contains("secret"));
}

/// Claude réécrit la note plusieurs fois de suite : chaque texte remplace le sien d'avant. Les mots d'une autre personne,
/// eux, restent d'une écriture à l'autre, jusqu'à ce qu'il insiste.
#[tokio::test]
async fn claude_reecrit_plusieurs_fois_sans_empiler_ses_textes() {
    let (app, addr, _alice, bob, note) = setup().await;
    for i in 0..12 {
        let texte = format!("Essai {i}");
        let rendu = ecrire(&app, note, json!({ "title": texte, "body_md": texte })).await;
        assert_eq!(
            (&rendu["title"], &rendu["body_md"]),
            (&json!(texte), &json!(texte))
        );
    }
    let mut b = open(addr, &bob, note, None).await.unwrap();
    recv(&mut b).await;
    send(
        &mut b,
        json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "b",
                "doc": "Essai 11\n\nUn mot de Bob", "title": "Essai 11" }),
    )
    .await;
    recv_type(&mut b, "saved").await;
    drop(b);
    for i in 12..20 {
        let rendu = ecrire(&app, note, json!({ "body_md": format!("Essai {i}") })).await;
        assert_eq!(rendu["body_md"], format!("Essai {i}\n\nUn mot de Bob"));
    }
    // Il l'a vu et renvoie le même texte : le mot de Bob s'en va, et n'en revient pas.
    for i in [19, 20, 21] {
        let rendu = ecrire(&app, note, json!({ "body_md": format!("Essai {i}") })).await;
        assert_eq!(rendu["body_md"], format!("Essai {i}"));
    }
}

/// Le numéro d'une note effacée ressert : ce que Claude avait lu de l'ancienne ne compte pas pour la nouvelle.
#[tokio::test]
async fn les_lectures_d_une_note_effacee_ne_servent_pas_a_la_suivante() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    let note = note_in(&app, ALICE, "ecole", "Un secret de l'ancienne").await;
    ecrire(&app, note, json!({ "append": "Et sa suite" })).await;
    sqlx::query("DELETE FROM notes WHERE id = ?")
        .bind(note)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(note_in(&app, ALICE, "ecole", "Neuve").await, note);
    sqlx::query("UPDATE notes SET created_at = 1 WHERE id = ?")
        .bind(note)
        .execute(&app.state.db)
        .await
        .unwrap();
    let rendu = ecrire(&app, note, json!({ "body_md": "Remplacée" })).await;
    assert_eq!(rendu["body_md"], "Remplacée");
}

#[tokio::test]
async fn le_titre_et_les_etiquettes_ecrits_ailleurs_suivent() {
    let (app, addr, alice, _bob, note) = setup().await;
    let mut a = open(addr, &alice, note, None).await.unwrap();
    recv(&mut a).await;
    ecrire(
        &app,
        note,
        json!({ "title": "De Claude", "add_tags": ["compte-rendu"] }),
    )
    .await;
    let titre = recv_type(&mut a, "title").await;
    assert_eq!(
        (&titre["title"], &titre["ailleurs"]),
        (&json!("De Claude"), &json!(true))
    );
    assert_eq!(recv_type(&mut a, "tags").await["type"], "tags");
    // Un enregistrement parti avec l'ancien titre ne le remet pas ; un titre tapé, si.
    let enregistrer = |version: usize, titre: &str| {
        json!({ "type": "steps", "version": version, "steps": [step(1)], "clientID": "a",
                "doc": format!("Bonjour {version}"), "title": titre })
    };
    send(&mut a, enregistrer(0, "Projet")).await;
    assert_eq!(recv_type(&mut a, "saved").await["title"], "De Claude");
    send(&mut a, json!({ "type": "title", "title": "Projet" })).await;
    send(&mut a, enregistrer(1, "Projet")).await;
    assert_eq!(recv_type(&mut a, "saved").await["title"], "Projet");
    assert_eq!(note_row(&app, note).await.0, "Projet");
}

#[tokio::test]
async fn curseurs_titre_et_presents_viennent_du_serveur() {
    let (app, addr, alice, mut bob, note) = setup().await;
    sqlx::query("UPDATE users SET first_name = 'Bob' WHERE email = ?")
        .bind(BOB)
        .execute(&app.state.db)
        .await
        .unwrap();
    // « Ta couleur » (Réglages › Personnaliser).
    bob.post("/settings/profil/couleur", &[("color", "teal")])
        .await;
    let mut a = open(addr, &alice, note, None).await.unwrap();
    recv(&mut a).await;
    let mut b = open(addr, &bob, note, None).await.unwrap();
    let init = recv(&mut b).await;
    let me = init["me"].clone();

    // Le nom et la couleur de Bob viennent de son profil.
    let peers = recv_type(&mut a, "peers").await;
    let bob_peer = peers["peers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == me)
        .unwrap()
        .clone();
    assert_eq!(bob_peer["name"], "Bob");
    assert_eq!(bob_peer["initials"], "B");
    assert_eq!(bob_peer["color"], "teal");

    // Son curseur part chez Alice, pas chez lui.
    send(
        &mut b,
        json!({ "type": "cursor", "cursor": { "anchor": 3, "head": 5, "name": "Usurpateur" } }),
    )
    .await;
    let cursor = recv_type(&mut a, "cursor").await;
    assert_eq!(cursor["peer"], me);
    assert_eq!(cursor["cursor"]["head"], 5);
    silent(&mut b).await;

    // Un curseur trop gros ou mal formé est ignoré.
    send(
        &mut b,
        json!({ "type": "cursor", "cursor": "x".repeat(500) }),
    )
    .await;
    send(&mut b, "pas du JSON".into()).await;
    silent(&mut a).await;

    // Le titre suit en direct.
    send(
        &mut b,
        json!({ "type": "title", "title": "  Nouveau titre " }),
    )
    .await;
    assert_eq!(recv_type(&mut a, "title").await["title"], "Nouveau titre");

    // Le départ de Bob est annoncé.
    drop(b);
    let peers = recv_type(&mut a, "peers").await;
    assert_eq!(peers["peers"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn un_membre_retire_perd_le_canal() {
    let (app, addr, alice, bob, note) = setup().await;
    let mut a = open(addr, &alice, note, None).await.unwrap();
    recv(&mut a).await;
    let mut b = open(addr, &bob, note, None).await.unwrap();
    recv(&mut b).await;

    sqlx::query("DELETE FROM space_members")
        .execute(&app.state.db)
        .await
        .unwrap();

    send(
        &mut b,
        json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "b" }),
    )
    .await;
    assert_eq!(recv_type(&mut b, "gone").await["type"], "gone");
    assert!(recv(&mut b).await.is_null(), "le canal se ferme");
    // Son étape n'a pas été diffusée.
    let next = recv(&mut a).await;
    assert_eq!(next["type"], "peers", "{next}");
}

#[tokio::test]
async fn une_reconnexion_retrouve_la_session() {
    let (app, addr, alice, _bob, note) = setup().await;
    let mut a = open(addr, &alice, note, None).await.unwrap();
    let first = recv(&mut a).await;
    send(
        &mut a,
        json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "a" }),
    )
    .await;
    recv_type(&mut a, "steps").await;
    drop(a);

    // La session reste une minute après le départ de la dernière page.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(app.state.live.open_rooms(), [note]);
    let mut again = open(addr, &alice, note, None).await.unwrap();
    let init = recv(&mut again).await;
    assert_eq!(init["epoch"], first["epoch"]);
    assert_eq!(init["version"], 1);
}

#[tokio::test]
async fn une_note_supprimee_ferme_la_session() {
    let (app, addr, mut alice, _bob, note) = setup().await;
    let mut a = open(addr, &alice, note, None).await.unwrap();
    recv(&mut a).await;

    alice.get("/e/ecole/files?type=notes").await;
    let deleted = alice.post(&format!("/notes/{note}/delete"), &[]).await;
    assert_eq!(deleted.status, StatusCode::SEE_OTHER);

    send(
        &mut a,
        json!({ "type": "save", "version": 0, "doc": "Encore là ?", "title": "Projet" }),
    )
    .await;
    let message = recv(&mut a).await;
    assert!(
        message["type"] == "gone" || message.is_null(),
        "la note n'existe plus : {message}"
    );
    let _ = app;
}

#[tokio::test]
async fn les_presents_ne_voient_jamais_l_adresse_d_un_autre() {
    let (app, addr, alice, bob, note) = setup().await;
    // Ni prénom ni nom (le cas des comptes d'école) : le nom d'utilisateur,
    // à défaut un texte neutre. Jamais l'adresse.
    sqlx::query("UPDATE users SET first_name = 'Alice' WHERE email = ?")
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    let mut a = open(addr, &alice, note, None).await.unwrap();
    recv(&mut a).await;
    for (nom, attendu) in [(Some("bobby"), "@bobby"), (None, "Un compte")] {
        sqlx::query("UPDATE users SET username = ? WHERE email = ?")
            .bind(nom)
            .bind(BOB)
            .execute(&app.state.db)
            .await
            .unwrap();
        let mut b = open(addr, &bob, note, None).await.unwrap();
        recv(&mut b).await;
        let peers = recv_type(&mut a, "peers").await;
        let texte = peers.to_string();
        assert!(!texte.contains(BOB), "adresse diffusée : {texte}");
        let noms: Vec<&str> = peers["peers"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p["name"].as_str())
            .collect();
        assert!(noms.contains(&attendu), "{attendu} absent : {texte}");
        b.close(None).await.ok();
        recv_type(&mut a, "peers").await;
    }
}

/// Un compte dont l'essai est fini n'écrit pas par le canal en direct (un
/// GET) : refusé à l'ouverture (403), et la note ne change pas.
#[tokio::test]
async fn essai_fini_le_canal_en_direct_est_refuse() {
    let app = TestApp::new().await.avec_paiement().await;
    let alice = app.logged_in(ALICE).await;
    let note = note_in(&app, ALICE, "perso", "Bonjour").await;
    let addr = app.serve().await;
    // Avant la fin de l'essai : le canal s'ouvre.
    assert!(open(addr, &alice, note, None).await.is_ok());
    sqlx::query("UPDATE users SET essai_jusqu_au = 1 WHERE email = ?")
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        open(addr, &alice, note, None).await.err(),
        Some(StatusCode::FORBIDDEN)
    );
    assert_eq!(note_row(&app, note).await.1, "Bonjour");
}

#[tokio::test]
async fn un_compte_suspendu_perd_le_canal_ouvert() {
    let app = TestApp::new().await;
    let addr = app.serve().await;
    let mut bob = app.logged_in(BOB).await;
    let note = crate::common::note_id(&bob.post("/notes", &[]).await);
    let mut ws = open(addr, &bob, note, None).await.expect("canal ouvert");
    assert_eq!(recv_type(&mut ws, "init").await["type"], "init");
    sqlx::query("UPDATE users SET suspended_at = 1 WHERE email = ?")
        .bind(BOB)
        .execute(&app.state.db)
        .await
        .unwrap();
    let titre = json!({"type": "title", "title": "encore là"}).to_string();
    ws.send(Message::Text(titre.into())).await.unwrap();
    // Le canal se ferme, avec ou sans « gone » : la session suspendue ne vaut plus rien.
    let recu = recv_type(&mut ws, "gone").await;
    assert!(recu.is_null() || recu["type"] == "gone", "{recu}");
    assert_ne!(app.note_text(note).await.0, "encore là");
}

/// Le canal suit la session qui l'a ouvert : une fois coupée, plus rien ne
/// s'écrit, et le prochain signe de vie (30 secondes) ferme aussi celui qui
/// ne fait que lire.
#[tokio::test]
async fn une_session_coupee_ferme_le_canal() {
    let (app, addr, mut alice, mut bob, note) = setup().await;
    let mut a = open(addr, &alice, note, None).await.unwrap();
    recv(&mut a).await;
    let mut ecrit = open(addr, &bob, note, None).await.unwrap();
    recv(&mut ecrit).await;
    let mut lit = open(addr, &bob, note, None).await.unwrap();
    recv(&mut lit).await;

    bob.post("/logout", &[]).await;
    send(
        &mut ecrit,
        json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "b" }),
    )
    .await;
    assert!(recv_type(&mut ecrit, "steps").await.is_null());

    // « Déconnecter tous les autres » garde la session qui le demande.
    alice.post("/settings/sessions/revoke-others", &[]).await;
    send(
        &mut a,
        json!({ "type": "steps", "version": 0, "steps": [step(2)], "clientID": "a" }),
    )
    .await;
    let recu = recv_type(&mut a, "steps").await;
    assert_eq!(recu["clientIDs"], json!(["a"]));

    assert_eq!(
        recv_type(&mut lit, "steps").await["clientIDs"],
        json!(["a"])
    );
    // Attente réelle : l'horloge de tokio n'est pas simulée dans ces tests.
    tokio::time::sleep(Duration::from_secs(31)).await;
    assert!(recv_type(&mut lit, "steps").await.is_null());
    assert_eq!(app.state.live.open_rooms(), [note], "Alice est toujours là");
}

/// Ce que lit `frontend/editor/session.js` : le compte et le jeton dans la page
/// de la note, 401 si la session est finie ; l'envoi du formulaire, lui, est
/// refusé en 403 (le jeton est vérifié avant la session). Et la connexion qui suit n'ouvre pas
/// l'adresse du canal, que l'éditeur a essayée entre-temps.
#[tokio::test]
async fn une_session_finie_se_lit_sur_la_page_de_la_note() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let note = note_in(&app, ALICE, "perso", "Bonjour").await;
    let adresse = format!("/notes/{note}");

    let page = alice.get_fragment(&adresse).await;
    assert_eq!(page.status, StatusCode::OK);
    let balise = between(&page.body, "<div id=\"app\"", ">").expect("#app");
    let compte = app.user_id(ALICE).await;
    assert!(balise.contains(&format!(" data-compte=\"{compte}\"")));
    let jeton = between(&page.body, "\"X-CSRF-Token\":\"", "\"").expect("jeton");
    assert_eq!(jeton.len(), 64);

    sqlx::query("DELETE FROM sessions")
        .execute(&app.state.db)
        .await
        .unwrap();
    let canal = alice
        .with_header("upgrade", "websocket")
        .get(&format!("{adresse}/live"))
        .await;
    assert_eq!(canal.location(), "/login");
    let page = alice.get_fragment(&adresse).await;
    assert_eq!(page.status, StatusCode::UNAUTHORIZED);
    let envoi = alice.post(&adresse, &[("body_md", "Suite")]).await;
    assert_eq!(envoi.status, StatusCode::FORBIDDEN);
    assert_eq!(alice.login(ALICE, PASSWORD).await.location(), "/");
}

#[tokio::test]
async fn un_membre_retire_qui_enregistre_ne_ferme_la_note_qu_a_lui() {
    let (app, addr, alice, bob, note) = setup().await;
    let mut a = open(addr, &alice, note, None).await.unwrap();
    recv(&mut a).await;
    let mut b = open(addr, &bob, note, None).await.unwrap();
    recv(&mut b).await;
    sqlx::query("DELETE FROM space_members")
        .execute(&app.state.db)
        .await
        .unwrap();

    send(
        &mut b,
        json!({ "type": "save", "version": 0, "doc": "Écrit par Bob", "title": "Projet" }),
    )
    .await;
    assert_eq!(recv_type(&mut b, "gone").await["type"], "gone");
    assert!(recv(&mut b).await.is_null(), "le canal de Bob se ferme");

    // Alice continue, et rien de Bob n'est enregistré.
    send(
        &mut a,
        json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "a",
                "doc": "Écrit par Alice", "title": "Projet" }),
    )
    .await;
    assert_eq!(recv_type(&mut a, "saved").await["version"], 1);
    assert_eq!(app.note_text(note).await.1, "Écrit par Alice");
}

/// Retiré par le propriétaire, ou parti de lui-même : la page ouverte est prévenue tout de suite (sans rien
/// envoyer, sans attendre le battement), sortie de la session, et rien de ce qu'elle écrit ensuite n'est accepté,
/// ni par le canal ni par l'enregistrement classique.
#[tokio::test]
async fn un_membre_qui_perd_l_acces_est_prevenu_sans_rien_envoyer() {
    for depart in ["retire", "parti"] {
        let (app, addr, mut alice, mut bob, note) = setup().await;
        let mut a = open(addr, &alice, note, None).await.unwrap();
        recv(&mut a).await;
        let mut b = open(addr, &bob, note, None).await.unwrap();
        recv(&mut b).await;
        let space = app.space_id(ALICE, "ecole").await;
        let bob_id = app.user_id(BOB).await;
        let reponse = if depart == "retire" {
            alice
                .post(
                    &format!("/settings/spaces/{space}/members/{bob_id}/remove"),
                    &[],
                )
                .await
        } else {
            bob.post(&format!("/settings/spaces/{space}/leave"), &[])
                .await
        };
        assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{depart}");

        // Aucun envoi de sa part : le message arrive, puis le canal se ferme.
        assert_eq!(recv_type(&mut b, "gone").await["type"], "gone", "{depart}");
        assert!(recv(&mut b).await.is_null(), "{depart} : le canal se ferme");
        // Alice voit qu'il n'est plus sur la note.
        loop {
            let peers = recv_type(&mut a, "peers").await;
            if peers["peers"].as_array().unwrap().len() == 1 {
                break;
            }
        }
        // Une page qui ignorerait « gone » n'écrit plus rien : ni par le canal (fermé), ni par l'envoi classique.
        let _ = b
            .send(Message::Text(
                json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "b",
                        "doc": "Écrit après le départ", "title": "Projet" })
                .to_string()
                .into(),
            ))
            .await;
        let revision = note_row(&app, note).await.2;
        let classique = bob
            .post(
                &format!("/notes/{note}"),
                &[
                    ("title", "Projet"),
                    ("body_md", "Écrit après le départ"),
                    ("revision", &revision.to_string()),
                ],
            )
            .await;
        assert_eq!(classique.status, StatusCode::NOT_FOUND, "{depart}");
        assert_eq!(
            bob.get(&format!("/notes/{note}")).await.status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            note_row(&app, note).await,
            ("Projet".into(), "Bonjour".into(), revision),
            "{depart}"
        );
        // Les autres continuent.
        send(
            &mut a,
            json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "a",
                    "doc": "Écrit par Alice", "title": "Projet" }),
        )
        .await;
        assert_eq!(recv_type(&mut a, "saved").await["version"], 1, "{depart}");
        assert_eq!(app.note_text(note).await.1, "Écrit par Alice");
    }
}

/// Bloquer quelqu'un sort chacun des espaces de l'autre : sa page ouverte le dit tout de suite, sans rien envoyer.
#[tokio::test]
async fn bloquer_quelqu_un_ferme_les_notes_qu_il_avait_ouvertes() {
    let app = TestApp::new().await.avec_signalement();
    let mut alice = app.logged_in(ALICE).await;
    let bob = app.logged_in(BOB).await;
    app.share_space(ALICE, "ecole", BOB).await;
    let note = note_in(&app, ALICE, "ecole", "Bonjour").await;
    let addr = app.serve().await;
    let mut a = open(addr, &alice, note, None).await.unwrap();
    recv(&mut a).await;
    let mut b = open(addr, &bob, note, None).await.unwrap();
    recv(&mut b).await;
    let bob_id = app.user_id(BOB).await;
    let reponse = alice.post(&format!("/bloquer/{bob_id}"), &[]).await;
    assert_eq!(reponse.status, StatusCode::SEE_OTHER);
    assert_eq!(recv_type(&mut b, "gone").await["type"], "gone");
    assert!(recv(&mut b).await.is_null(), "le canal se ferme");
    // Alice garde sa note.
    send(
        &mut a,
        json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "a",
                "doc": "Écrit par Alice", "title": "Projet" }),
    )
    .await;
    assert_eq!(recv_type(&mut a, "saved").await["version"], 1);
}

/// La note sort du groupe, par quelque chemin que ce soit : ceux qui n'y ont plus accès sont prévenus tout de suite, et
/// « gone » est la première chose qu'ils reçoivent, même si l'envoi qui la déplace la réécrit aussi.
#[tokio::test]
async fn une_note_sortie_du_groupe_ferme_la_session_des_autres() {
    for chemin in ["site", "api", "dossier", "espace supprimé"] {
        let (app, addr, mut alice, mut bob, note) = setup().await;
        let mut b = open_page(addr, &bob, note).await;
        recv(&mut b).await;
        let ecole = app.space_id(ALICE, "ecole").await;
        let perso = app.space_id(ALICE, "perso").await.to_string();
        if chemin == "api" {
            ecrire(&app, note, json!({ "space": "perso", "body_md": "Après" })).await;
        } else {
            let dossier: i64 = sqlx::query_scalar(
                "INSERT INTO folders (user_id, space_id, name, created_at)
                 SELECT user_id, id, 'Cours', 0 FROM spaces WHERE id = ? RETURNING id",
            )
            .bind(ecole)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
            sqlx::query("UPDATE notes SET folder_id = ? WHERE id = ?")
                .bind(dossier)
                .bind(note)
                .execute(&app.state.db)
                .await
                .unwrap();
            let (adresse, champs) = match chemin {
                "site" => (format!("/notes/{note}/move"), vec![("space_id", &*perso)]),
                "dossier" => (
                    format!("/folders/{dossier}/move"),
                    vec![("space_id", &*perso)],
                ),
                _ => (
                    format!("/settings/spaces/{ecole}/delete"),
                    vec![("content", "move"), ("target", &*perso)],
                ),
            };
            let reponse = alice.post(&adresse, &champs).await;
            assert_eq!(reponse.status, StatusCode::SEE_OTHER, "{chemin}");
        }
        let premier = loop {
            let message = recv(&mut b).await;
            if message["type"] != "peers" {
                break message;
            }
        };
        assert_eq!(premier["type"], "gone", "{chemin} : {premier}");
        assert!(recv(&mut b).await.is_null(), "{chemin} : le canal se ferme");
        assert_eq!(
            bob.get(&format!("/notes/{note}")).await.status,
            StatusCode::NOT_FOUND,
            "{chemin}"
        );
    }
}

/// Une page se ferme pendant qu'un texte écrit ailleurs se met en place : son dernier envoi porte tout son texte, il est
/// enregistré tout de suite, réuni avec l'autre.
#[tokio::test]
async fn un_depart_pendant_une_mise_en_place_est_enregistre() {
    let (app, addr, alice, _bob, note) = setup().await;
    let mut a = open_page(addr, &alice, note).await;
    recv(&mut a).await;
    let page = async {
        assert_eq!(recv_type(&mut a, "texte").await["version"], 0);
        send(&mut a, depart("a", 0, &[step(1)])).await;
        assert_eq!(recv_type(&mut a, "saved").await["version"], 1);
        // En base avant même la fin de l'écriture : un redémarrage n'y perd rien.
        let texte = app.note_text(note).await.1;
        assert!(
            texte.contains("Sans les autres") && texte.contains("De Hermès"),
            "{texte}"
        );
        a.close(None).await.unwrap();
    };
    let ecriture = ecrire(&app, note, json!({ "append": "De Hermès" }));
    tokio::join!(ecriture, page);
}

/// Des étapes en partant (avec le texte de la note), faites sur `version`.
fn depart(client: &str, version: usize, steps: &[Value]) -> Value {
    json!({ "type": "steps", "version": version, "steps": steps, "clientID": client,
            "doc": "Sans les autres", "title": "Projet" })
}

/// La réponse d'une page qui a recalé les derniers mots d'une autre.
fn recale(relay: &Value, steps: &[Value], doc: &str) -> Value {
    json!({ "type": "steps", "relay": relay["id"], "version": relay["steps"].as_array().unwrap().len(),
            "steps": steps, "clientID": relay["clientID"], "doc": doc, "title": "Projet" })
}

/// Alice part pendant que Bob écrivait : ses derniers mots, refusés, attendent
/// une page qui les recale.
async fn alice_part(addr: SocketAddr, alice: &Client, bob: &Client, note: i64) -> Ws {
    let mut a = open(addr, alice, note, None).await.unwrap();
    recv(&mut a).await;
    let mut b = open(addr, bob, note, None).await.unwrap();
    recv(&mut b).await;
    send(
        &mut b,
        json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "b" }),
    )
    .await;
    recv_type(&mut b, "steps").await;
    send(&mut a, depart("a", 0, &[step(8), step(9)])).await;
    // Tant qu'elle est là, c'est à elle de les recaler.
    silent(&mut b).await;
    a.close(None).await.unwrap();
    b
}

#[tokio::test]
async fn les_derniers_mots_d_une_page_partie_sont_recales_par_une_autre() {
    let (app, addr, alice, bob, note) = setup().await;
    let mut b = alice_part(addr, &alice, &bob, note).await;
    let relay = recv_type(&mut b, "relay").await;
    assert_eq!(relay["doc"], "Bonjour");
    assert_eq!(relay["steps"], json!([step(1)]));
    assert_eq!(relay["clientIDs"], json!(["b"]));
    assert_eq!(relay["version"], 0);
    assert_eq!(relay["clientID"], "a");
    assert_eq!(relay["last"], json!([step(8), step(9)]));

    // Une troisième page écrit avant la réponse : rien ne passe, à refaire.
    let mut c = open(addr, &alice, note, None).await.unwrap();
    assert_eq!(recv(&mut c).await["type"], "init");
    assert_eq!(recv_type(&mut c, "relay").await["id"], relay["id"]);
    send(
        &mut c,
        json!({ "type": "steps", "version": 1, "steps": [step(2)], "clientID": "c" }),
    )
    .await;
    assert_eq!(recv_type(&mut b, "steps").await["from"], 1);
    send(&mut b, recale(&relay, &[step(18), step(19)], "Faux")).await;
    // Une page à la fois : c'est la dernière à les avoir reçus qui les refait.
    recv_type(&mut c, "steps").await;
    send(&mut c, recale(&relay, &[step(18), step(19)], "Faux")).await;
    let again = recv_type(&mut c, "relay").await;
    assert_eq!(again["steps"], json!([step(1), step(2)]));

    // Recalées sur la dernière version, elles passent sous le nom de leur
    // auteur, et la note est enregistrée.
    send(
        &mut c,
        recale(&again, &[step(28), step(29)], "Bonjour à tous"),
    )
    .await;
    let steps = recv_type(&mut b, "steps").await;
    assert_eq!(steps["from"], 2);
    assert_eq!(steps["steps"], json!([step(28), step(29)]));
    assert_eq!(steps["clientIDs"], json!(["a", "a"]));
    assert_eq!(recv_type(&mut b, "saved").await["version"], 4);
    assert_eq!(app.note_text(note).await.1, "Bonjour à tous");

    // L'autre page répond aussi, trop tard : jamais deux fois.
    recv_type(&mut c, "saved").await;
    let late = json!({ "type": "steps", "relay": relay["id"], "version": 4, "steps": [step(28)],
                       "clientID": "a", "doc": "Deux fois", "title": "Projet" });
    send(&mut b, late).await;
    silent(&mut b).await;
    silent(&mut c).await;
    assert_eq!(app.note_text(note).await.1, "Bonjour à tous");
}

#[tokio::test]
async fn des_mots_en_attente_passent_a_la_page_suivante() {
    let (_app, addr, alice, bob, note) = setup().await;
    let mut b = alice_part(addr, &alice, &bob, note).await;
    // Bob ne répond pas (une page d'avant la mise à jour) puis s'en va : il n'y
    // a plus personne. La page suivante les reçoit, avec les étapes d'avant.
    recv_type(&mut b, "relay").await;
    b.close(None).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut c = open(addr, &alice, note, None).await.unwrap();
    assert_eq!(recv(&mut c).await["version"], 1);
    assert_eq!(
        recv_type(&mut c, "relay").await["last"],
        json!([step(8), step(9)])
    );

    // Elle part à son tour : la page restée là prend la suite.
    let mut d = open(addr, &bob, note, None).await.unwrap();
    recv(&mut d).await;
    recv_type(&mut d, "relay").await;
    c.close(None).await.unwrap();
    let relay = recv_type(&mut d, "relay").await;
    // Sans réponse, le signe de vie suivant les propose encore.
    tokio::time::sleep(Duration::from_secs(29)).await;
    assert_eq!(recv_type(&mut d, "relay").await["id"], relay["id"]);
    // Plus de place dans le texte : aucune étape, et on n'en parle plus.
    send(&mut d, recale(&relay, &[], "")).await;
    silent(&mut d).await;
    let mut e = open(addr, &alice, note, None).await.unwrap();
    assert_eq!(recv(&mut e).await["version"], 1);
    silent(&mut e).await;
}

#[tokio::test]
async fn rien_a_recaler_si_la_page_partie_a_tout_renvoye() {
    let (_app, addr, alice, bob, note) = setup().await;
    let mut a = open(addr, &alice, note, None).await.unwrap();
    recv(&mut a).await;
    let mut b = open(addr, &bob, note, None).await.unwrap();
    recv(&mut b).await;
    send(
        &mut b,
        json!({ "type": "steps", "version": 0, "steps": [step(1)], "clientID": "b" }),
    )
    .await;
    recv_type(&mut b, "steps").await;
    // L'onglet était seulement caché : la page recale et renvoie elle-même.
    send(&mut a, depart("a", 0, &[step(8)])).await;
    send(&mut a, depart("a", 1, &[step(9)])).await;
    assert_eq!(recv_type(&mut b, "steps").await["steps"], json!([step(9)]));
    // Un envoi ordinaire refusé n'est pas un départ.
    send(
        &mut a,
        json!({ "type": "steps", "version": 1, "steps": [step(9), step(10)], "clientID": "x" }),
    )
    .await;
    a.close(None).await.unwrap();
    recv_type(&mut b, "saved").await;
    silent(&mut b).await;
}

#[tokio::test]
async fn un_depart_de_plus_de_mille_etapes_est_garde_en_entier() {
    let (_app, addr, alice, bob, note) = setup().await;
    let mut a = open(addr, &alice, note, None).await.unwrap();
    recv(&mut a).await;
    let mut b = open(addr, &bob, note, None).await.unwrap();
    recv(&mut b).await;
    // Mille étapes de Bob : la suite du départ d'Alice tombe pile sur la
    // dernière version, sans être acceptée pour autant.
    let mille: Vec<Value> = (0..1000).map(step).collect();
    send(
        &mut b,
        json!({ "type": "steps", "version": 0, "steps": mille, "clientID": "b" }),
    )
    .await;
    recv_type(&mut b, "steps").await;
    let all: Vec<Value> = (5000..7300).map(step).collect();
    for (i, part) in all.chunks(1000).enumerate() {
        let mut message = depart("a", i * 1000, part);
        if i < 2 {
            message = json!({ "type": "steps", "version": i * 1000, "steps": part,
                              "clientID": "a", "more": true });
        }
        send(&mut a, message).await;
    }
    silent(&mut b).await;
    a.close(None).await.unwrap();
    let relay = recv_type(&mut b, "relay").await;
    assert_eq!(relay["last"], json!(all));
    send(&mut b, recale(&relay, &all, "Tout")).await;
    let steps = recv_type(&mut b, "steps").await;
    assert_eq!(steps["steps"].as_array().unwrap().len(), 2300);
    assert_eq!(recv_type(&mut b, "saved").await["version"], 3300);
}

#[tokio::test]
async fn rien_n_est_recale_sans_acces_a_la_note() {
    // L'auteur a été retiré de l'espace entre-temps.
    let (app, addr, alice, bob, note) = setup().await;
    let mut a = alice_part(addr, &bob, &alice, note).await;
    let relay = recv_type(&mut a, "relay").await;
    sqlx::query("DELETE FROM space_members")
        .execute(&app.state.db)
        .await
        .unwrap();
    send(&mut a, recale(&relay, &[step(2)], "Écrit par Bob")).await;
    silent(&mut a).await;
    assert_eq!(app.note_text(note).await.1, "Bonjour");

    // La page restée n'y a plus accès.
    let (app, addr, alice, bob, note) = setup().await;
    let mut b = alice_part(addr, &alice, &bob, note).await;
    let relay = recv_type(&mut b, "relay").await;
    sqlx::query("DELETE FROM space_members")
        .execute(&app.state.db)
        .await
        .unwrap();
    send(&mut b, recale(&relay, &[step(2)], "Écrit par Alice")).await;
    assert_eq!(recv_type(&mut b, "gone").await["type"], "gone");
    assert_eq!(app.note_text(note).await.1, "Bonjour");

    // La note est supprimée.
    let (_app, addr, mut alice, bob, note) = setup().await;
    let mut b = alice_part(addr, &alice, &bob, note).await;
    let relay = recv_type(&mut b, "relay").await;
    alice.get("/e/ecole/files?type=notes").await;
    alice.post(&format!("/notes/{note}/delete"), &[]).await;
    send(&mut b, recale(&relay, &[step(2)], "Encore là ?")).await;
    assert!(recv_type(&mut b, "steps").await.is_null());
}

#[tokio::test]
async fn une_note_qui_reprend_un_numero_repart_de_son_texte() {
    let (app, addr, alice, bob, note) = setup().await;
    let mut b = alice_part(addr, &alice, &bob, note).await;
    b.close(None).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    sqlx::query("DELETE FROM notes WHERE id = ?")
        .bind(note)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(note_in(&app, ALICE, "entreprise", "Autre").await, note);

    let mut a = open(addr, &alice, note, None).await.unwrap();
    let init = recv(&mut a).await;
    assert_eq!(init["doc"], "Autre");
    assert_eq!(init["version"], 0);
    silent(&mut a).await;
    a.close(None).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;

    // Même texte, même révision : la date de création suffit à les distinguer.
    let mut b = alice_part(addr, &alice, &alice, note).await;
    b.close(None).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    sqlx::query("UPDATE notes SET created_at = created_at + 1 WHERE id = ?")
        .bind(note)
        .execute(&app.state.db)
        .await
        .unwrap();
    let mut a = open(addr, &alice, note, None).await.unwrap();
    assert_eq!(recv(&mut a).await["version"], 0);
    silent(&mut a).await;
}

#[tokio::test]
async fn un_identifiant_de_page_trop_long_est_ignore() {
    let (_app, addr, alice, _bob, note) = setup().await;
    let mut a = open(addr, &alice, note, None).await.unwrap();
    recv(&mut a).await;
    send(&mut a, depart(&"a".repeat(65), 0, &[step(1)])).await;
    silent(&mut a).await;
    send(&mut a, depart("a", 0, &[step(1)])).await;
    assert_eq!(recv_type(&mut a, "steps").await["from"], 0);
}

#[tokio::test]
async fn la_onzieme_page_d_un_compte_lit_la_note_sans_y_ecrire() {
    let (_app, addr, mut alice, bob, note) = setup().await;
    let mut ouvertes = Vec::new();
    for _ in 0..10 {
        let mut ws = open(addr, &alice, note, None).await.unwrap();
        assert_eq!(recv(&mut ws).await["type"], "init");
        ouvertes.push(ws);
    }
    let mut de_trop = open(addr, &alice, note, None).await.unwrap();
    assert_eq!(recv(&mut de_trop).await["type"], "full");
    // Les autres personnes entrent toujours.
    let mut b = open(addr, &bob, note, None).await.unwrap();
    assert_eq!(recv(&mut b).await["type"], "init");
    let page = alice.get(&format!("/notes/{note}")).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("Bonjour"));
}

#[tokio::test]
async fn une_photo_demandee_sert_de_depart_aux_suivants() {
    let (_app, addr, alice, bob, note) = setup().await;
    // La même adresse que la page, avec sa capacité.
    let ouvrir = |client: &Client| {
        let mut request = format!("ws://{addr}/notes/{note}/live?photos=1")
            .into_client_request()
            .unwrap();
        let headers = request.headers_mut();
        headers.insert("cookie", client.cookie_header().parse().unwrap());
        headers.insert("origin", format!("http://{addr}").parse().unwrap());
        tokio_tungstenite::connect_async(request)
    };
    let (mut a, _) = ouvrir(&alice).await.unwrap();
    assert_eq!(recv(&mut a).await["base"], 0);
    // Deux photos : la première devient le départ à l'arrivée de la seconde.
    let grosse = json!({ "stepType": "replace", "texte": "x".repeat(600 * 1024) });
    for version in 0..4 {
        send(
            &mut a,
            json!({ "type": "steps", "version": version, "steps": [grosse], "clientID": "a" }),
        )
        .await;
        assert_eq!(recv_type(&mut a, "steps").await["from"], version);
        if version % 2 == 1 {
            assert_eq!(recv(&mut a).await["type"], "photo");
            let doc = format!("photo {}", version + 1);
            send(
                &mut a,
                json!({ "type": "photo", "version": version + 1, "doc": doc }),
            )
            .await;
        }
    }
    // Un enregistrement sans changement répond « saved » : la photo est traitée.
    send(
        &mut a,
        json!({ "type": "save", "version": 4, "doc": "Bonjour", "title": "Projet" }),
    )
    .await;
    assert_eq!(recv_type(&mut a, "saved").await["version"], 4);
    let (mut b, _) = ouvrir(&bob).await.unwrap();
    let init = recv(&mut b).await;
    assert_eq!((&init["base"], &init["version"]), (&json!(2), &json!(4)));
    assert_eq!(init["photo"], "photo 2");
    assert_eq!(init["steps"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn un_enregistrement_en_retard_passe_sans_jamais_reculer() {
    let (app, addr, alice, bob, note) = setup().await;
    let mut a = open(addr, &alice, note, None).await.unwrap();
    assert_eq!(recv(&mut a).await["saved"], 0);
    for version in 0..3 {
        send(
            &mut a,
            json!({ "type": "steps", "version": version, "steps": [step(1)], "clientID": "a" }),
        )
        .await;
        recv_type(&mut a, "steps").await;
    }
    let enregistrer = |version: usize, doc: &str| json!({ "type": "save", "version": version, "doc": doc, "title": "Projet" });
    // La version 3 existe déjà : la 2 s'enregistre quand même.
    send(&mut a, enregistrer(2, "deux")).await;
    assert_eq!(recv_type(&mut a, "saved").await["version"], 2);
    assert_eq!(note_row(&app, note).await.1, "deux");
    // Plus ancienne, la même refaite, ou pas encore vue : ignorées.
    for (version, doc) in [(1, "un"), (2, "autre"), (4, "quatre")] {
        send(&mut a, enregistrer(version, doc)).await;
    }
    silent(&mut a).await;
    assert_eq!(note_row(&app, note).await.1, "deux");
    // La page suivante sait que la fin n'est pas enregistrée, et l'enregistre.
    drop(a);
    let mut b = open(addr, &bob, note, None).await.unwrap();
    let init = recv(&mut b).await;
    assert_eq!((&init["version"], &init["saved"]), (&json!(3), &json!(2)));
    send(&mut b, enregistrer(3, "trois")).await;
    assert_eq!(recv_type(&mut b, "saved").await["version"], 3);
    assert_eq!(note_row(&app, note).await.1, "trois");
}

#[tokio::test]
async fn des_mots_recales_trop_tard_attendent_avant_d_etre_confies_de_nouveau() {
    let (_app, addr, alice, bob, note) = setup().await;
    let mut b = alice_part(addr, &alice, &bob, note).await;
    let relay = recv_type(&mut b, "relay").await;
    // Bob écrit avant de répondre : sa réponse est sur une version dépassée.
    let version = relay["steps"].as_array().unwrap().len();
    send(
        &mut b,
        json!({ "type": "steps", "version": version, "steps": [step(9)], "clientID": "b" }),
    )
    .await;
    recv_type(&mut b, "steps").await;
    send(&mut b, recale(&relay, &[step(3)], "Vieux")).await;
    silent(&mut b).await;
    let encore = recv_type(&mut b, "relay").await;
    assert_eq!(encore["id"], relay["id"]);
    assert_eq!(encore["steps"].as_array().unwrap().len(), version + 1);
}
