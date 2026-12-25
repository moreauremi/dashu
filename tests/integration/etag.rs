//! Pages HTML d'un compte : `ETag` faible, `304 Not Modified`, jamais d'un compte à l'autre.

use crate::common::{ALICE, BOB, TestApp, note_id};
use axum::http::StatusCode;

#[tokio::test]
async fn une_page_inchangee_repond_304_et_une_page_modifiee_200() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.get("/files?type=notes").await; // la première page de la session peut poser un cookie

    let page = alice.get("/files?type=notes").await;
    assert_eq!(page.status, StatusCode::OK);
    let etag = page.header("etag").to_string();
    assert!(etag.starts_with("W/\""), "ETag faible attendu : {etag:?}");
    assert_eq!(page.header("cache-control"), "private, no-cache");
    // Safari ne remontre pas la page de son cache après un changement de session.
    assert_eq!(page.header("vary"), "cookie");

    let encore = alice
        .with_header("if-none-match", &etag)
        .with_header("accept-encoding", "gzip")
        .get("/files?type=notes")
        .await;
    assert_eq!(encore.status, StatusCode::NOT_MODIFIED);
    assert!(encore.bytes.is_empty());
    assert_eq!(encore.header("etag"), etag);
    // Le renouvellement glissant de la session passe aussi par le 304.
    assert_eq!(encore.header("set-cookie"), page.header("set-cookie"));
    assert_eq!(encore.header("cache-control"), "private, no-cache");
    assert_eq!(encore.header("content-encoding"), "");
    assert_eq!(encore.header("content-type"), "");
    // Le navigateur peut aussi envoyer une liste, ou l'ETag sans le W/.
    let liste = format!("W/\"autre\", {}", &etag[2..]);
    let encore = alice
        .with_header("if-none-match", &liste)
        .get("/files?type=notes")
        .await;
    assert_eq!(encore.status, StatusCode::NOT_MODIFIED);

    // Une note de plus : la page change, l'ancien ETag ne marche plus.
    let id = note_id(&alice.post("/notes", &[]).await);
    alice
        .post(
            &format!("/notes/{id}"),
            &[("title", "Neuve"), ("body_md", "x")],
        )
        .await;
    let changee = alice
        .with_header("if-none-match", &etag)
        .get("/files?type=notes")
        .await;
    assert_eq!(changee.status, StatusCode::OK);
    assert_ne!(changee.header("etag"), etag);
    assert!(changee.body.contains("Neuve"));
}

#[tokio::test]
async fn l_etag_d_un_compte_ne_donne_jamais_de_304_a_un_autre() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    for client in [&mut alice, &mut bob] {
        client.get("/files?type=notes").await;
    }
    let etag_alice = alice
        .get("/files?type=notes")
        .await
        .header("etag")
        .to_string();
    let etag_bob = bob
        .get("/files?type=notes")
        .await
        .header("etag")
        .to_string();
    assert_ne!(
        etag_alice, etag_bob,
        "les pages de deux comptes se distinguent"
    );

    for page in ["/files?type=notes", "/", "/settings"] {
        let reponse = bob
            .with_header("if-none-match", &etag_alice)
            .get(page)
            .await;
        assert_eq!(reponse.status, StatusCode::OK, "{page}");
        assert_ne!(reponse.header("etag"), etag_alice, "{page}");
    }
    // `*` : « la page existe » ; Bob reçoit un 304 de sa propre page, sans rien d'Alice.
    let tout = bob
        .with_header("if-none-match", "*")
        .get("/files?type=notes")
        .await;
    assert_eq!(tout.status, StatusCode::NOT_MODIFIED);
    assert_eq!(tout.header("etag"), etag_bob);
}

#[tokio::test]
async fn pas_d_etag_sur_un_fragment_une_reponse_a_cookie_ou_un_fichier_statique() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.get("/files?type=notes").await;

    let fragment = alice.get_fragment("/files?type=notes").await;
    assert_eq!(fragment.status, StatusCode::OK);
    assert_eq!(fragment.header("etag"), "");

    // Un visiteur sans session reçoit un cookie avec la page de connexion.
    let mut visiteur = app.client();
    let login = visiteur.get("/login").await;
    assert_eq!(login.status, StatusCode::OK);
    if login.headers.contains_key("set-cookie") {
        assert_eq!(login.header("etag"), "");
    }

    let css = alice.get("/static/css/app.css").await;
    assert_eq!(css.status, StatusCode::OK);
    assert_eq!(css.header("etag"), "");
}
