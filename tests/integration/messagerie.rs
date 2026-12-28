//! La messagerie (src/messagerie, migration 0070 ; SPEC, « Messagerie »).
//! Tout passe par les routes du site ; l'app a les mêmes fonctions.

use std::net::SocketAddr;
use std::time::Duration;

use axum::http::{Method, StatusCode};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{self, Message};

use crate::app_connexion::telephone;
use crate::common::{ALICE, API_TOKEN, Client, TestApp, device, fake_service, subscription};
use crate::organisations::{A1, A2, A3, ADMIN_A, B1, deux_ecoles};
use dashu::messagerie::live::Preuve;

pub(crate) const API: &str = "/messages/api";

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn nommer(app: &TestApp, email: &str, prenom: &str) {
    sqlx::query(
        "UPDATE users SET first_name = ?, last_name = 'Test', username = ? WHERE email = ?",
    )
    .bind(prenom)
    .bind(format!("{}.test", prenom.to_lowercase()))
    .bind(email)
    .execute(&app.state.db)
    .await
    .unwrap();
}

/// Deux écoles, les deux annuaires ouverts, messagerie allumée.
async fn ecoles() -> TestApp {
    let (app, a, b) = deux_ecoles().await;
    for (email, prenom) in [
        (ADMIN_A, "Helene"),
        (A1, "Aline"),
        (A2, "Bruno"),
        (A3, "Emile"),
        (B1, "Zoe"),
    ] {
        nommer(&app, email, prenom).await;
    }
    for ecole in [a, b] {
        dashu::annuaire::regler(&app.state.db, ecole, true)
            .await
            .unwrap();
        dashu::messagerie::regler(&app.state.db, ecole, true)
            .await
            .unwrap();
    }
    app.avec_messagerie().await
}

/// Un navigateur connecté, avec son jeton CSRF.
async fn ouvrir(app: &TestApp, email: &str) -> Client {
    let mut client = app.logged_in(email).await;
    assert_eq!(client.get("/messages").await.status, StatusCode::OK);
    client
}

pub(crate) fn corps(reponse: &crate::common::TestResponse) -> Value {
    serde_json::from_str(&reponse.body)
        .unwrap_or_else(|_| panic!("JSON attendu : {} {}", reponse.status, reponse.body))
}

pub(crate) async fn a_deux(app: &TestApp, moi: &mut Client, autre: &str) -> i64 {
    let user = app.user_id(autre).await;
    let r = moi
        .post_json(&format!("{API}/conversations"), &json!({ "user": user }))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    corps(&r)["id"].as_i64().unwrap()
}

pub(crate) async fn envoyer(
    moi: &mut Client,
    conversation: i64,
    texte: &str,
    cle: &str,
) -> crate::common::TestResponse {
    moi.post_json(
        &format!("{API}/conversations/{conversation}/messages"),
        &json!({ "text": texte, "key": cle }),
    )
    .await
}

pub(crate) async fn dire(moi: &mut Client, conversation: i64, texte: &str) -> i64 {
    // La clé vient du texte : unique dans un test, stable d'un essai à l'autre.
    let cle: String = texte.bytes().map(|o| format!("{o:02x}")).collect();
    let r = envoyer(moi, conversation, texte, &format!("{cle:0>8.64}")).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    corps(&r)["id"].as_i64().unwrap()
}

pub(crate) async fn lire(moi: &mut Client, conversation: i64) -> Value {
    let r = moi
        .get(&format!("{API}/conversations/{conversation}"))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    corps(&r)
}

