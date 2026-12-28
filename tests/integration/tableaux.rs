//! Tableaux (src/tableaux, migration 0074) : un module que chaque compte allume
//! lui-même ; des tableaux blancs rangés dans un espace, partagés avec ses
//! membres, modifiés en direct et chiffrés comme les notes. Le canal est essayé
//! sur un vrai serveur local, sans Excalidraw : les objets sont écrits à la main.

use std::net::SocketAddr;
use std::time::Duration;

use axum::http::{Method, StatusCode};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{self, Message};

use crate::common::{ALICE, API_TOKEN, BOB, Client, PASSWORD, TestApp, note_id};
use crate::export::read_zip;
use crate::notes_direct::Ws;
use crate::organisations::{A1, A2, B1, deux_ecoles};

// ---------------------------------------------------------------------
// Aides
// ---------------------------------------------------------------------

pub(crate) async fn ouvrir(app: &TestApp, email: &str) -> Client {
    let mut client = app.logged_in(email).await;
    let r = client
        .post("/settings/modules/tableaux", &[("actif", "1")])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    client
}

pub(crate) async fn creer(client: &mut Client, espace: i64, titre: &str) -> i64 {
    let r = client
        .post(
            "/tableaux",
            &[("titre", titre), ("space_id", &espace.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    r.location()
        .strip_prefix("/tableaux/")
        .expect("adresse du tableau")
        .parse()
        .unwrap()
}

async fn canal_depuis(
    addr: SocketAddr,
    client: &Client,
    id: i64,
    origine: &str,
) -> Result<Ws, StatusCode> {
    let mut demande = format!("ws://{addr}/tableaux/{id}/live")
        .into_client_request()
        .unwrap();
    let headers = demande.headers_mut();
    headers.insert("cookie", client.cookie_header().parse().unwrap());
    headers.insert("origin", origine.parse().unwrap());
    match tokio_tungstenite::connect_async(demande).await {
        Ok((ws, _)) => Ok(ws),
        Err(tungstenite::Error::Http(r)) => Err(StatusCode::from_u16(r.status().as_u16()).unwrap()),
        Err(autre) => panic!("connexion : {autre}"),
    }
}

/// Le prochain message du canal, `Null` s'il se ferme. Un gros tableau met cinq
/// secondes à s'enregistrer : quinze d'attente.
async fn recv(ws: &mut Ws) -> Value {
    loop {
        let suivant = tokio::time::timeout(Duration::from_secs(15), ws.next())
            .await
            .expect("aucun message reçu");
        match suivant {
            Some(Ok(Message::Text(texte))) => return serde_json::from_str(&texte).unwrap(),
            Some(Ok(Message::Close(_)) | Err(_)) | None => return Value::Null,
            Some(Ok(_)) => {}
        }
    }
}

/// Le canal et son message d'accueil.
pub(crate) async fn canal(addr: SocketAddr, client: &Client, id: i64) -> (Ws, Value) {
    let mut ws = canal_depuis(addr, client, id, &format!("http://{addr}"))
        .await
        .expect("canal ouvert");
    let accueil = recv(&mut ws).await;
    assert_eq!(accueil["type"], "accueil", "{accueil}");
    (ws, accueil)
}

/// Le statut d'une ouverture refusée, depuis la bonne origine.
pub(crate) async fn refus(addr: SocketAddr, client: &Client, id: i64) -> Option<StatusCode> {
    canal_depuis(addr, client, id, &format!("http://{addr}"))
        .await
        .err()
}

/// Le prochain message de ce genre ; les autres sont sautés.
pub(crate) async fn attendre(ws: &mut Ws, genre: &str) -> Value {
    loop {
        let m = recv(ws).await;
        assert!(!m.is_null(), "canal fermé en attendant « {genre} »");
        if m["type"] == genre {
            return m;
        }
    }
}

/// Jusqu'à la fermeture du canal par le serveur.
pub(crate) async fn attendre_la_fin(ws: &mut Ws) {
    while !recv(ws).await.is_null() {}
}

pub(crate) fn objet(id: &str, version: u64, nonce: u64) -> Value {
    json!({
        "id": id, "type": "rectangle", "version": version, "versionNonce": nonce,
        "index": format!("a{id}"), "isDeleted": false, "x": 0, "y": 0, "width": 10, "height": 10,
        "link": null, "strokeColor": "#1e1e1e",
    })
}

pub(crate) async fn envoyer(ws: &mut Ws, n: u64, objets: Vec<Value>) {
    let message = json!({ "type": "objets", "n": n, "objets": objets }).to_string();
    ws.send(Message::Text(message.into())).await.unwrap();
}

/// Envoie et attend que ce soit enregistré.
pub(crate) async fn enregistrer(ws: &mut Ws, n: u64, objets: Vec<Value>) {
    envoyer(ws, n, objets).await;
    while attendre(ws, "enregistre").await["n"] != n {}
}

/// Les objets du fichier exporté : `(id, version, versionNonce)`.
async fn ranges(client: &mut Client, id: i64) -> Vec<(String, u64, u64)> {
    let r = client.get(&format!("/tableaux/{id}/export")).await;
    assert_eq!(r.status, StatusCode::OK);
    let fichier: Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(fichier["type"], "excalidraw");
    resume(&fichier["elements"])
}

fn resume(objets: &Value) -> Vec<(String, u64, u64)> {
    let objets = objets.as_array().unwrap().iter();
    objets
        .map(|o| {
            (
                o["id"].as_str().unwrap().to_string(),
                o["version"].as_u64().unwrap(),
                o["versionNonce"].as_u64().unwrap(),
            )
        })
        .collect()
}

fn o(id: &str, version: u64, nonce: u64) -> (String, u64, u64) {
    (id.to_string(), version, nonce)
}

async fn compter(app: &TestApp) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM tableaux")
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Un espace d'Alice partagé avec Bob, un tableau dedans, module allumé.
async fn a_deux() -> (TestApp, Client, Client, i64) {
    let app = TestApp::new().await;
    let (mut alice, bob) = (ouvrir(&app, ALICE).await, ouvrir(&app, BOB).await);
    app.share_space(ALICE, "ecole", BOB).await;
    let espace = app.space_id(ALICE, "ecole").await;
    let id = creer(&mut alice, espace, "Plan du réseau").await;
    (app, alice, bob, id)
}

// ---------------------------------------------------------------------
// Module, pages, isolement
// ---------------------------------------------------------------------

#[tokio::test]
async fn module_eteint_404_partout() {
    let app = TestApp::new().await;
    let mut alice = ouvrir(&app, ALICE).await;
    let espace = app.space_id(ALICE, "ecole").await;
    let id = creer(&mut alice, espace, "Plan").await;
    let addr = app.serve().await;
    alice.post("/settings/modules/tableaux", &[]).await;

    for chemin in [
        "/tableaux".to_string(),
        "/e/ecole/tableaux".to_string(),
        format!("/tableaux/{id}"),
        format!("/tableaux/{id}/export"),
        format!("/tableaux/{id}/live"),
    ] {
        let r = alice.get(&chemin).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{chemin}");
    }
    for chemin in [
        "/tableaux".to_string(),
        format!("/tableaux/{id}"),
        format!("/tableaux/{id}/supprimer"),
    ] {
        let r = alice
            .post(
                &chemin,
                &[("titre", "x"), ("space_id", &espace.to_string())],
            )
            .await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{chemin}");
    }
    assert_eq!(refus(addr, &alice, id).await, Some(StatusCode::NOT_FOUND));
    // Ni dans la recherche, ni dans la barre latérale.
    let r = alice.get_fragment("/cmd/suggest?q=plan").await;
    assert!(!r.body.contains("/tableaux/"), "{}", r.body);
    let accueil = alice.get("/").await;
    assert!(!accueil.body.contains(r#"data-tool="tableaux""#));
    // Rallumé, tout est là.
    alice
        .post("/settings/modules/tableaux", &[("actif", "1")])
        .await;
    assert!(alice.get("/e/ecole/tableaux").await.body.contains("Plan"));
}

#[tokio::test]
async fn un_tableau_ne_se_voit_que_dans_son_espace() {
    let (app, mut alice, mut bob, partage) = a_deux().await;
    let perso = app.space_id(ALICE, "perso").await;
    let secret = creer(&mut alice, perso, "Secret").await;
    let addr = app.serve().await;

    // Bob voit le tableau partagé, pas l'autre ; il ne crée pas chez Alice.
    let r = bob.get(&format!("/tableaux/{partage}")).await;
    assert_eq!(r.status, StatusCode::OK);
    for chemin in ["", "/export"] {
        let r = bob.get(&format!("/tableaux/{secret}{chemin}")).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
    for chemin in ["", "/supprimer"] {
        let r = bob
            .post(&format!("/tableaux/{secret}{chemin}"), &[("titre", "x")])
            .await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
    let r = bob
        .post(
            "/tableaux",
            &[("titre", "x"), ("space_id", &perso.to_string())],
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(refus(addr, &bob, secret).await, Some(StatusCode::NOT_FOUND));
    // Une page d'un autre site n'ouvre pas le canal.
    let ailleurs = canal_depuis(addr, &alice, secret, "https://ailleurs.test").await;
    assert_eq!(ailleurs.err(), Some(StatusCode::FORBIDDEN));
    // Recherche par titre, accents ignorés, chacun chez soi.
    let r = bob.get_fragment("/cmd/suggest?q=plan%20reseau").await;
    let lien = format!("/tableaux/{partage}");
    assert!(r.body.contains(&lien), "{}", r.body);
    let r = bob.get_fragment("/cmd/suggest?q=secret").await;
    assert!(!r.body.contains("/tableaux/"), "{}", r.body);
}

#[tokio::test]
async fn deux_ecoles_ne_partagent_aucun_tableau() {
    let (app, _, _) = deux_ecoles().await;
    let mut a1 = ouvrir(&app, A1).await;
    let mut a2 = ouvrir(&app, A2).await;
    let mut b1 = ouvrir(&app, B1).await;
    let espace = app.space_id(A1, "ecole").await;
    let adresse = format!("/tableaux/{}", creer(&mut a1, espace, "Projet").await);
    // Même école ou non : par l'espace partagé, et seulement ainsi.
    assert_eq!(a2.get(&adresse).await.status, StatusCode::NOT_FOUND);
    app.share_space(A1, "ecole", A2).await;
    assert_eq!(a2.get(&adresse).await.status, StatusCode::OK);
    assert_eq!(b1.get(&adresse).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn page_titre_et_liens_avec_survol() {
    let (app, mut alice, _, id) = a_deux().await;
    let adresse = format!("/tableaux/{id}");
    let page = alice.get(&adresse).await;
    assert!(page.body.contains(r#"value="Plan du réseau""#));
    // Rien en ligne, et la CSP du site reste la même.
    assert!(!page.body.contains("style=") && !page.body.contains("<style"));
    let csp = page.header("content-security-policy");
    assert!(csp.contains("script-src 'self';") && csp.contains("connect-src 'self';"));
    // Un lien suivi par htmx charge la page entière.
    let r = alice.get_boosted(&adresse).await;
    assert_eq!(r.header("hx-redirect"), adresse);

    // Renommé : visible tout de suite sur les pages ouvertes.
    let addr = app.serve().await;
    let (mut ws, accueil) = canal(addr, &alice, id).await;
    assert_eq!(accueil["titre"], "Plan du réseau");
    alice.post(&adresse, &[("titre", " VLAN\n 10 ")]).await;
    assert_eq!(attendre(&mut ws, "titre").await["titre"], "VLAN 10");

    // Depuis un événement de l'agenda : titre et jour repris.
    let evenement: i64 = sqlx::query_scalar(
        "INSERT INTO events (user_id, space_id, title, starts_at, ends_at, created_at, updated_at)
         VALUES (?, ?, 'Réseaux', 1799740800, 1799744400, 0, 0) RETURNING id",
    )
    .bind(app.user_id(ALICE).await)
    .bind(app.space_id(ALICE, "ecole").await)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let page = alice.get(&format!("/calendar/events/{evenement}")).await;
    assert!(page.body.contains(r#"value="Réseaux, 12 janvier""#));
    // Depuis une note : le menu « / » sait que le module est allumé.
    let note = format!("/notes/{}", note_id(&alice.post("/notes", &[]).await));
    assert!(alice.get(&note).await.body.contains("data-tableaux"));
    alice.post("/settings/modules/tableaux", &[]).await;
    assert!(!alice.get(&note).await.body.contains("data-tableaux"));
}

/// La liste crée par une feuille (bouton de l'en-tête, « + » du téléphone) et dit ce que la page taisait.
#[tokio::test]
async fn la_liste_cree_par_une_feuille() {
    let (_app, mut alice, _, _) = a_deux().await;
    let page = alice.get("/tableaux").await.body;
    assert_eq!(
        page.matches(r#"data-sheet-open="sheet-tableau""#).count(),
        2
    );
    let feuille = crate::common::between(&page, r#"<dialog id="sheet-tableau""#, "</dialog>")
        .expect("feuille de création");
    assert!(feuille.contains(r#"action="/tableaux""#) && feuille.contains(r#"name="space_id""#));
    assert!(feuille.contains("Il ne changera pas d'espace ensuite."));
    assert!(!page.contains("Un tableau ne s'ouvre plus"));
}

// ---------------------------------------------------------------------
// Direct
// ---------------------------------------------------------------------

#[tokio::test]
async fn deux_personnes_sur_deux_objets_puis_sur_le_meme() {
    let (app, mut alice, bob, id) = a_deux().await;
    let addr = app.serve().await;
    let (mut a, _) = canal(addr, &alice, id).await;
    let (mut b, accueil) = canal(addr, &bob, id).await;
    assert_eq!(accueil["presents"].as_array().unwrap().len(), 2);
    let presents = attendre(&mut a, "presents").await;
    assert_eq!(presents["presents"].as_array().unwrap().len(), 2);

    // Deux objets : chacun reçoit celui de l'autre, les deux sont rangés.
    envoyer(&mut a, 1, vec![objet("1", 1, 5)]).await;
    let recu = attendre(&mut b, "objets").await;
    assert_eq!(resume(&recu["objets"]), [o("1", 1, 5)]);
    enregistrer(&mut b, 1, vec![objet("2", 1, 5)]).await;
    let recu = attendre(&mut a, "objets").await;
    assert_eq!(resume(&recu["objets"]), [o("2", 1, 5)]);
    assert_eq!(ranges(&mut alice, id).await, [o("1", 1, 5), o("2", 1, 5)]);

    // Le même objet, à la même version : le plus petit nonce gagne, et celui
    // qui a perdu reçoit le gagnant.
    envoyer(&mut a, 2, vec![objet("1", 2, 3)]).await;
    attendre(&mut b, "objets").await;
    envoyer(&mut b, 2, vec![objet("1", 2, 8)]).await;
    let recu = attendre(&mut b, "objets").await;
    assert_eq!(resume(&recu["objets"]), [o("1", 2, 3)]);
    // Une version plus haute gagne, quel que soit le nonce.
    envoyer(&mut b, 3, vec![objet("1", 3, 9)]).await;
    let recu = attendre(&mut a, "objets").await;
    assert_eq!(resume(&recu["objets"]), [o("1", 3, 9)]);

    // Supprimé : transmis, puis absent de la base ; une vieille version ne le
    // ramène pas.
    let mut supprime = objet("1", 4, 1);
    supprime["isDeleted"] = json!(true);
    envoyer(&mut a, 3, vec![supprime]).await;
    let recu = attendre(&mut b, "objets").await;
    assert_eq!(recu["objets"][0]["isDeleted"], true);
    enregistrer(&mut b, 4, vec![objet("1", 3, 1)]).await;
    assert_eq!(ranges(&mut alice, id).await, [o("2", 1, 5)]);

    // Le curseur passe, sans rien enregistrer.
    let curseur = r#"{"type":"curseur","x":1.5,"y":2}"#;
    a.send(Message::Text(curseur.into())).await.unwrap();
    assert_eq!(attendre(&mut b, "curseur").await["x"], 1.5);
}

#[tokio::test]
async fn une_coupure_ne_perd_rien() {
    let (app, mut alice, bob, id) = a_deux().await;
    let addr = app.serve().await;
    let (mut a, _) = canal(addr, &alice, id).await;
    let (mut b, _) = canal(addr, &bob, id).await;
    // Coupée sans attendre la confirmation : le départ enregistre.
    envoyer(&mut a, 1, vec![objet("1", 1, 5)]).await;
    attendre(&mut b, "objets").await;
    drop(a);
    for _ in 0..60 {
        if !ranges(&mut alice, id).await.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(ranges(&mut alice, id).await, [o("1", 1, 5)]);

    // Pendant la coupure, l'autre supprime. Au retour, l'accueil relit tout,
    // marque de suppression comprise ; renvoyer l'ancien ne le ramène pas.
    let mut supprime = objet("1", 2, 1);
    supprime["isDeleted"] = json!(true);
    enregistrer(&mut b, 1, vec![supprime]).await;
    let (mut a, accueil) = canal(addr, &alice, id).await;
    assert_eq!(accueil["objets"][0]["isDeleted"], true);
    enregistrer(&mut a, 1, vec![objet("1", 1, 5), objet("2", 1, 5)]).await;
    assert_eq!(ranges(&mut alice, id).await, [o("2", 1, 5)]);
}

#[tokio::test]
async fn le_contenu_hostile_est_refuse_sans_couper_les_autres() {
    let (app, mut alice, bob, id) = a_deux().await;
    let addr = app.serve().await;
    let (mut a, _) = canal(addr, &alice, id).await;
    let (mut b, _) = canal(addr, &bob, id).await;
    let avec = |id: &str, cle: &str, valeur: Value| {
        let mut objet = objet(id, 1, 1);
        objet[cle] = valeur;
        objet
    };
    let hostiles = vec![
        avec("1", "type", json!("iframe")),
        avec("2", "type", json!("embeddable")),
        avec("3", "link", json!("javascript:alert(1)")),
        avec("4", "type", json!("image")),
        objet("5", 1, 1),
    ];
    envoyer(&mut a, 1, hostiles).await;
    let refus = attendre(&mut a, "refus").await;
    assert_eq!(refus["raison"], "objet");
    assert_eq!(refus["n"], 1);
    assert_eq!(refus["ids"], json!(["1", "2", "3", "4"]));
    // L'autre ne reçoit que l'objet sain, et son canal vit toujours.
    let recu = attendre(&mut b, "objets").await;
    assert_eq!(resume(&recu["objets"]), [o("5", 1, 1)]);
    // Illisible : ignoré.
    for corps in ["{", "[]", r#"{"type":"objets"}"#, r#"{"type":"titre"}"#] {
        a.send(Message::Text(corps.into())).await.unwrap();
    }
    // Un champ inconnu (du HTML, par exemple) n'est pas rangé.
    let html = avec("6", "customData", json!("<svg onload=x>"));
    enregistrer(&mut a, 2, vec![html]).await;
    let r = alice.get(&format!("/tableaux/{id}/export")).await;
    assert!(!r.body.contains("svg") && r.body.contains(r#""6""#));

    // Un message trop gros coupe celui qui l'envoie, pas les autres.
    let _ = a.send(Message::Text("x".repeat(600 * 1024).into())).await;
    attendre_la_fin(&mut a).await;
    enregistrer(&mut b, 1, vec![objet("7", 1, 1)]).await;
}

#[tokio::test]
async fn un_envoi_porte_au_plus_cinq_cents_objets_chacun_une_fois() {
    let (app, mut alice, bob, id) = a_deux().await;
    let addr = app.serve().await;
    let (mut a, _) = canal(addr, &alice, id).await;
    let (mut b, _) = canal(addr, &bob, id).await;

    enregistrer(&mut a, 1, vec![objet("1", 5, 1)]).await;
    envoyer(&mut a, 2, vec![objet("1", 1, 1); 500]).await;
    let recu = attendre(&mut a, "objets").await;
    assert_eq!(resume(&recu["objets"]), [o("1", 5, 1)]);

    let lot = |n: usize| (0..n).map(|i| objet(&format!("l{i}"), 1, 1)).collect();
    enregistrer(&mut a, 3, lot(500)).await;
    assert_eq!(ranges(&mut alice, id).await.len(), 501);
    // Au-delà, la page est coupée ; les autres continuent.
    envoyer(&mut a, 4, lot(501)).await;
    attendre_la_fin(&mut a).await;
    enregistrer(&mut b, 1, vec![objet("2", 1, 1)]).await;
}

#[tokio::test]
async fn quatre_pages_au_plus_par_compte_sur_un_tableau() {
    let (app, alice, bob, id) = a_deux().await;
    let addr = app.serve().await;
    let mut pages = Vec::new();
    for _ in 0..4 {
        pages.push(canal(addr, &alice, id).await.0);
    }
    let ici = format!("http://{addr}");
    let mut de_trop = canal_depuis(addr, &alice, id, &ici).await.unwrap();
    let complet = recv(&mut de_trop).await;
    assert_eq!(complet["type"], "complet");
    assert_eq!(complet["objets"], json!([]));
    // Les autres comptes entrent toujours.
    canal(addr, &bob, id).await;
}

/// Le « complet » d'une page refusée, et les identifiants du dessin qu'il porte.
async fn dessin_vu(addr: SocketAddr, client: &Client, id: i64) -> (Value, Vec<String>) {
    let ici = format!("http://{addr}");
    let mut ws = canal_depuis(addr, client, id, &ici).await.unwrap();
    let complet = recv(&mut ws).await;
    assert_eq!(complet["type"], "complet", "{complet}");
    let ids = complet["objets"]
        .as_array()
        .expect("le dessin accompagne « complet »")
        .iter()
        .map(|o| o["id"].as_str().unwrap().to_string())
        .collect();
    // Elle n'entre pas : rien de plus, le serveur ferme.
    attendre_la_fin(&mut ws).await;
    (complet, ids)
}

#[tokio::test]
async fn une_page_refusee_voit_le_dessin_puis_entre_quand_une_place_se_libere() {
    let (app, alice, _, id) = a_deux().await;
    let addr = app.serve().await;
    let mut pages = Vec::new();
    for _ in 0..4 {
        pages.push(canal(addr, &alice, id).await.0);
    }
    enregistrer(&mut pages[0], 1, vec![objet("1", 1, 1), objet("2", 1, 1)]).await;
    let (complet, ids) = dessin_vu(addr, &alice, id).await;
    assert_eq!(complet["titre"], "Plan du réseau");
    assert_eq!(ids, ["1", "2"]);
    // Supprimé par les autres : plus dans le dessin au prochain essai.
    let mut efface = objet("1", 2, 1);
    efface["isDeleted"] = json!(true);
    enregistrer(&mut pages[0], 2, vec![efface]).await;
    assert_eq!(dessin_vu(addr, &alice, id).await.1, ["2"]);
    // La page refusée n'a pas compté : une page qui s'en va fait la place.
    drop(pages.pop());
    for essai in 0.. {
        let ici = format!("http://{addr}");
        let mut ws = canal_depuis(addr, &alice, id, &ici).await.unwrap();
        let m = recv(&mut ws).await;
        if m["type"] == "accueil" {
            assert_eq!(m["presents"].as_array().unwrap().len(), 4);
            break;
        }
        assert!(essai < 50, "la place ne se libère pas");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn le_dessin_d_un_tableau_complet_ne_va_qu_a_ceux_qui_y_ont_acces() {
    let (app, _, _) = deux_ecoles().await;
    let mut a1 = ouvrir(&app, A1).await;
    let a2 = ouvrir(&app, A2).await;
    let addr = app.serve().await;
    let espace = app.space_id(A1, "ecole").await;
    let id = creer(&mut a1, espace, "Projet").await;
    let mut pages = Vec::new();
    for _ in 0..4 {
        pages.push(canal(addr, &a1, id).await.0);
    }
    enregistrer(&mut pages[0], 1, vec![objet("1", 1, 1)]).await;
    assert_eq!(dessin_vu(addr, &a1, id).await.1, ["1"]);
    // Sans accès au tableau : refusé avant tout, comme pour l'accueil.
    assert_eq!(refus(addr, &a2, id).await, Some(StatusCode::NOT_FOUND));
}

#[tokio::test]
async fn huit_pages_au_plus_par_compte() {
    let (app, mut alice, bob, id) = a_deux().await;
    let addr = app.serve().await;
    let espace = app.space_id(ALICE, "ecole").await;
    let second = creer(&mut alice, espace, "Second").await;
    let troisieme = creer(&mut alice, espace, "Troisième").await;
    // Lu, il se fermerait sans un mot : « complet » arrive donc avant.
    sqlx::query("UPDATE tableaux SET contenu = 'c1:abime' WHERE id = ?")
        .bind(troisieme)
        .execute(&app.state.db)
        .await
        .unwrap();
    let mut pages = Vec::new();
    for tableau in [id, second] {
        for _ in 0..4 {
            pages.push(canal(addr, &alice, tableau).await.0);
        }
    }
    let ici = format!("http://{addr}");
    let mut neuvieme = canal_depuis(addr, &alice, troisieme, &ici).await.unwrap();
    // Sans place de compte, pas de dessin : sa lecture n'a même pas lieu.
    assert_eq!(recv(&mut neuvieme).await, json!({ "type": "complet" }));
    let mut autre = canal_depuis(addr, &bob, troisieme, &ici).await.unwrap();
    assert!(recv(&mut autre).await.is_null());
}

#[tokio::test]
async fn un_tableau_plein_le_dit() {
    let (app, mut alice, _, id) = a_deux().await;
    let addr = app.serve().await;
    let (mut a, _) = canal(addr, &alice, id).await;
    // Douze traits d'environ 210 Ko : dix ne tiennent pas dans 2 Mio.
    let points: Vec<[f64; 2]> = (0..15_000).map(|n| [f64::from(n), 0.25]).collect();
    for n in 1..=12 {
        let mut long = objet(&n.to_string(), 1, 1);
        long["type"] = json!("freedraw");
        long["pressures"] = json!([]);
        long["points"] = json!(points);
        envoyer(&mut a, n, vec![long]).await;
    }
    assert_eq!(attendre(&mut a, "refus").await["raison"], "plein");
    while attendre(&mut a, "enregistre").await["n"] != 12 {}
    let gardes = ranges(&mut alice, id).await.len();
    assert!((5..12).contains(&gardes), "{gardes}");
}

#[tokio::test]
async fn un_depart_et_une_suspension_coupent_l_ecriture() {
    let (app, mut alice, bob, id) = a_deux().await;
    let addr = app.serve().await;
    let id_bob = app.user_id(BOB).await;
    let (mut b, _) = canal(addr, &bob, id).await;
    enregistrer(&mut b, 1, vec![objet("1", 1, 1)]).await;

    // Retiré de l'espace : son envoi suivant est refusé et le canal se ferme.
    sqlx::query("DELETE FROM space_members WHERE user_id = ?")
        .bind(id_bob)
        .execute(&app.state.db)
        .await
        .unwrap();
    envoyer(&mut b, 2, vec![objet("2", 1, 1)]).await;
    attendre(&mut b, "parti").await;
    attendre_la_fin(&mut b).await;
    assert_eq!(refus(addr, &bob, id).await, Some(StatusCode::NOT_FOUND));

    // Suspendu : de même, et il ne rouvre rien.
    app.share_space(ALICE, "ecole", BOB).await;
    let (mut b, _) = canal(addr, &bob, id).await;
    sqlx::query("UPDATE users SET suspended_at = 1 WHERE id = ?")
        .bind(id_bob)
        .execute(&app.state.db)
        .await
        .unwrap();
    envoyer(&mut b, 1, vec![objet("3", 1, 1)]).await;
    attendre_la_fin(&mut b).await;
    assert!(refus(addr, &bob, id).await.is_some());
    assert_eq!(ranges(&mut alice, id).await, [o("1", 1, 1)]);
}

#[tokio::test]
async fn en_lecture_seule_on_regarde_sans_ecrire() {
    let (app, alice, mut bob, id) = a_deux().await;
    let app = app.avec_paiement().await;
    bob.suivre(&app);
    let addr = app.serve().await;
    let (mut a, _) = canal(addr, &alice, id).await;
    enregistrer(&mut a, 1, vec![objet("1", 1, 1)]).await;
    let (mut b, _) = canal(addr, &bob, id).await;
    sqlx::query("UPDATE users SET essai_jusqu_au = 1 WHERE id = ?")
        .bind(app.user_id(BOB).await)
        .execute(&app.state.db)
        .await
        .unwrap();
    // Le canal déjà ouvert n'écrit plus, et ne se rouvre pas.
    envoyer(&mut b, 1, vec![objet("2", 1, 1)]).await;
    attendre(&mut b, "parti").await;
    assert_eq!(refus(addr, &bob, id).await, Some(StatusCode::FORBIDDEN));

    let page = bob.get(&format!("/tableaux/{id}")).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("data-lecture-seule") && !page.body.contains("data-postit"));
    assert_eq!(ranges(&mut bob, id).await, [o("1", 1, 1)]);
    let espace = app.space_id(ALICE, "ecole").await.to_string();
    for chemin in [
        "/tableaux".to_string(),
        format!("/tableaux/{id}"),
        format!("/tableaux/{id}/supprimer"),
    ] {
        let r = bob
            .post(&chemin, &[("titre", "x"), ("space_id", &espace)])
            .await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{chemin}");
    }
}

// ---------------------------------------------------------------------
// Chiffrement, corbeille, export, compte
// ---------------------------------------------------------------------

#[tokio::test]
async fn aucun_mot_d_un_tableau_n_est_lisible_dans_la_base() {
    let (app, mut alice, _, id) = a_deux().await;
    let addr = app.serve().await;
    let (mut a, _) = canal(addr, &alice, id).await;
    let mut texte = objet("1", 1, 1);
    texte["type"] = json!("text");
    texte["fontSize"] = json!(20);
    texte["text"] = json!("zanzibar quetzal");
    enregistrer(&mut a, 1, vec![texte]).await;
    alice
        .post(&format!("/tableaux/{id}"), &[("titre", "Kumquat")])
        .await;
    let r = alice.get(&format!("/tableaux/{id}/export")).await;
    assert!(r.body.contains("zanzibar"));

    // Mot par mot, dans la base et son journal (jamais la phrase entière).
    let base: String =
        sqlx::query_scalar("SELECT file FROM pragma_database_list WHERE name = 'main'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert!(!std::fs::read(&base).unwrap().is_empty());
    for fichier in [base.clone(), format!("{base}-wal")] {
        let Ok(octets) = std::fs::read(&fichier) else {
            continue;
        };
        for mot in ["zanzibar", "quetzal", "Kumquat", "kumquat"] {
            let trouve = octets.windows(mot.len()).any(|w| w == mot.as_bytes());
            assert!(!trouve, "« {mot} » en clair dans {fichier}");
        }
    }
}

#[tokio::test]
async fn corbeille_restauration_et_effacement() {
    let (app, mut alice, mut bob, id) = a_deux().await;
    let addr = app.serve().await;
    let (mut a, _) = canal(addr, &alice, id).await;
    enregistrer(&mut a, 1, vec![objet("1", 1, 1)]).await;

    let supprimer = format!("/tableaux/{id}/supprimer");
    // Créé par Bob : celui d'un autre reste (supprimer_groupe.rs).
    sqlx::query("UPDATE tableaux SET created_by = ? WHERE id = ?")
        .bind(app.user_id(BOB).await)
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let r = bob.post(&supprimer, &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let r = alice.get(&format!("/tableaux/{id}")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // Encore ouvert ailleurs : l'écriture suivante le dit.
    envoyer(&mut a, 2, vec![objet("2", 1, 1)]).await;
    attendre(&mut a, "parti").await;

    // Dans la corbeille de l'espace, pour ses deux membres ; pas dans l'API.
    let page = alice.get("/files?dossier=corbeille&type=tableau").await;
    assert!(page.body.contains("Plan du réseau"));
    let (_, liste) = app
        .api(Method::GET, "/api/v1/trash", None, Some(API_TOKEN))
        .await;
    assert!(!liste.to_string().contains("Plan du réseau"), "{liste}");

    let restaurer = format!("/settings/trash/tableau/{id}/restore");
    let r = alice.post(&restaurer, &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(ranges(&mut bob, id).await, [o("1", 1, 1)]);

    // Effacé pour de bon : seulement depuis la corbeille.
    let effacer = format!("/settings/trash/tableau/{id}/erase");
    let r = alice.post(&effacer, &[]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    alice.post(&supprimer, &[]).await;
    let r = alice.post(&effacer, &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(compter(&app).await, 0);

    // Passé le délai de garde, la purge l'efface ; pas avant.
    let espace = app.space_id(ALICE, "ecole").await;
    let id = creer(&mut alice, espace, "Vieux").await;
    alice.post(&format!("/tableaux/{id}/supprimer"), &[]).await;
    let dans = |jours: i64| dashu::time::now() + jours * 86400;
    dashu::trash::purge_at(&app.state, dans(29)).await.unwrap();
    assert_eq!(compter(&app).await, 1);
    dashu::trash::purge_at(&app.state, dans(31)).await.unwrap();
    assert_eq!(compter(&app).await, 0);
}

#[tokio::test]
async fn export_des_donnees_et_suppression_du_compte() {
    let (app, mut alice, mut bob, id) = a_deux().await;
    let addr = app.serve().await;
    let (mut a, _) = canal(addr, &alice, id).await;
    enregistrer(&mut a, 1, vec![objet("1", 1, 1)]).await;
    let chez_bob = app.space_id(BOB, "perso").await;
    creer(&mut bob, chez_bob, "À Bob").await;

    // Module éteint ou non : les tableaux de ses espaces, pas ceux des autres.
    alice.post("/settings/modules/tableaux", &[]).await;
    let r = alice.get("/settings/donnees/export.zip").await;
    if let Some(fichiers) = read_zip(&r.bytes) {
        let noms: Vec<&String> = fichiers
            .keys()
            .filter(|n| n.ends_with(".excalidraw"))
            .collect();
        assert_eq!(noms.len(), 1, "{noms:?}");
        assert!(noms[0].starts_with("tableaux/") && noms[0].contains("Plan du réseau"));
        let fichier: Value = serde_json::from_slice(&fichiers[noms[0]]).unwrap();
        assert_eq!(resume(&fichier["elements"]), [o("1", 1, 1)]);
    }

    // Bob part, ses tableaux aussi ; celui qu'il a créé chez Alice reste, sans
    // trace de lui, dans la corbeille où il l'a mis.
    let espace = app.space_id(ALICE, "ecole").await;
    let de_bob = creer(&mut bob, espace, "Créé par Bob").await;
    bob.post(&format!("/tableaux/{de_bob}/supprimer"), &[])
        .await;
    let r = bob
        .post("/settings/donnees/supprimer", &[("password", PASSWORD)])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let restants: Vec<(i64, Option<i64>)> =
        sqlx::query_as("SELECT id, created_by FROM tableaux ORDER BY id")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    let id_alice = app.user_id(ALICE).await;
    assert_eq!(restants, [(id, Some(id_alice)), (de_bob, None)]);
    let par: Option<i64> = sqlx::query_scalar("SELECT deleted_by FROM tableaux WHERE id = ?")
        .bind(de_bob)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(par, None);
}

/// `n` tableaux vides dans cet espace.
async fn remplir(app: &TestApp, espace: i64, n: i64) {
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?2)
         INSERT INTO tableaux (space_id, created_at, updated_at) SELECT ?1, 0, 0 FROM n",
    )
    .bind(espace)
    .bind(n)
    .execute(&app.state.db)
    .await
    .unwrap();
}

async fn refuse_un_de_plus(client: &mut Client, espace: i64) {
    let espace = espace.to_string();
    let r = client
        .post("/tableaux", &[("titre", "Trop"), ("space_id", &espace)])
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn cinquante_tableaux_au_plus_par_espace_corbeille_comprise() {
    let (app, mut alice, mut bob, id) = a_deux().await;
    let ecole = app.space_id(ALICE, "ecole").await;
    remplir(&app, ecole, 49).await;
    refuse_un_de_plus(&mut bob, ecole).await;
    // Dans la corbeille, il compte encore ; effacé, il rend sa place.
    alice.post(&format!("/tableaux/{id}/supprimer"), &[]).await;
    refuse_un_de_plus(&mut alice, ecole).await;
    alice
        .post(&format!("/settings/trash/tableau/{id}/erase"), &[])
        .await;
    creer(&mut bob, ecole, "À la place").await;
    // Les autres espaces du propriétaire ne sont pas touchés.
    let perso = app.space_id(ALICE, "perso").await;
    creer(&mut alice, perso, "Ailleurs").await;
}

#[tokio::test]
async fn deux_cents_tableaux_au_plus_par_proprietaire() {
    let app = TestApp::new().await;
    let mut alice = ouvrir(&app, ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let perso = app.space_id(ALICE, "perso").await;
    remplir(&app, ecole, 199).await;
    creer(&mut alice, perso, "Le deux centième").await;
    refuse_un_de_plus(&mut alice, perso).await;
}

#[tokio::test]
async fn un_titre_abime_ne_cache_pas_les_autres() {
    let (app, mut alice, _, id) = a_deux().await;
    let espace = app.space_id(ALICE, "ecole").await;
    let abime = creer(&mut alice, espace, "Schéma").await;
    sqlx::query("UPDATE tableaux SET titre = 'c1:abime' WHERE id = ?")
        .bind(abime)
        .execute(&app.state.db)
        .await
        .unwrap();
    let liste = alice.get("/e/ecole/tableaux").await;
    assert_eq!(liste.status, StatusCode::OK);
    assert!(liste.body.contains("Plan du réseau") && liste.body.contains("Titre illisible"));
    let r = alice.get_fragment("/cmd/suggest?q=plan").await;
    assert!(r.body.contains(&format!("/tableaux/{id}")), "{}", r.body);
    alice
        .post(&format!("/tableaux/{abime}/supprimer"), &[])
        .await;
    let corbeille = alice.get("/files?dossier=corbeille").await;
    assert_eq!(corbeille.status, StatusCode::OK);
    assert!(corbeille.body.contains("Titre illisible"));
}