fn textes(conversation: &Value) -> Vec<&str> {
    conversation["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["event"].is_null())
        .map(|m| m["text"].as_str().unwrap())
        .collect()
}

pub(crate) async fn liste(moi: &mut Client) -> Value {
    corps(&moi.get(&format!("{API}/conversations")).await)
}

pub(crate) async fn groupe(app: &TestApp, moi: &mut Client, titre: &str, gens: &[&str]) -> i64 {
    let mut users = Vec::new();
    for g in gens {
        users.push(app.user_id(g).await);
    }
    let r = moi
        .post_json(
            &format!("{API}/groups"),
            &json!({ "title": titre, "users": users }),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    corps(&r)["id"].as_i64().unwrap()
}

pub(crate) async fn repondre(moi: &mut Client, conversation: i64, accept: bool) -> StatusCode {
    moi.post_json(
        &format!("{API}/conversations/{conversation}/answer"),
        &json!({ "accept": accept }),
    )
    .await
    .status
}

async fn supprimer_compte(moi: &mut Client) {
    let r = moi
        .post(
            "/settings/donnees/supprimer",
            &[("password", crate::common::PASSWORD)],
        )
        .await;
    assert_eq!(r.location(), "/login?compte=supprime", "{}", r.body);
}

pub(crate) async fn compter(app: &TestApp, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn canal(addr: SocketAddr, client: &Client, origine: &str) -> Result<Ws, StatusCode> {
    let mut requete = format!("ws://{addr}{API}/live")
        .into_client_request()
        .unwrap();
    requete
        .headers_mut()
        .insert("cookie", client.cookie_header().parse().unwrap());
    requete
        .headers_mut()
        .insert("origin", origine.parse().unwrap());
    match tokio_tungstenite::connect_async(requete).await {
        Ok((ws, _)) => Ok(ws),
        Err(tungstenite::Error::Http(r)) => Err(StatusCode::from_u16(r.status().as_u16()).unwrap()),
        Err(autre) => panic!("connexion : {autre}"),
    }
}

/// Prochain événement de ce type ; `Null` s'il n'arrive rien en une seconde.
async fn evenement<S>(ws: &mut S, genre: &str) -> Value
where
    S: futures_util::Stream<Item = Result<Message, tungstenite::Error>> + Unpin,
{
    let attente = async {
        while let Some(Ok(message)) = ws.next().await {
            if let Message::Text(texte) = message {
                let v: Value = serde_json::from_str(&texte).unwrap();
                if v["type"] == genre {
                    return v;
                }
            }
        }
        Value::Null
    };
    tokio::time::timeout(Duration::from_secs(1), attente)
        .await
        .unwrap_or(Value::Null)
}

#[tokio::test]
async fn eteinte_rien_ne_se_voit_ni_ne_repond() {
    let (app, a, _) = deux_ecoles().await;
    dashu::annuaire::regler(&app.state.db, a, true)
        .await
        .unwrap();
    nommer(&app, A2, "Bruno").await;
    let mut aline = app.logged_in(A1).await;
    for page in ["/mon-ecole", "/plus", "/settings/notifications"] {
        let html = aline.get(page).await.body;
        assert!(!html.contains("/messages"), "{page}");
        assert!(!html.contains("name=\"messages\""), "{page}");
    }
    assert!(
        aline
            .get("/settings/barre")
            .await
            .body
            .contains("<small>bientôt</small>")
    );
    for chemin in ["/messages", "/messages/1"] {
        assert_eq!(aline.get(chemin).await.status, StatusCode::NOT_FOUND);
    }
    let bruno = app.user_id(A2).await;
    for r in [
        aline.get(&format!("{API}/conversations")).await,
        aline
            .post_json(&format!("{API}/conversations"), &json!({ "user": bruno }))
            .await,
        aline.post(&format!("/messages/ecrire/{bruno}"), &[]).await,
    ] {
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
    // Le raccourci ne s'enregistre pas.
    aline
        .post(
            "/settings/tabs",
            &[("tab_messages", "on"), ("tab_notes", "on")],
        )
        .await;
    let tabs: Option<String> = sqlx::query_scalar("SELECT mobile_tabs FROM users WHERE email = ?")
        .bind(A1)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(tabs.as_deref(), Some("notes"));
}

#[tokio::test]
async fn un_compte_personnel_a_messages_mais_pas_par_l_api_v1() {
    let app = ecoles().await;
    let mut alice = app.logged_in(ALICE).await;
    assert_eq!(alice.get("/messages").await.status, StatusCode::OK);
    // Première ligne de la page Plus.
    let plus = alice.get("/plus").await.body;
    let plus = &plus[plus.find("<main").unwrap()..];
    let ligne = plus.find("class=\"ios-row").unwrap();
    assert!(plus[ligne..].starts_with("class=\"ios-row has-icon\" href=\"/messages\""));
    let (statut, _) = app
        .api(
            Method::GET,
            "/api/v1/messaging/conversations",
            None,
            Some(API_TOKEN),
        )
        .await;
    assert_eq!(statut, StatusCode::NOT_FOUND);
    let mut anonyme = app.client();
    let r = anonyme.get(&format!("{API}/conversations")).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn la_page_plus_dit_les_messages_a_lire() {
    let app = ecoles().await;
    let (mut aline, mut bruno) = (ouvrir(&app, A1).await, ouvrir(&app, A2).await);
    let c = a_deux(&app, &mut aline, A2).await;
    dire(&mut aline, c, "un").await;
    dire(&mut aline, c, "deux").await;
    // Même nombre que la barre latérale, avec le texte du lecteur d'écran.
    let plus = bruno.get("/plus").await.body;
    assert!(plus.contains("<b class=\"nav-n\">2<span class=\"sr-only\"> à lire</span></b>"));
    // Rien à lire : pas de pastille sur la ligne.
    let plus = aline.get("/plus").await.body;
    assert!(!plus.contains("<b class=\"nav-n\">"));
}

#[tokio::test]
async fn une_conversation_par_paire_lue_non_lue_et_dans_l_ordre() {
    let app = ecoles().await;
    let (mut aline, mut bruno) = (ouvrir(&app, A1).await, ouvrir(&app, A2).await);
    let c = a_deux(&app, &mut aline, A2).await;
    // Vide, elle n'existe pas encore pour l'autre.
    assert_eq!(liste(&mut bruno).await["conversations"], json!([]));
    assert_eq!(a_deux(&app, &mut bruno, A1).await, c);
    dire(&mut aline, c, "un").await;
    let deux = dire(&mut aline, c, "deux").await;
    let l = liste(&mut bruno).await;
    assert_eq!(l["unread"], 2);
    assert_eq!(l["conversations"][0]["title"], "Aline Test");
    assert_eq!(l["conversations"][0]["preview"], "deux");
    let page = bruno.get("/messages").await;
    assert!(page.body.contains("<span data-n>2</span>"));
    assert_eq!(textes(&lire(&mut bruno, c).await), ["un", "deux"]);
    let lu = bruno
        .post_json(
            &format!("{API}/conversations/{c}/read"),
            &json!({ "up_to": deux + 1000 }),
        )
        .await;
    assert_eq!(lu.status, StatusCode::NO_CONTENT);
    assert_eq!(liste(&mut bruno).await["unread"], 0);
    let vue = lire(&mut aline, c).await;
    let membre = vue["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "Bruno Test")
        .unwrap();
    assert_eq!(membre["read"], deux, "jamais au-delà du dernier message");
    // Jamais d'adresse, nulle part.
    assert!(!vue.to_string().contains("@ecole-a.test"));
}

/// Ce que `moi` voit de la lecture de `autre` dans cette conversation.
async fn lu_par(app: &TestApp, moi: &mut Client, conversation: i64, autre: &str) -> Value {
    let id = app.user_id(autre).await;
    lire(moi, conversation).await["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == id)
        .unwrap()["read"]
        .clone()
}

#[tokio::test]
async fn lu_se_coupe_dans_les_deux_sens() {
    let app = ecoles().await;
    let (mut aline, mut bruno, mut emile) = (
        ouvrir(&app, A1).await,
        ouvrir(&app, A2).await,
        ouvrir(&app, A3).await,
    );
    let c = a_deux(&app, &mut aline, A2).await;
    let g = groupe(&app, &mut aline, "Trois", &[A2, A3]).await;
    repondre(&mut bruno, g, true).await;
    repondre(&mut emile, g, true).await;
    dire(&mut aline, c, "question").await;
    let r = dire(&mut bruno, c, "réponse").await;
    let e = dire(&mut emile, g, "coucou").await;
    assert_eq!(lu_par(&app, &mut aline, c, A2).await, r);

    // Bruno coupe le sien, par la case du site : ni montré, ni vu.
    let coupe = bruno.post("/settings/profil/messages-lus", &[]).await;
    assert_eq!(coupe.status, StatusCode::SEE_OTHER);
    for conversation in [c, g] {
        assert!(lu_par(&app, &mut aline, conversation, A2).await.is_null());
        assert!(lu_par(&app, &mut bruno, conversation, A1).await.is_null());
        // Il garde le sien : c'est lui qui compte ses non-lus.
        assert!(lu_par(&app, &mut bruno, conversation, A2).await.is_i64());
    }
    // Entre les deux autres, rien ne change.
    assert_eq!(lu_par(&app, &mut aline, g, A3).await, e);

    // Le canal se tait aussi, dans les deux sens.
    let addr = app.serve().await;
    let origine = format!("http://{addr}");
    let mut ws_aline = canal(addr, &aline, &origine).await.unwrap();
    let mut ws_bruno = canal(addr, &bruno, &origine).await.unwrap();
    assert_eq!(evenement(&mut ws_aline, "ready").await["type"], "ready");
    assert_eq!(evenement(&mut ws_bruno, "ready").await["type"], "ready");
    for qui in [&mut bruno, &mut aline] {
        let r = qui
            .post_json(
                &format!("{API}/conversations/{g}/read"),
                &json!({ "up_to": e }),
            )
            .await;
        assert_eq!(r.status, StatusCode::NO_CONTENT);
    }
    // Chacun ne reçoit que sa propre lecture.
    let (id_aline, id_bruno) = (app.user_id(A1).await, app.user_id(A2).await);
    assert_eq!(evenement(&mut ws_aline, "read").await["user"], id_aline);
    assert!(evenement(&mut ws_aline, "read").await.is_null());
    assert_eq!(evenement(&mut ws_bruno, "read").await["user"], id_bruno);
    assert!(evenement(&mut ws_bruno, "read").await.is_null());

    // Rallumé par l'API : de nouveau montré et vu.
    let reglage = format!("{API}/settings");
    assert_eq!(corps(&bruno.get(&reglage).await)["read_receipts"], false);
    let r = bruno
        .json(Method::PUT, &reglage, &json!({ "read_receipts": true }))
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert!(lu_par(&app, &mut aline, c, A2).await.is_i64());
    assert!(lu_par(&app, &mut bruno, c, A1).await.is_i64());
}

#[tokio::test]
async fn un_envoi_rejoue_ne_fait_pas_de_doublon() {
    let app = ecoles().await;
    let (mut aline, mut bruno) = (ouvrir(&app, A1).await, ouvrir(&app, A2).await);
    let c = a_deux(&app, &mut aline, A2).await;
    let premier = corps(&envoyer(&mut aline, c, "bonjour", "cle-de-test-1").await);
    let rejoue = corps(&envoyer(&mut aline, c, "bonjour", "cle-de-test-1").await);
    assert_eq!(premier["id"], rejoue["id"]);
    assert_eq!(textes(&lire(&mut bruno, c).await), ["bonjour"]);
    // La clé d'un autre compte n'interfère pas ; la mienne ne sert pas ailleurs.
    assert_eq!(
        envoyer(&mut bruno, c, "salut", "cle-de-test-1")
            .await
            .status,
        StatusCode::OK
    );
    let d = a_deux(&app, &mut aline, A3).await;
    assert_eq!(
        envoyer(&mut aline, d, "ailleurs", "cle-de-test-1")
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    for cle in ["court", "avec espace ici", &"x".repeat(65)] {
        assert_eq!(
            envoyer(&mut aline, c, "x", cle).await.status,
            StatusCode::BAD_REQUEST
        );
    }
}

#[tokio::test]
async fn deux_ecoles_ne_se_parlent_jamais() {
    let app = ecoles().await;
    let (mut aline, mut zoe) = (ouvrir(&app, A1).await, ouvrir(&app, B1).await);
    let id_zoe = app.user_id(B1).await;
    let gens = corps(&aline.get(&format!("{API}/people")).await).to_string();
    assert!(gens.contains("Bruno") && !gens.contains("Zoe"), "{gens}");
    let r = aline
        .post_json(&format!("{API}/conversations"), &json!({ "user": id_zoe }))
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = aline
        .post_json(
            &format!("{API}/groups"),
            &json!({ "title": "Mixte", "users": [id_zoe] }),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(compter(&app, "SELECT count(*) FROM conversations").await, 0);

    let c = a_deux(&app, &mut aline, A2).await;
    dire(&mut aline, c, "entre nous").await;
    assert_eq!(
        zoe.get(&format!("/messages/{c}")).await.status,
        StatusCode::NOT_FOUND
    );
    // La base refuse aussi, et l'invariant du démarrage voit une ligne forcée.
    let force =
        "INSERT INTO conversation_membres (conversation_id, user_id, created_at) VALUES (?, ?, 0)";
    assert!(
        sqlx::query(force)
            .bind(c)
            .bind(id_zoe)
            .execute(&app.state.db)
            .await
            .is_err()
    );
    sqlx::query("DROP TRIGGER conversation_membres_meme_org")
        .execute(&app.state.db)
        .await
        .unwrap();
    sqlx::query(force)
        .bind(c)
        .bind(id_zoe)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        dashu::organisations::croisements(&app.state.db)
            .await
            .unwrap(),
        [(id_zoe, c)]
    );
    // Même là, l'école de la conversation n'est pas la sienne : rien à lire.
    assert_eq!(
        zoe.get(&format!("{API}/conversations/{c}")).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn la_conversation_d_un_autre_n_existe_pas() {
    let app = ecoles().await;
    let (mut aline, mut emile) = (ouvrir(&app, A1).await, ouvrir(&app, A3).await);
    let c = a_deux(&app, &mut aline, A2).await;
    let m = dire(&mut aline, c, "secret").await;
    let bruno = app.user_id(A2).await;
    let conv = format!("{API}/conversations/{c}");
    let msg = format!("{API}/messages/{m}");
    let essais = [
        (Method::GET, conv.clone(), json!(null)),
        (Method::PATCH, conv.clone(), json!({ "title": "x" })),
        (
            Method::POST,
            format!("{conv}/messages"),
            json!({ "text": "x", "key": "abcdefgh" }),
        ),
        (Method::POST, format!("{conv}/read"), json!({ "up_to": m })),
        (
            Method::POST,
            format!("{conv}/mute"),
            json!({ "muted": true }),
        ),
        (
            Method::POST,
            format!("{conv}/answer"),
            json!({ "accept": true }),
        ),
        (Method::POST, format!("{conv}/leave"), json!(null)),
        (
            Method::POST,
            format!("{conv}/members"),
            json!({ "users": [bruno] }),
        ),
        (
            Method::DELETE,
            format!("{conv}/members/{bruno}"),
            json!(null),
        ),
        (Method::PATCH, msg.clone(), json!({ "text": "x" })),
        (Method::DELETE, msg.clone(), json!(null)),
        (
            Method::PUT,
            format!("{msg}/reaction"),
            json!({ "emoji": "👍" }),
        ),
    ];
    for (methode, chemin, corps) in essais {
        let r = emile.json(methode.clone(), &chemin, &corps).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{methode} {chemin}");
        assert!(!r.body.contains("secret"));
    }
    for page in [
        format!("/messages/{c}"),
        format!("/signaler/message/{m}"),
        format!("/signaler/conversation/{c}"),
    ] {
        assert_eq!(emile.get(&page).await.status, StatusCode::NOT_FOUND);
    }
    // Le message d'autrui, dans sa propre conversation : ni modifié ni supprimé.
    let mut bruno = ouvrir(&app, A2).await;
    for (methode, corps) in [
        (Method::PATCH, json!({ "text": "faux" })),
        (Method::DELETE, json!(null)),
    ] {
        assert_eq!(
            bruno.json(methode, &msg, &corps).await.status,
            StatusCode::NOT_FOUND
        );
    }
    assert_eq!(textes(&lire(&mut bruno, c).await), ["secret"]);
}

#[tokio::test]
async fn le_premier_message_demande_l_annuaire_ou_un_espace_commun() {
    let app = ecoles().await;
    let mut aline = ouvrir(&app, A1).await;
    let bruno = app.user_id(A2).await;
    let caches = sqlx::query("UPDATE users SET trouvable = 0 WHERE id = ?").bind(bruno);
    caches.execute(&app.state.db).await.unwrap();
    let ecrire = json!({ "user": bruno });
    let chemin = format!("{API}/conversations");
    assert_eq!(
        aline.post_json(&chemin, &ecrire).await.status,
        StatusCode::NOT_FOUND
    );
    // Un compte a ses espaces à sa première connexion.
    app.logged_in(A2).await;
    app.share_space(A1, "ecole", A2).await;
    let c = a_deux(&app, &mut aline, A2).await;
    dire(&mut aline, c, "projet").await;
    // Une conversation commencée continue sans espace commun.
    sqlx::query("DELETE FROM space_members")
        .execute(&app.state.db)
        .await
        .unwrap();
    dire(&mut aline, c, "encore").await;
}

#[tokio::test]
async fn repondre_reagir_modifier_supprimer() {
    let app = ecoles().await;
    let (mut aline, mut bruno) = (ouvrir(&app, A1).await, ouvrir(&app, A2).await);
    let c = a_deux(&app, &mut aline, A2).await;
    let m = dire(&mut aline, c, "<script>alert(1)</script>").await;
    let r = bruno
        .post_json(
            &format!("{API}/conversations/{c}/messages"),
            &json!({ "text": "vu", "key": "reponse-1", "reply_to": m }),
        )
        .await;
    assert_eq!(corps(&r)["reply_to"]["id"], m);
    // Dans la page, le texte reste dans un attribut échappé.
    let page = bruno.get(&format!("/messages/{c}")).await.body;
    assert!(!page.contains("<script>alert"));

    let reaction = format!("{API}/messages/{m}/reaction");
    for emoji in ["👍", "🎉"] {
        bruno
            .json(Method::PUT, &reaction, &json!({ "emoji": emoji }))
            .await;
    }
    assert_eq!(
        bruno
            .json(Method::PUT, &reaction, &json!({ "emoji": "texte" }))
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    let vue = lire(&mut aline, c).await;
    let reactions = vue["messages"][0]["reactions"].as_array().unwrap();
    assert_eq!(reactions.len(), 1, "une par personne");
    assert_eq!(reactions[0]["emoji"], "🎉");

    let message = format!("{API}/messages/{m}");
    let r = aline
        .json(Method::PATCH, &message, &json!({ "text": "corrigé" }))
        .await;
    assert_eq!(corps(&r)["edited"], true);
    let r = aline.json(Method::DELETE, &message, &json!(null)).await;
    assert_eq!(corps(&r)["deleted"], true);
    assert_eq!(
        compter(
            &app,
            "SELECT count(*) FROM messages WHERE corps LIKE '%corrig%'"
        )
        .await,
        0,
        "le texte quitte la base"
    );
    let vue = lire(&mut bruno, c).await;
    assert_eq!(vue["messages"][1]["reply_to"]["text"], "Message supprimé");
    assert_eq!(vue["messages"][0]["reactions"], json!([]));
    assert_eq!(
        aline
            .json(Method::PATCH, &message, &json!({ "text": "retour" }))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn un_groupe_s_accepte_et_ne_montre_que_la_suite() {
    let app = ecoles().await;
    let (mut aline, mut bruno, mut emile) = (
        ouvrir(&app, A1).await,
        ouvrir(&app, A2).await,
        ouvrir(&app, A3).await,
    );
    let g = groupe(&app, &mut aline, "Projet web", &[A2, A3]).await;
    let avant = dire(&mut aline, g, "secret de la veille").await;
    // Invité : rien de lisible.
    let l = liste(&mut bruno).await;
    assert_eq!(l["conversations"][0]["state"], "invite");
    assert_eq!(l["conversations"][0]["preview"], "");
    assert_eq!(l["unread"], 1);
    assert_eq!(
        bruno.get(&format!("{API}/conversations/{g}")).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(repondre(&mut bruno, g, true).await, StatusCode::NO_CONTENT);
    assert!(textes(&lire(&mut bruno, g).await).is_empty());
    // Une citation d'avant l'arrivée ne le laisse pas passer non plus.
    aline
        .post_json(
            &format!("{API}/conversations/{g}/messages"),
            &json!({ "text": "suite", "key": "citation-1", "reply_to": avant }),
        )
        .await;
    let vue = lire(&mut bruno, g).await;
    assert_eq!(textes(&vue), ["suite"]);
    assert!(!vue.to_string().contains("secret de la veille"), "{vue}");
    assert_eq!(
        bruno
            .json(
                Method::PUT,
                &format!("{API}/messages/{avant}/reaction"),
                &json!({ "emoji": "👍" })
            )
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    // Refuser : plus d'invitation possible dans ce groupe.
    assert_eq!(repondre(&mut emile, g, false).await, StatusCode::NO_CONTENT);
    assert_eq!(liste(&mut emile).await["conversations"], json!([]));
    let membres = format!("{API}/conversations/{g}/members");
    let encore = json!({ "users": [app.user_id(A3).await] });
    assert_eq!(
        aline.post_json(&membres, &encore).await.status,
        StatusCode::BAD_REQUEST
    );
    // Un simple membre n'invite, ne retire et ne renomme pas.
    assert_eq!(
        bruno.post_json(&membres, &encore).await.status,
        StatusCode::NOT_FOUND
    );
    let id_aline = app.user_id(A1).await;
    assert_eq!(
        bruno.delete(&format!("{membres}/{id_aline}")).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn apres_un_depart_plus_rien_et_la_main_passe() {
    let app = ecoles().await;
    let (mut aline, mut bruno, mut emile) = (
        ouvrir(&app, A1).await,
        ouvrir(&app, A2).await,
        ouvrir(&app, A3).await,
    );
    let g = groupe(&app, &mut aline, "Révisions", &[A2, A3]).await;
    repondre(&mut bruno, g, true).await;
    repondre(&mut emile, g, true).await;
    dire(&mut aline, g, "bonjour à tous").await;
    let quitter = format!("{API}/conversations/{g}/leave");
    assert_eq!(
        aline.post_json(&quitter, &json!(null)).await.status,
        StatusCode::NO_CONTENT
    );
    dire(&mut bruno, g, "elle est partie").await;
    assert_eq!(
        aline.get(&format!("/messages/{g}")).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(liste(&mut aline).await["conversations"], json!([]));
    assert_eq!(
        envoyer(&mut aline, g, "encore moi", "abcdefgh")
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    // Bruno, le plus ancien, est responsable : il renomme et retire.
    assert_eq!(lire(&mut bruno, g).await["owner"], true);
    let conv = format!("{API}/conversations/{g}");
    assert_eq!(
        bruno
            .json(Method::PATCH, &conv, &json!({ "title": "Partiels" }))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    // Le nom d'un groupe refuse une insulte ; un message, non.
    assert_eq!(
        bruno
            .json(Method::PATCH, &conv, &json!({ "title": "Les connards" }))
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    dire(&mut bruno, g, "quel connard").await;
    let id_emile = app.user_id(A3).await;
    assert_eq!(
        bruno
            .delete(&format!("{conv}/members/{id_emile}"))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(emile.get(&conv).await.status, StatusCode::NOT_FOUND);
    // Le dernier parti emporte le groupe.
    bruno.post_json(&quitter, &json!(null)).await;
    assert_eq!(compter(&app, "SELECT count(*) FROM conversations").await, 0);
    assert_eq!(compter(&app, "SELECT count(*) FROM messages").await, 0);
}

#[tokio::test]
async fn trente_personnes_au_plus_dans_un_groupe() {
    let app = ecoles().await;
    let mut aline = ouvrir(&app, A1).await;
    let ecole: i64 = sqlx::query_scalar("SELECT organisation_id FROM users WHERE email = ?")
        .bind(A1)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let mut gens = Vec::new();
    for n in 0..30 {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO users (email, first_name, username, organisation_id, created_at)
             VALUES (?, ?, ?, ?, 0) RETURNING id",
        )
        .bind(format!("e{n}@ecole-a.test"))
        .bind(format!("Eleve{n}"))
        .bind(format!("eleve.n{n}"))
        .bind(ecole)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
        gens.push(id);
    }
    let chemin = format!("{API}/groups");
    let r = aline
        .post_json(&chemin, &json!({ "title": "Trop", "users": gens }))
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = aline
        .post_json(&chemin, &json!({ "title": "Plein", "users": gens[..29] }))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let g = corps(&r)["id"].as_i64().unwrap();
    let r = aline
        .post_json(
            &format!("{API}/conversations/{g}/members"),
            &json!({ "users": [gens[29]] }),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "la 31e personne");
}

#[tokio::test]
async fn bloquer_coupe_le_tete_a_tete_dans_les_deux_sens() {
    let app = ecoles().await;
    let (mut aline, mut bruno, mut emile) = (
        ouvrir(&app, A1).await,
        ouvrir(&app, A2).await,
        ouvrir(&app, A3).await,
    );
    let c = a_deux(&app, &mut aline, A2).await;
    let m = dire(&mut aline, c, "avant").await;
    let g = groupe(&app, &mut emile, "Classe", &[A1, A2]).await;
    repondre(&mut aline, g, true).await;
    repondre(&mut bruno, g, true).await;
    let id_aline = app.user_id(A1).await;
    let id_bruno = app.user_id(A2).await;
    // Même hors de l'annuaire, la conversation suffit pour bloquer.
    sqlx::query("UPDATE users SET trouvable = 0 WHERE id = ?")
        .bind(id_aline)
        .execute(&app.state.db)
        .await
        .unwrap();
    let r = bruno.post(&format!("/bloquer/{id_aline}"), &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);

    for (qui, cle) in [
        (&mut aline, "apres-blocage-a"),
        (&mut bruno, "apres-blocage-b"),
    ] {
        let r = envoyer(qui, c, "après", cle).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST);
        assert!(!r.body.contains("bloqu"), "refus neutre : {}", r.body);
    }
    // Ni par une modification, ni par une réaction ; supprimer reste possible.
    let msg = format!("{API}/messages/{m}");
    let r = aline
        .json(Method::PATCH, &msg, &json!({ "text": "contourné" }))
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = aline
        .json(
            Method::PUT,
            &format!("{msg}/reaction"),
            &json!({ "emoji": "👍" }),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(textes(&lire(&mut bruno, c).await), ["avant"]);
    // Seul celui qui a bloqué le voit.
    assert_eq!(lire(&mut bruno, c).await["state"], "blocked");
    assert_eq!(lire(&mut aline, c).await["state"], "open");
    assert_eq!(
        aline.json(Method::DELETE, &msg, &json!(null)).await.status,
        StatusCode::OK
    );
    // La base refuse, même sans passer par l'application.
    assert!(
        sqlx::query(
            "INSERT INTO messages (conversation_id, auteur_id, corps, created_at) VALUES (?, ?, 'x', 0)"
        )
        .bind(c)
        .bind(id_aline)
        .execute(&app.state.db)
        .await
        .is_err()
    );
    // Dans un groupe déjà commun, rien ne change ; pas de nouveau groupe.
    dire(&mut aline, g, "dans le groupe").await;
    assert_eq!(textes(&lire(&mut bruno, g).await), ["dans le groupe"]);
    let r = aline
        .post_json(
            &format!("{API}/groups"),
            &json!({ "title": "Piège", "users": [id_bruno] }),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn un_compte_suspendu_n_atteint_ni_les_messages_ni_leur_canal() {
    let app = ecoles().await;
    let (mut aline, mut bruno) = (ouvrir(&app, A1).await, ouvrir(&app, A2).await);
    let c = a_deux(&app, &mut aline, A2).await;
    dire(&mut aline, c, "avant").await;
    let addr = app.serve().await;
    let origine = format!("http://{addr}");
    let mut ws = canal(addr, &bruno, &origine).await.unwrap();
    assert_eq!(evenement(&mut ws, "ready").await["type"], "ready");

    let id_bruno = app.user_id(A2).await;
    sqlx::query("UPDATE users SET suspended_at = 1, suspension_motif = 'essai' WHERE id = ?")
        .bind(id_bruno)
        .execute(&app.state.db)
        .await
        .unwrap();
    // Le canal déjà ouvert ne reçoit plus rien, tout de suite, et ne tient plus.
    let g = groupe(&app, &mut aline, "Sans lui", &[A3]).await;
    dire(&mut aline, g, "autre").await;
    let refuse = envoyer(&mut aline, c, "pendant", "suspendu-1").await;
    assert_eq!(refuse.status, StatusCode::BAD_REQUEST);
    assert!(evenement(&mut ws, "message").await.is_null());
    let session: String =
        sqlx::query_scalar("SELECT session_id FROM user_sessions WHERE user_id = ?")
            .bind(id_bruno)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let preuve = Preuve::Session(session.parse().unwrap());
    assert!(!preuve.valable(&app.state, id_bruno).await);

    // Sa session d'avant, puis une nouvelle : seulement /suspendu.
    let mut revenu = app.client();
    revenu.login(A2, crate::common::PASSWORD).await;
    for client in [&mut bruno, &mut revenu] {
        for chemin in [
            "/messages".to_string(),
            format!("/messages/{c}"),
            format!("{API}/conversations"),
            format!("{API}/conversations/{c}"),
            format!("{API}/live"),
        ] {
            let r = client.get(&chemin).await;
            assert_eq!(r.status, StatusCode::SEE_OTHER, "{chemin}");
            assert_eq!(r.location(), "/suspendu", "{chemin}");
        }
        assert!(canal(addr, client, &origine).await.is_err());
    }
    // Réactivé, la preuve redevient bonne : c'est bien la suspension qui coupait.
    sqlx::query("UPDATE users SET suspended_at = NULL WHERE id = ?")
        .bind(id_bruno)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert!(preuve.valable(&app.state, id_bruno).await);
    // Session fermée : le canal tombe aussi.
    sqlx::query("DELETE FROM sessions")
        .execute(&app.state.db)
        .await
        .unwrap();
    assert!(!preuve.valable(&app.state, id_bruno).await);
}

#[tokio::test]
async fn le_canal_previent_et_ne_montre_que_ses_conversations() {
    let app = ecoles().await;
    let (mut aline, bruno, emile) = (
        ouvrir(&app, A1).await,
        ouvrir(&app, A2).await,
        ouvrir(&app, A3).await,
    );
    let c = a_deux(&app, &mut aline, A2).await;
    let addr = app.serve().await;
    let origine = format!("http://{addr}");
    // Une page d'un autre site ne l'ouvre pas avec le cookie.
    assert_eq!(
        canal(addr, &bruno, "https://autre.test").await.err(),
        Some(StatusCode::FORBIDDEN)
    );
    let mut ws_aline = canal(addr, &aline, &origine).await.unwrap();
    let mut ws_bruno = canal(addr, &bruno, &origine).await.unwrap();
    let mut ws_emile = canal(addr, &emile, &origine).await.unwrap();
    for ws in [&mut ws_aline, &mut ws_bruno, &mut ws_emile] {
        assert_eq!(evenement(ws, "ready").await["type"], "ready");
    }
    dire(&mut aline, c, "en direct").await;
    assert_eq!(
        evenement(&mut ws_bruno, "message").await["message"]["text"],
        "en direct"
    );
    assert!(evenement(&mut ws_emile, "message").await.is_null());
    // « écrit… » : l'autre le voit, pas soi, et pas depuis dehors.
    let ecrit = json!({ "type": "typing", "conversation": c }).to_string();
    ws_emile
        .send(Message::Text(ecrit.clone().into()))
        .await
        .unwrap();
    assert!(evenement(&mut ws_bruno, "typing").await.is_null());
    ws_aline.send(Message::Text(ecrit.into())).await.unwrap();
    assert_eq!(
        evenement(&mut ws_bruno, "typing").await["name"],
        "Aline Test"
    );
    assert!(evenement(&mut ws_aline, "typing").await.is_null());
}

#[tokio::test]
async fn la_notification_ne_dit_pas_le_message() {
    let app = ecoles().await;
    let (mut aline, mut bruno) = (ouvrir(&app, A1).await, ouvrir(&app, A2).await);
    let (origine, recus) = fake_service(&app).await;
    let mut appareil = device();
    let r = bruno
        .post_json(
            "/settings/notifications/abonnement",
            &subscription(&format!("{origine}/bruno"), &appareil),
        )
        .await;
    assert!(r.status.is_success(), "{} {}", r.status, r.body);
    let c = a_deux(&app, &mut aline, A2).await;
    dire(&mut aline, c, "ornithorynque").await;
    dire(&mut aline, c, "deuxième").await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    let envois = recus.lock().unwrap().clone();
    assert_eq!(envois.len(), 1, "une par conversation et par minute");
    let charge = crate::common::decrypt(&mut appareil, &envois[0].2).to_string();
    assert!(charge.contains("Aline Test t'a écrit"), "{charge}");
    assert!(charge.contains(&format!("/messages/{c}")));
    assert!(!charge.contains("ornithorynque"));
}

#[tokio::test]
async fn signaler_un_message_emporte_une_copie_et_l_administrateur_le_retire() {
    let app = ecoles().await;
    let (mut aline, mut bruno) = (ouvrir(&app, A1).await, ouvrir(&app, A2).await);
    let c = a_deux(&app, &mut aline, A2).await;
    dire(&mut aline, c, "contexte utile").await;
    let m = dire(&mut aline, c, "message pénible").await;
    assert_eq!(
        aline.get(&format!("/signaler/message/{m}")).await.status,
        StatusCode::NOT_FOUND,
        "on ne signale pas son propre message"
    );
    let r = bruno
        .post(
            &format!("/signaler/message/{m}"),
            &[("motif", "harcelement"), ("passage", "inventé")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    // La copie est scellée, et reste après la suppression par l'auteur.
    let (id, brut): (i64, String) =
        sqlx::query_as("SELECT id, passage FROM signalements WHERE cible_type = 'message'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert!(!brut.contains("pénible"));
    let mut admin = app.logged_in(ALICE).await;
    let page = admin.get("/settings/instance/signalements").await.body;
    assert!(page.contains("message pénible") && page.contains("contexte utile"));
    assert!(!page.contains("inventé"));
    let r = admin
        .post(
            &format!("/settings/instance/signalements/{id}"),
            &[("action", "retirer"), ("raison", "Harcèlement")],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(textes(&lire(&mut bruno, c).await), ["contexte utile", ""]);
    // La conversation se signale aussi, et vise l'autre.
    bruno
        .post(
            &format!("/signaler/conversation/{c}"),
            &[("motif", "harcelement")],
        )
        .await;
    let vise: i64 =
        sqlx::query_scalar("SELECT vise_id FROM signalements WHERE cible_type = 'conversation'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(vise, app.user_id(A1).await);
}

/// Combien de signalements l'administrateur de Survol peut lire.
async fn lisibles(app: &TestApp) -> i64 {
    compter(app, "SELECT count(*) FROM signalements_admin").await
}

#[tokio::test]
async fn un_signalement_ne_revient_jamais_a_l_administrateur_en_cause() {
    let app = ecoles().await;
    let (mut aline, mut bruno, mut emile) = (
        ouvrir(&app, A1).await,
        ouvrir(&app, A2).await,
        ouvrir(&app, A3).await,
    );
    let g = groupe(&app, &mut aline, "Classe", &[A2, A3]).await;
    repondre(&mut bruno, g, true).await;
    repondre(&mut emile, g, true).await;
    let c = a_deux(&app, &mut aline, A2).await;
    let m = dire(&mut aline, c, "message à charge").await;
    dire(&mut emile, g, "dans le groupe").await;
    let motif = [("motif", "harcelement")];
    let accord = [("motif", "harcelement"), ("accord", "1"), ("texte", "aide")];
    let (sur_message, sur_groupe, sur_conversation) = (
        format!("/signaler/message/{m}"),
        format!("/signaler/conversation/{g}"),
        format!("/signaler/conversation/{c}"),
    );

    // Un groupe se signale entier, sans viser personne.
    for quoi in [&sur_message, &sur_groupe] {
        bruno.post(quoi, &motif).await;
    }
    assert_eq!(lisibles(&app).await, 2);

    // Aline se révèle être le compte d'élève d'un administrateur : les deux
    // disparaissent pour lui (referent = 2), même si la marque est retirée.
    for on in [true, false, true] {
        dashu::signalements::regler_compte_admin(&app.state.db, A1, on)
            .await
            .unwrap();
        assert_eq!(lisibles(&app).await, 0, "marque : {on}");
    }

    // Un message d'Emile dans ce groupe, où l'administrateur est membre sans
    // être visé : pas chez lui non plus.
    let insulte = dire(&mut emile, g, "insulte").await;
    bruno
        .post(&format!("/signaler/message/{insulte}"), &motif)
        .await;
    assert_eq!(lisibles(&app).await, 0);

    // La même phrase partout.
    for quoi in [&sur_groupe, &sur_conversation] {
        let page = bruno.get(quoi).await.body;
        assert!(page.contains("L'administrateur de Survol ne le verra pas"));
        assert!(page.contains("Survol ne dit pas à la personne concernée qui a signalé."));
        assert!(!page.contains("vise un administrateur"));
    }

    // Ensuite : rien sans accord, puis au référent seul, sans extrait.
    for quoi in [&sur_message, &sur_groupe, &sur_conversation] {
        let avant = compter(&app, "SELECT count(*) FROM signalements").await;
        bruno.post(quoi, &motif).await;
        assert_eq!(
            compter(&app, "SELECT count(*) FROM signalements").await,
            avant,
            "sans accord : {quoi}"
        );
        bruno.post(quoi, &accord).await;
        assert_eq!(
            compter(
                &app,
                "SELECT count(*) FROM signalements WHERE referent = 1 AND passage IS NULL"
            )
            .await,
            avant - 1,
            "{quoi}"
        );
    }
    assert_eq!(lisibles(&app).await, 0);
}

/// Bruno signale, dans un groupe, un message d'Emile écrit juste après un mot
/// d'Aline, qui quitte le groupe ensuite.
#[tokio::test]
async fn dans_l_extrait_ou_parti_l_administrateur_ne_lit_pas() {
    for marque_avant in [true, false] {
        let app = ecoles().await;
        let (mut aline, mut bruno, mut emile) = (
            ouvrir(&app, A1).await,
            ouvrir(&app, A2).await,
            ouvrir(&app, A3).await,
        );
        let g = groupe(&app, &mut bruno, "Classe", &[A1, A3]).await;
        repondre(&mut aline, g, true).await;
        repondre(&mut emile, g, true).await;
        dire(&mut aline, g, "mot d'Aline").await;
        let m = dire(&mut emile, g, "insulte").await;
        let marquer = || dashu::signalements::regler_compte_admin(&app.state.db, A1, true);
        let motif = [("motif", "harcelement")];
        let signaler = format!("/signaler/message/{m}");
        if !marque_avant {
            // Signalé, puis elle part, puis elle est marquée.
            bruno.post(&signaler, &motif).await;
            assert_eq!(lisibles(&app).await, 1);
        }
        aline
            .post_json(&format!("{API}/conversations/{g}/leave"), &json!(null))
            .await;
        marquer().await.unwrap();
        if marque_avant {
            // Partie et marquée ; elle n'est plus que dans l'extrait.
            bruno.post(&signaler, &motif).await;
            assert_eq!(compter(&app, "SELECT count(*) FROM signalements").await, 0);
        }
        assert_eq!(lisibles(&app).await, 0, "marquée avant : {marque_avant}");
    }
}

#[tokio::test]
async fn un_referent_du_groupe_ne_voit_pas_le_signalement() {
    let app = ecoles().await;
    let mut helene = ouvrir(&app, ADMIN_A).await;
    let (mut bruno, mut emile) = (ouvrir(&app, A2).await, ouvrir(&app, A3).await);
    let avec = groupe(&app, &mut bruno, "Avec elle", &[ADMIN_A, A3]).await;
    let sans = groupe(&app, &mut bruno, "Sans elle", &[A3]).await;
    repondre(&mut helene, avec, true).await;
    for g in [avec, sans] {
        repondre(&mut emile, g, true).await;
        bruno
            .post(
                &format!("/signaler/conversation/{g}"),
                &[("motif", "harcelement"), ("ecole", "1")],
            )
            .await;
    }
    let ecole: i64 = sqlx::query_scalar("SELECT organisation_id FROM users WHERE email = ?")
        .bind(ADMIN_A)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let lecteur = app.user_id(ADMIN_A).await;
    let vus = dashu::signalements::transmis(&app.state.db, ecole, lecteur)
        .await
        .unwrap_or_else(|_| panic!("signalements transmis"));
    assert_eq!(vus.len(), 1, "seulement celui du groupe sans elle");
}

#[tokio::test]
async fn un_invite_ne_connait_que_qui_l_invite() {
    let app = ecoles().await;
    let (mut aline, mut bruno, mut emile) = (
        ouvrir(&app, A1).await,
        ouvrir(&app, A2).await,
        ouvrir(&app, A3).await,
    );
    let g = groupe(&app, &mut aline, "Classe", &[A2, A3]).await;
    repondre(&mut bruno, g, true).await;
    // Personne dans l'annuaire : seule la conversation fait voir quelqu'un.
    sqlx::query("UPDATE users SET trouvable = 0")
        .execute(&app.state.db)
        .await
        .unwrap();
    let profil = |id: i64| format!("/signaler/profil/{id}");
    let (id_aline, id_bruno) = (app.user_id(A1).await, app.user_id(A2).await);
    assert_eq!(emile.get(&profil(id_aline)).await.status, StatusCode::OK);
    assert_eq!(
        emile.get(&profil(id_bruno)).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        emile.get(&format!("/bloquer/{id_bruno}")).await.status,
        StatusCode::NOT_FOUND
    );
    repondre(&mut emile, g, true).await;
    assert_eq!(emile.get(&profil(id_bruno)).await.status, StatusCode::OK);
}

#[tokio::test]
async fn lu_s_arrete_au_blocage_et_ne_depasse_pas_le_dernier_message() {
    let app = ecoles().await;
    let (mut aline, mut bruno) = (ouvrir(&app, A1).await, ouvrir(&app, A2).await);
    let c = a_deux(&app, &mut aline, A2).await;
    let m = dire(&mut aline, c, "un").await;
    let addr = app.serve().await;
    let mut ws = canal(addr, &aline, &format!("http://{addr}"))
        .await
        .unwrap();
    assert_eq!(evenement(&mut ws, "ready").await["type"], "ready");
    let chemin = format!("{API}/conversations/{c}/read");
    bruno
        .post_json(&chemin, &json!({ "up_to": 9_000_000_000_i64 }))
        .await;
    assert_eq!(evenement(&mut ws, "read").await["up_to"], m);
    assert_eq!(lu_par(&app, &mut aline, c, A2).await, m);

    // Bruno bloque Aline, puis lit : elle recharge et n'en voit rien.
    let deux = dire(&mut aline, c, "deux").await;
    let id_aline = app.user_id(A1).await;
    bruno.post(&format!("/bloquer/{id_aline}"), &[]).await;
    bruno.post_json(&chemin, &json!({ "up_to": deux })).await;
    assert!(evenement(&mut ws, "read").await.is_null());
    assert!(lu_par(&app, &mut aline, c, A2).await.is_null());
    assert!(lu_par(&app, &mut bruno, c, A1).await.is_null());
}

/// L'app iPhone : mêmes fonctions, et un canal qui tient au téléphone connecté,
/// pas à une session du site.
#[tokio::test]
async fn l_app_d_un_compte_d_ecole_lit_ecrit_et_se_coupe() {
    let app = ecoles().await;
    let ecole: i64 = sqlx::query_scalar("SELECT organisation_id FROM users WHERE email = ?")
        .bind(A1)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    dashu::appli::regler(&app.state.db, ecole, true)
        .await
        .unwrap();
    let (acces, _) = crate::app_connexion::telephone(&app, A1).await;
    let mut bruno = ouvrir(&app, A2).await;
    let c = a_deux(&app, &mut bruno, A1).await;
    dire(&mut bruno, c, "du site").await;
    const APP: &str = "/api/app/v1/messaging";
    let envoi = json!({ "text": "de l'iPhone", "key": "telephone-1" });
    let (statut, recu) = app
        .api(
            Method::POST,
            &format!("{APP}/conversations/{c}/messages"),
            Some(envoi),
            Some(&acces),
        )
        .await;
    assert_eq!(statut, StatusCode::OK, "{recu}");
    assert_eq!(
        textes(&lire(&mut bruno, c).await),
        ["du site", "de l'iPhone"]
    );

    let addr = app.serve().await;
    let connecter = async || {
        let mut requete = format!("ws://{addr}{APP}/live")
            .into_client_request()
            .unwrap();
        requete
            .headers_mut()
            .insert("authorization", format!("Bearer {acces}").parse().unwrap());
        tokio_tungstenite::connect_async(requete).await
    };
    let (mut ws, _) = connecter().await.expect("canal de l'app");
    assert_eq!(evenement(&mut ws, "ready").await["type"], "ready");
    dire(&mut bruno, c, "en direct").await;
    assert_eq!(
        evenement(&mut ws, "message").await["message"]["text"],
        "en direct"
    );

    // Revérifié au signe de vie : bon tant que le téléphone est connecté.
    let (user, autre) = (app.user_id(A1).await, app.user_id(A2).await);
    let autorisation: i64 =
        sqlx::query_scalar("SELECT id FROM app_autorisations WHERE user_id = ?")
            .bind(user)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let preuve = Preuve::App(autorisation);
    assert!(preuve.valable(&app.state, user).await);
    assert!(!preuve.valable(&app.state, autre).await);
    for (suspendu, vaut) in [("1", false), ("NULL", true)] {
        sqlx::query(&format!(
            "UPDATE users SET suspended_at = {suspendu} WHERE id = ?"
        ))
        .bind(user)
        .execute(&app.state.db)
        .await
        .unwrap();
        assert_eq!(
            preuve.valable(&app.state, user).await,
            vaut,
            "suspendu : {suspendu}"
        );
    }
    let (_, renouvellement) = crate::app_connexion::telephone(&app, A1).await;
    let retire: i64 = sqlx::query_scalar("SELECT max(id) FROM app_autorisations WHERE user_id = ?")
        .bind(user)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let second = Preuve::App(retire);
    assert!(second.valable(&app.state, user).await);
    let demande = json!({ "jeton": renouvellement });
    app.api(Method::POST, "/app/revoquer", Some(demande), None)
        .await;
    assert!(
        !second.valable(&app.state, user).await,
        "téléphone retiré : le canal ouvert se ferme"
    );
    assert!(preuve.valable(&app.state, user).await, "l'autre reste");
    dashu::appli::regler(&app.state.db, ecole, false)
        .await
        .unwrap();
    assert!(!preuve.valable(&app.state, user).await);
    assert!(connecter().await.is_err());
}

#[tokio::test]
async fn les_reactions_en_rafale_sont_freinees() {
    let app = ecoles().await;
    let mut aline = ouvrir(&app, A1).await;
    let c = a_deux(&app, &mut aline, A2).await;
    let m = dire(&mut aline, c, "un").await;
    let chemin = format!("{API}/messages/{m}/reaction");
    let mut refusee = false;
    // 60 d'un coup, puis un par seconde : la marge couvre une machine lente.
    for _ in 0..200 {
        let r = aline
            .json(Method::PUT, &chemin, &json!({ "emoji": "👍" }))
            .await;
        refusee |= r.status == StatusCode::BAD_REQUEST;
    }
    assert!(refusee);
}

#[tokio::test]
async fn compte_supprime_signe_exporte_avant_et_paire_liberee() {
    let app = ecoles().await;
    let (mut aline, mut bruno) = (ouvrir(&app, A1).await, ouvrir(&app, A2).await);
    let c = a_deux(&app, &mut aline, A2).await;
    dire(&mut aline, c, "=1+1").await;
    dire(&mut bruno, c, "réponse de Bruno").await;
    let g = groupe(&app, &mut aline, "Reste", &[A2]).await;
    repondre(&mut bruno, g, true).await;
    dire(&mut aline, g, "dans le groupe").await;

    let zip = aline.get("/settings/donnees/export.zip").await;
    if let Some(fichiers) = crate::export::read_zip(&zip.bytes) {
        let csv = String::from_utf8(fichiers["messages.csv"].clone()).unwrap();
        assert!(csv.contains(";'=1+1\r\n"), "formule neutralisée : {csv}");
        assert!(csv.contains("Groupe Reste"));
        assert!(!csv.contains("réponse de Bruno"), "pas ceux des autres");
    }
    let page = aline.get("/settings/donnees/supprimer").await.body;
    assert!(page.contains("signés «\u{a0}Compte supprimé\u{a0}», 12 mois au plus"));
    supprimer_compte(&mut aline).await;
    let vue = lire(&mut bruno, c).await;
    assert_eq!(vue["title"], "Compte supprimé");
    assert_eq!(vue["state"], "gone");
    assert_eq!(textes(&vue), ["=1+1", "réponse de Bruno"]);
    assert!(vue["messages"][0]["author"].is_null());
    assert!(!vue.to_string().contains("Aline"));
    let r = envoyer(&mut bruno, c, "tu es là ?", "plus-personne").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    // La main du groupe est passée, et rien ne garde son numéro.
    assert_eq!(lire(&mut bruno, g).await["owner"], true);
    assert_eq!(
        compter(
            &app,
            "SELECT count(*) FROM conversations WHERE paire IS NOT NULL"
        )
        .await,
        0,
        "un numéro de compte réutilisé ne retrouve pas la conversation"
    );
    // Le dernier compte parti emporte ce qui reste.
    supprimer_compte(&mut bruno).await;
    assert_eq!(compter(&app, "SELECT count(*) FROM conversations").await, 0);
    assert_eq!(compter(&app, "SELECT count(*) FROM messages").await, 0);
}

#[tokio::test]
async fn purge_a_douze_mois() {
    let app = ecoles().await;
    let (mut aline, mut bruno) = (ouvrir(&app, A1).await, ouvrir(&app, A2).await);
    let c = a_deux(&app, &mut aline, A2).await;
    let vieux = dire(&mut aline, c, "vieux").await;
    bruno
        .post_json(
            &format!("{API}/conversations/{c}/messages"),
            &json!({ "text": "récent", "key": "reponse-2", "reply_to": vieux }),
        )
        .await;
    let now = dashu::time::now();
    let age = |jours: i64| now - jours * 86_400;
    sqlx::query("UPDATE messages SET created_at = ? WHERE id = ?")
        .bind(age(364))
        .bind(vieux)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        dashu::messagerie::purger(&app.state.db, now).await.unwrap(),
        0
    );
    assert_eq!(
        dashu::messagerie::purger(&app.state.db, now + 86_400)
            .await
            .unwrap(),
        1
    );
    let vue = lire(&mut aline, c).await;
    assert_eq!(textes(&vue), ["récent"]);
    assert!(vue["messages"][0]["reply_to"].is_null());
    dashu::messagerie::purger(&app.state.db, now + 366 * 86_400)
        .await
        .unwrap();
    assert_eq!(compter(&app, "SELECT count(*) FROM conversations").await, 0);
}

#[tokio::test]
async fn trente_messages_par_minute_et_dix_conversations_par_jour() {
    let app = ecoles().await;
    let mut aline = ouvrir(&app, A1).await;
    let c = a_deux(&app, &mut aline, A2).await;
    for n in 0..30 {
        dire(&mut aline, c, &format!("message {n}")).await;
    }
    let r = envoyer(&mut aline, c, "de trop", "plafond-1").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(compter(&app, "SELECT count(*) FROM messages").await, 30);
    // Un envoi déjà reçu se rejoue même au plafond.
    dire(&mut aline, c, "message 29").await;
    for _ in 0..9 {
        groupe(&app, &mut aline, "Encore", &[A2]).await;
    }
    let bruno = app.user_id(A2).await;
    let r = aline
        .post_json(
            &format!("{API}/groups"),
            &json!({ "title": "Onze", "users": [bruno] }),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn les_anciens_messages_se_chargent_par_pages() {
    let app = ecoles().await;
    let mut aline = ouvrir(&app, A1).await;
    let c = a_deux(&app, &mut aline, A2).await;
    let moi = app.user_id(A1).await;
    for n in 0..60 {
        sqlx::query("INSERT INTO messages (conversation_id, auteur_id, corps, created_at) VALUES (?, ?, ?, 0)")
            .bind(c)
            .bind(moi)
            .bind(format!("m{n}"))
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    let vue = lire(&mut aline, c).await;
    assert_eq!(vue["more"], true);
    let t = textes(&vue);
    assert_eq!((t.len(), t[0], t[49]), (50, "m10", "m59"));
    let premier = &vue["messages"][0]["id"];
    let r = aline
        .get(&format!("{API}/conversations/{c}?before={premier}"))
        .await;
    let suite = corps(&r);
    assert_eq!(suite["more"], false);
    assert_eq!(textes(&suite).last(), Some(&"m9"));
}

/// L'app signale un message et une conversation, et reçoit l'avertissement du
/// site, mot pour mot, avant de demander l'accord.
#[tokio::test]
async fn l_app_signale_et_montre_l_avertissement_du_site() {
    let app = ecoles().await;
    sqlx::query("UPDATE organisations SET app_ouverte = 1")
        .execute(&app.state.db)
        .await
        .unwrap();
    let (mut aline, mut bruno, mut emile) = (
        ouvrir(&app, A1).await,
        ouvrir(&app, A2).await,
        ouvrir(&app, A3).await,
    );
    let c = a_deux(&app, &mut aline, A2).await;
    let m = dire(&mut aline, c, "message pénible").await;
    let g = groupe(&app, &mut aline, "Classe", &[A2, A3]).await;
    repondre(&mut bruno, g, true).await;
    repondre(&mut emile, g, true).await;
    let (acces, _) = telephone(&app, A2).await;
    let envoyer = async |genre: &str, id: i64, accord: bool| {
        let corps = json!({ "type": genre, "id": id, "reason": "harcelement",
                            "text": "aide", "school_reads": accord });
        app.api(
            Method::POST,
            "/api/app/v1/reports",
            Some(corps),
            Some(&acces),
        )
        .await
    };
    assert_eq!(envoyer("message", m, false).await.0, StatusCode::CREATED);
    assert_eq!(
        envoyer("conversation", c, false).await.0,
        StatusCode::CREATED
    );
    assert_eq!(lisibles(&app).await, 2);

    // Emile est le compte d'élève d'un administrateur de Survol.
    dashu::signalements::regler_compte_admin(&app.state.db, A3, true)
        .await
        .unwrap();
    let emile = app.user_id(A3).await;
    for (genre, id, page) in [
        ("person", emile, format!("/signaler/profil/{emile}")),
        ("conversation", g, format!("/signaler/conversation/{g}")),
    ] {
        let (statut, refus) = envoyer(genre, id, false).await;
        assert_eq!(statut, StatusCode::BAD_REQUEST, "{refus}");
        assert!(refus["error"].as_str().unwrap().contains("référent"));
        let page = bruno.get(&page).await.body;
        let lu = &refus["school_reads"];
        for texte in [
            &lu["title"],
            &lu["paragraphs"][0],
            &lu["paragraphs"][1],
            &lu["agree"],
        ] {
            assert!(page.contains(texte.as_str().unwrap()), "{genre} : {texte}");
        }
        assert_eq!(envoyer(genre, id, true).await.0, StatusCode::CREATED);
    }
    // Un autre refus n'a pas ce champ.
    let corps = json!({ "type": "person", "id": emile, "reason": "inconnu" });
    let (_, refus) = app
        .api(
            Method::POST,
            "/api/app/v1/reports",
            Some(corps),
            Some(&acces),
        )
        .await;
    assert!(refus["school_reads"].is_null(), "{refus}");
    assert_eq!(
        lisibles(&app).await,
        2,
        "rien de plus chez l'administrateur"
    );
}

#[tokio::test]
async fn sur_un_ordinateur_partage_le_canal_finit_avec_la_session() {
    use crate::ordinateur_partage::{connecter, finir_dans};
    let app = ecoles().await;
    let mut aline = ouvrir(&app, A1).await;
    ouvrir(&app, A2).await;
    let mut bruno = app.client();
    connecter(&mut bruno, A2, true).await;
    let c = a_deux(&app, &mut aline, A2).await;
    let addr = app.serve().await;
    let mut ws = canal(addr, &bruno, &format!("http://{addr}"))
        .await
        .unwrap();
    assert_eq!(evenement(&mut ws, "ready").await["type"], "ready");
    dire(&mut aline, c, "avant").await;
    assert_eq!(evenement(&mut ws, "message").await["type"], "message");
    // Relue à chaque signe de vie : le canal se ferme au suivant.
    let id_bruno = app.user_id(A2).await;
    let cookie = bruno.session_cookie().unwrap();
    let preuve = Preuve::Session(cookie[cookie.len() - 22..].parse().unwrap());
    assert!(preuve.valable(&app.state, id_bruno).await);
    finir_dans(&app, &bruno, -1).await;
    assert!(!preuve.valable(&app.state, id_bruno).await);
}

#[tokio::test]
async fn bloquer_et_signaler_reviennent_a_la_conversation_et_citent_le_message() {
    let app = ecoles().await;
    let (mut aline, mut bruno) = (ouvrir(&app, A1).await, ouvrir(&app, A2).await);
    let c = a_deux(&app, &mut aline, A2).await;
    let m = dire(&mut aline, c, "première ligne\nseconde ligne").await;
    let id_aline = app.user_id(A1).await;
    let retour = format!("href=\"/messages/{c}\"");

    // Le message signalé est cité par sa première ligne seulement, et le retour mène à la conversation.
    let page = bruno
        .get(&format!("/signaler/message/{m}?conversation={c}"))
        .await
        .body;
    assert!(page.contains("« première ligne »"));
    assert!(!page.contains("seconde ligne"));
    assert!(page.contains(&retour));
    let page = bruno
        .get(&format!("/bloquer/{id_aline}?conversation={c}"))
        .await
        .body;
    assert!(page.contains(&retour));

    // Seul un numéro est lu : jamais une adresse. Sans paramètre, le suivi comme avant.
    for mauvais in [
        "https://autre.invalid/",
        "//autre.invalid",
        "-3",
        "0",
        "12x",
    ] {
        let page = bruno
            .get(&format!("/signaler/message/{m}?conversation={mauvais}"))
            .await
            .body;
        // L'adresse tapée peut se lire ailleurs (le champ « next » de l'île des espaces la porte déjà) : aucun lien n'y mène.
        assert!(!page.contains("href=\"https://autre"), "{mauvais}");
        assert!(!page.contains("href=\"//autre"), "{mauvais}");
        assert!(
            page.contains("href=\"/settings/signalements\""),
            "{mauvais}"
        );
    }
    let page = bruno.get(&format!("/bloquer/{id_aline}")).await.body;
    assert!(page.contains("href=\"/settings/signalements\""));

    // Qui ne peut pas lire le message n'en lit rien : même page introuvable, pas de citation.
    let mut intrus = ouvrir(&app, A3).await;
    let r = intrus
        .get(&format!("/signaler/message/{m}?conversation={c}"))
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert!(!r.body.contains("première ligne"));

    // Après avoir quitté un groupe, « Retour » ne mène plus à une conversation qui ne s'ouvre plus : le suivi, comme sans paramètre.
    let g = groupe(&app, &mut aline, "Révisions", &[A2, A3]).await;
    repondre(&mut bruno, g, true).await;
    repondre(&mut intrus, g, true).await;
    let mg = dire(&mut aline, g, "un mot de trop").await;
    let page = bruno
        .get(&format!("/signaler/message/{mg}?conversation={g}"))
        .await
        .body;
    assert!(page.contains(&format!("href=\"/messages/{g}\"")));
    bruno
        .post_json(&format!("{API}/conversations/{g}/leave"), &json!(null))
        .await;
    let page = bruno
        .get(&format!("/signaler/message/{mg}?conversation={g}"))
        .await
        .body;
    assert!(!page.contains(&format!("href=\"/messages/{g}\"")));
}
