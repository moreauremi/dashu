//! Validation des mises à jour sur l'iPhone (SPEC, « dashu — Validation des
//! mises à jour sur l'iPhone ») : dashu relaie. Il range les octets que
//! l'agent de l'hôte dépose, les rend à la page de validation, garde sa
//! réponse, et notifie. Il ne vérifie aucune signature : ces tests contrôlent
//! seulement ce qu'il accepte (la forme de chaque entrée), refuse, rend et
//! envoie.

use std::sync::atomic::{AtomicU32, Ordering};

use crate::common::{
    ALICE, BOB, TestApp, TestResponse, decrypt, device, fake_service, subscription,
};
use axum::http::{Method, StatusCode};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use dashu::time;
use dashu::validation::cli::executer;
use serde_json::json;

const ORIGIN: &str = "https://valider.dashu.dev";

fn id(n: u8) -> String {
    format!("{n:02x}").repeat(16)
}

/// Les octets d'une demande, au format de l'agent (SPEC, « La demande »).
fn demande(id: &str, titre: &str) -> Vec<u8> {
    json!({
        "v": 1, "genre": "demande", "id": id, "cree": 1_765_540_800, "expire": 1_765_584_000,
        "depot": "moreauremi/dashu", "branche": "v1",
        "commit": "abcdef0123456789abcdef0123456789abcdef01", "titre": titre, "run": 20_412_345_678_u64,
        "depuis": "0123456789abcdef0123456789abcdef01234567",
        "actions": ["memoire", "dashu", "atelier"],
        "commits": [{"sha": "abcdef0", "titre": titre}], "commits_total": 1,
        "deploy": [], "deploy_total": 0,
        "lien": "https://github.com/moreauremi/dashu/compare/0123456...abcdef0",
    })
    .to_string()
    .into_bytes()
}

fn enregistrement(id: &str) -> Vec<u8> {
    json!({"v": 1, "genre": "enregistrement", "id": id, "challenge": "AAAA", "expire": 1_765_584_000})
        .to_string()
        .into_bytes()
}

/// Une commande de `dashu validation`, comme le fait `dashu-validation` :
/// la sortie standard, ou le motif du refus.
async fn cli(app: &TestApp, args: &[&str], input: &[u8]) -> Result<String, String> {
    let mut out = Vec::new();
    executer(&app.state.db, args, &mut &input[..], &mut out, time::now())
        .await
        .map(|()| String::from_utf8(out).unwrap())
        .map_err(|e| format!("{e:#}"))
}

fn dans(secondes: i64) -> String {
    (time::now() + secondes).to_string()
}

/// Dépose pour 12 heures.
async fn deposer(app: &TestApp, id: &str, octets: &[u8]) -> Result<String, String> {
    cli(app, &["deposer", id, &dans(12 * 3600)], octets).await
}

/// Un champ base64url de `n` octets.
fn b64(n: usize) -> String {
    URL_SAFE_NO_PAD.encode(vec![0x5a; n])
}

fn oui(client_data: usize, auth_data: usize, signature: usize, credential: usize) -> String {
    json!({"oui": {
        "clientDataJSON": b64(client_data), "authenticatorData": b64(auth_data),
        "signature": b64(signature), "id": b64(credential),
    }})
    .to_string()
}

fn cle(client_data: usize, spki: usize, credential: usize) -> String {
    json!({"cle": {"clientDataJSON": b64(client_data), "spki": b64(spki), "id": b64(credential)}})
        .to_string()
}

/// Une adresse différente à chaque requête : la limite de 10 par minute et
/// par adresse ne gêne pas les autres tests.
fn adresse() -> String {
    static N: AtomicU32 = AtomicU32::new(1);
    let n = N.fetch_add(1, Ordering::Relaxed);
    format!("198.51.{}.{}", n / 250, n % 250 + 1)
}

/// Ce que ferait la page : un `POST` en `text/plain`, sans cookie.
async fn poster(app: &TestApp, id: &str, corps: impl Into<Vec<u8>>) -> TestResponse {
    app.raw_request(
        Method::POST,
        &format!("/validation/{id}"),
        &[
            ("content-type", "text/plain;charset=UTF-8"),
            ("origin", ORIGIN),
            ("cf-connecting-ip", &adresse()),
        ],
        corps.into(),
    )
    .await
}

async fn lire_page(app: &TestApp, id: &str) -> TestResponse {
    app.raw_request(
        Method::GET,
        &format!("/validation/{id}"),
        &[("origin", ORIGIN), ("cf-connecting-ip", &adresse())],
        Vec::new(),
    )
    .await
}

async fn statut(app: &TestApp, id: &str) -> String {
    sqlx::query_scalar("SELECT statut FROM validations WHERE id = ?")
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn nombre(app: &TestApp) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM validations")
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Les réponses lisibles par la page : l'origine autorisée, jamais en cache,
/// aucun cookie posé.
fn assert_lisible_par_la_page(response: &TestResponse) {
    assert_eq!(response.header("access-control-allow-origin"), ORIGIN);
    assert_eq!(response.header("cache-control"), "no-store");
    assert!(
        !response.headers.contains_key("set-cookie"),
        "aucun cookie posé"
    );
}

#[tokio::test]
async fn validation_deposer() {
    let app = TestApp::new().await;
    let premiere = id(1);
    // Des octets étranges mais du JSON valable : rangés tels quels (espaces,
    // ordre des clés, caractères non ASCII).
    let octets = format!(
        "{{ \"titre\" : \"Mémoire ✔\",\n  \"id\":\"{premiere}\",\"v\":1, \"genre\":\"demande\",\n \"branche\":\"v1\",\"commit\":\"{}\",\"actions\":[\"dashu\"] }}",
        "ab".repeat(20)
    )
    .into_bytes();
    let sortie = deposer(&app, &premiere, &octets).await.unwrap();
    assert!(sortie.contains(&premiere));
    let row: (Vec<u8>, String, i64, i64, String) = sqlx::query_as(
        "SELECT octets, genre, cree_le, expire_le, statut FROM validations WHERE id = ?",
    )
    .bind(&premiere)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(row.0, octets, "octets rangés tels quels");
    assert_eq!(row.1, "demande");
    assert!((row.2 - time::now()).abs() < 5);
    assert!((row.3 - (time::now() + 12 * 3600)).abs() < 5);
    assert_eq!(row.4, "attente");

    // Une nouvelle demande annule la précédente.
    let seconde = id(2);
    deposer(&app, &seconde, &demande(&seconde, "Suivante"))
        .await
        .unwrap();
    assert_eq!(statut(&app, &premiere).await, "annulee");
    assert_eq!(statut(&app, &seconde).await, "attente");
    // Un enregistrement aussi : une seule ligne active à la fois.
    let troisieme = id(3);
    deposer(&app, &troisieme, &enregistrement(&troisieme))
        .await
        .unwrap();
    assert_eq!(statut(&app, &seconde).await, "annulee");
    let genre: String = sqlx::query_scalar("SELECT genre FROM validations WHERE id = ?")
        .bind(&troisieme)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(genre, "enregistrement");

    // Tout ce qui est refusé ne crée rien et n'annule rien.
    let avant = nombre(&app).await;
    let bonne = id(4);
    let valable = demande(&bonne, "Bonne");
    let expire = dans(3600);
    let cas: Vec<(String, String, Vec<u8>)> = vec![
        // identifiant : longueur, majuscules, hors hexadécimal, chemin
        ("court".into(), expire.clone(), valable.clone()),
        ("A".repeat(32), expire.clone(), valable.clone()),
        (
            format!("{}g", "a".repeat(31)),
            expire.clone(),
            valable.clone(),
        ),
        (
            "../../etc/passwd/../../etc/pa".into(),
            expire.clone(),
            valable.clone(),
        ),
        (String::new(), expire.clone(), valable.clone()),
        // date : texte, signe, vide, passée, trop lointaine, notation
        (bonne.clone(), "demain".into(), valable.clone()),
        (bonne.clone(), "+3600".into(), valable.clone()),
        (bonne.clone(), "-1".into(), valable.clone()),
        (bonne.clone(), String::new(), valable.clone()),
        (bonne.clone(), "1e10".into(), valable.clone()),
        (
            bonne.clone(),
            (time::now() - 10).to_string(),
            valable.clone(),
        ),
        (bonne.clone(), dans(25 * 3600), valable.clone()),
        (bonne.clone(), "9".repeat(30), valable.clone()),
        // octets : pas du JSON, mauvaise version, autre identifiant, genre
        // inconnu, commit, branche, actions
        (bonne.clone(), expire.clone(), b"pas du json".to_vec()),
        (bonne.clone(), expire.clone(), Vec::new()),
        (bonne.clone(), expire.clone(), demande(&id(9), "Autre id")),
        (
            bonne.clone(),
            expire.clone(),
            String::from_utf8(valable.clone())
                .unwrap()
                .replace("\"v\":1", "\"v\":2")
                .into_bytes(),
        ),
        (
            bonne.clone(),
            expire.clone(),
            String::from_utf8(valable.clone())
                .unwrap()
                .replace("\"genre\":\"demande\"", "\"genre\":\"autre\"")
                .into_bytes(),
        ),
        (
            bonne.clone(),
            expire.clone(),
            String::from_utf8(valable.clone())
                .unwrap()
                .replace("abcdef0123456789abcdef0123456789abcdef01", "ABCDEF")
                .into_bytes(),
        ),
        (
            bonne.clone(),
            expire.clone(),
            String::from_utf8(valable.clone())
                .unwrap()
                .replace("\"branche\":\"v1\"", "\"branche\":\"v1;rm -rf\"")
                .into_bytes(),
        ),
        (
            bonne.clone(),
            expire.clone(),
            String::from_utf8(valable.clone())
                .unwrap()
                .replace("\"memoire\"", "\"redemarrage\"")
                .into_bytes(),
        ),
        // portfolio va seule, jamais avec une mise à jour de dashu.
        (
            bonne.clone(),
            expire.clone(),
            String::from_utf8(valable.clone())
                .unwrap()
                .replace("\"memoire\"", "\"portfolio\"")
                .into_bytes(),
        ),
    ];
    for (id, expire, octets) in cas {
        let refus = cli(&app, &["deposer", &id, &expire], &octets).await;
        assert!(refus.is_err(), "devait être refusé : {id} {expire}");
    }
    // Un identifiant déjà pris : refusé, l'ancienne ligne active reste active.
    assert!(
        deposer(&app, &troisieme, &enregistrement(&troisieme))
            .await
            .is_err()
    );
    assert_eq!(nombre(&app).await, avant);
    assert_eq!(statut(&app, &troisieme).await, "attente");

    // 16 Kio au plus, à l'octet près (le lien complète, en ASCII).
    let de_taille = |id: &str, taille: usize| {
        let mut json: serde_json::Value = serde_json::from_slice(&demande(id, "T")).unwrap();
        json["lien"] = "".into();
        let vide = json.to_string().len();
        json["lien"] = "a".repeat(taille - vide).into();
        json.to_string().into_bytes()
    };
    let juste = de_taille(&bonne, 16 * 1024);
    assert_eq!(juste.len(), 16 * 1024);
    deposer(&app, &bonne, &juste).await.unwrap();
    let trop = id(5);
    let gros = de_taille(&trop, 16 * 1024 + 1);
    let refus = deposer(&app, &trop, &gros).await.unwrap_err();
    assert!(refus.contains("16384"), "{refus}");
    assert_eq!(statut(&app, &bonne).await, "attente", "l'active reste");

    // Une publication sociale porte son image : jusqu'à 6 Mio, et elle seule.
    let sociale = |id: &str, taille: usize| {
        let mut json: serde_json::Value = serde_json::from_slice(&de_taille(id, 1024)).unwrap();
        json["commit"] = "cd".repeat(32).into();
        json["actions"] = serde_json::json!(["social"]);
        json["image"] = "".into();
        let vide = json.to_string().len();
        json["image"] = "A".repeat(taille - vide).into();
        json.to_string().into_bytes()
    };
    let grosse = id(6);
    let image = sociale(&grosse, 6 * 1024 * 1024);
    deposer(&app, &grosse, &image).await.unwrap();
    let lue = lire_page(&app, &grosse).await;
    assert_eq!(lue.bytes, image, "rendue entière");
    let trop_sociale = id(7);
    let refus = deposer(
        &app,
        &trop_sociale,
        &sociale(&trop_sociale, 6 * 1024 * 1024 + 1),
    )
    .await
    .unwrap_err();
    assert!(refus.contains("6291456"), "{refus}");

    // Commandes inconnues ou incomplètes : l'aide, rien d'autre.
    for args in [
        vec![],
        vec!["deposer"],
        vec!["deposer", &bonne],
        vec!["lire"],
        vec!["supprimer", &bonne],
        vec!["lire", &bonne, "en trop"],
    ] {
        assert!(cli(&app, &args, b"").await.unwrap_err().contains("usage"));
    }
}

#[tokio::test]
async fn validation_get_cors() {
    let app = TestApp::new().await;
    let premiere = id(1);
    let octets = demande(&premiere, "Titre ✔ « é »");
    deposer(&app, &premiere, &octets).await.unwrap();

    // Sans session : un visiteur de l'autre origine lit les octets exacts.
    let response = lire_page(&app, &premiere).await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.bytes, octets);
    assert_eq!(response.header("content-type"), "application/json");
    assert_lisible_par_la_page(&response);
    // Même avec un cookie de session sans valeur : rien n'est lu.
    let avec_cookie = app
        .raw_request(
            Method::GET,
            &format!("/validation/{premiere}"),
            &[
                ("cookie", "dashu=n-importe-quoi"),
                ("cf-connecting-ip", &adresse()),
            ],
            Vec::new(),
        )
        .await;
    assert_eq!(avec_cookie.bytes, octets);
    assert!(!avec_cookie.headers.contains_key("set-cookie"));

    // Inconnu, mal formé : 404, lisible par la page quand même.
    for mauvais in [id(7), "court".into(), "A".repeat(32), "..%2f..".into()] {
        let response = lire_page(&app, &mauvais).await;
        assert_eq!(response.status, StatusCode::NOT_FOUND, "{mauvais}");
        assert_eq!(response.header("access-control-allow-origin"), ORIGIN);
    }

    // Annulé par une demande plus récente : 404.
    let seconde = id(2);
    deposer(&app, &seconde, &demande(&seconde, "Suivante"))
        .await
        .unwrap();
    assert_eq!(
        lire_page(&app, &premiere).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(lire_page(&app, &seconde).await.status, StatusCode::OK);

    // Expiré (même sans que la boucle l'ait marqué) : 404.
    sqlx::query("UPDATE validations SET expire_le = ? WHERE id = ?")
        .bind(time::now() - 1)
        .bind(&seconde)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        lire_page(&app, &seconde).await.status,
        StatusCode::NOT_FOUND
    );
    // Les autres en-têtes de sécurité de dashu restent posés.
    let response = lire_page(&app, &seconde).await;
    assert_eq!(response.header("x-content-type-options"), "nosniff");
}

#[tokio::test]
async fn validation_reponse() {
    let app = TestApp::new().await;
    let demande_id = id(1);
    deposer(&app, &demande_id, &demande(&demande_id, "Titre"))
        .await
        .unwrap();

    // Des champs qui n'ont pas la forme attendue : 400, la demande reste active.
    let mauvais_b64 = oui(100, 37, 71, 32).replace(&b64(37), &format!("{}+/", b64(35)));
    let avec_remplissage = oui(100, 37, 71, 32).replace(&b64(37), &format!("{}=", b64(37)));
    let corps_invalides = vec![
        String::new(),
        "pas du json".into(),
        "[]".into(),
        "{}".into(),
        json!({"non": false}).to_string(),
        json!({"non": "oui"}).to_string(),
        json!({"non": true, "oui": {}}).to_string(),
        json!({"peut-etre": true}).to_string(),
        oui(1025, 37, 71, 32),        // clientDataJSON de plus de 1 Kio
        oui(100, 36, 71, 32),         // authenticatorData : exactement 37 octets
        oui(100, 38, 71, 32),
        oui(100, 37, 73, 32),         // signature de plus de 72 octets
        oui(100, 37, 71, 1024),       // identifiant de plus de 1 023 octets
        oui(100, 37, 0, 32),
        mauvais_b64,
        avec_remplissage,
        json!({"oui": {"clientDataJSON": b64(100), "authenticatorData": b64(37), "signature": b64(71)}}).to_string(),
        json!({"oui": {"clientDataJSON": b64(100), "authenticatorData": b64(37), "signature": b64(71), "id": b64(32), "en trop": 1}}).to_string(),
        json!({"oui": {"clientDataJSON": 12, "authenticatorData": b64(37), "signature": b64(71), "id": b64(32)}}).to_string(),
        // Une clé d'enregistrement pour une demande : autre genre.
        cle(100, 91, 32),
    ];
    for corps in corps_invalides {
        let response = poster(&app, &demande_id, corps.clone()).await;
        assert_eq!(response.status, StatusCode::BAD_REQUEST, "{corps}");
        assert_eq!(response.header("access-control-allow-origin"), ORIGIN);
    }
    assert_eq!(statut(&app, &demande_id).await, "attente");

    // Trop gros : 413, lisible par la page.
    let response = poster(&app, &demande_id, vec![b' '; 8 * 1024 + 1]).await;
    assert_eq!(response.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(response.header("access-control-allow-origin"), ORIGIN);
    assert_eq!(statut(&app, &demande_id).await, "attente");

    // Pas de ligne active : 404 (inconnu, mal formé).
    assert_eq!(
        poster(&app, &id(8), oui(100, 37, 71, 32)).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        poster(&app, "court", oui(100, 37, 71, 32)).await.status,
        StatusCode::NOT_FOUND
    );

    // Un Oui valable : accepté, sans cookie ni jeton ; une seule réponse.
    let bon = oui(100, 37, 71, 32);
    let response = poster(&app, &demande_id, bon.clone()).await;
    assert_eq!(response.status, StatusCode::NO_CONTENT);
    assert_lisible_par_la_page(&response);
    assert_eq!(statut(&app, &demande_id).await, "oui");
    let ligne = cli(&app, &["lire", &demande_id], b"").await.unwrap();
    let valeur: serde_json::Value = serde_json::from_str(&bon).unwrap();
    let champs = &valeur["oui"];
    assert_eq!(
        ligne,
        format!(
            "oui {} {} {} {}\n",
            champs["clientDataJSON"].as_str().unwrap(),
            champs["authenticatorData"].as_str().unwrap(),
            champs["signature"].as_str().unwrap(),
            champs["id"].as_str().unwrap()
        )
    );
    for corps in [bon, json!({"non": true}).to_string()] {
        let response = poster(&app, &demande_id, corps).await;
        assert_eq!(response.status, StatusCode::CONFLICT);
        assert_eq!(response.header("access-control-allow-origin"), ORIGIN);
    }
    assert_eq!(
        statut(&app, &demande_id).await,
        "oui",
        "pas de seconde réponse"
    );

    // Un Non : sans signature.
    let autre = id(2);
    deposer(&app, &autre, &demande(&autre, "Autre"))
        .await
        .unwrap();
    // L'ancienne a déjà sa réponse (un dépôt n'annule que la ligne en
    // attente) : 409.
    assert_eq!(
        poster(&app, &demande_id, oui(100, 37, 71, 32)).await.status,
        StatusCode::CONFLICT
    );
    assert_eq!(
        poster(&app, &autre, json!({"non": true}).to_string())
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(statut(&app, &autre).await, "non");
    assert_eq!(cli(&app, &["lire", &autre], b"").await.unwrap(), "non\n");

    // Annulée par une demande plus récente : 404, pas 409.
    let annulee = id(5);
    deposer(&app, &annulee, &demande(&annulee, "Annulée"))
        .await
        .unwrap();
    deposer(&app, &id(6), &demande(&id(6), "Plus récente"))
        .await
        .unwrap();
    assert_eq!(statut(&app, &annulee).await, "annulee");
    assert_eq!(
        poster(&app, &annulee, oui(100, 37, 71, 32)).await.status,
        StatusCode::NOT_FOUND
    );

    // Expirée sans réponse : 404.
    let expiree = id(3);
    deposer(&app, &expiree, &demande(&expiree, "Expirée"))
        .await
        .unwrap();
    sqlx::query("UPDATE validations SET expire_le = ? WHERE id = ?")
        .bind(time::now() - 1)
        .bind(&expiree)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        poster(&app, &expiree, json!({"non": true}).to_string())
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // Un enregistrement reçoit une clé, pas un Oui ni un Non.
    let enreg = id(4);
    deposer(&app, &enreg, &enregistrement(&enreg))
        .await
        .unwrap();
    for corps in [oui(100, 37, 71, 32), json!({"non": true}).to_string()] {
        assert_eq!(
            poster(&app, &enreg, corps).await.status,
            StatusCode::BAD_REQUEST
        );
    }
    for corps in [cle(100, 90, 32), cle(100, 92, 32), cle(2000, 91, 32)] {
        assert_eq!(
            poster(&app, &enreg, corps).await.status,
            StatusCode::BAD_REQUEST
        );
    }
    let bonne_cle = cle(100, 91, 32);
    assert_eq!(
        poster(&app, &enreg, bonne_cle.clone()).await.status,
        StatusCode::NO_CONTENT
    );
    let ligne = cli(&app, &["lire", &enreg], b"").await.unwrap();
    let champs = serde_json::from_str::<serde_json::Value>(&bonne_cle).unwrap();
    assert_eq!(
        ligne,
        format!(
            "cle {} {} {}\n",
            champs["cle"]["clientDataJSON"].as_str().unwrap(),
            champs["cle"]["spki"].as_str().unwrap(),
            champs["cle"]["id"].as_str().unwrap()
        )
    );
    assert_eq!(
        poster(&app, &enreg, bonne_cle).await.status,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn validation_reponse_limitee_par_adresse() {
    let app = TestApp::new().await;
    let demande_id = id(1);
    deposer(&app, &demande_id, &demande(&demande_id, "Titre"))
        .await
        .unwrap();
    let envoyer = |ip: &'static str| async {
        app.raw_request(
            Method::POST,
            &format!("/validation/{demande_id}"),
            &[("cf-connecting-ip", ip), ("origin", ORIGIN)],
            b"{}".to_vec(),
        )
        .await
    };
    // Dix requêtes par minute et par adresse IP : la onzième est refusée.
    for _ in 0..10 {
        assert_eq!(envoyer("203.0.113.9").await.status, StatusCode::BAD_REQUEST);
    }
    let response = envoyer("203.0.113.9").await;
    assert_eq!(response.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(response.header("access-control-allow-origin"), ORIGIN);
    // Une autre adresse n'est pas touchée.
    assert_eq!(
        envoyer("203.0.113.10").await.status,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn validation_lire() {
    let app = TestApp::new().await;
    let premiere = id(1);
    deposer(&app, &premiere, &demande(&premiere, "Titre"))
        .await
        .unwrap();
    // Attente : une ligne, et rien d'autre.
    assert_eq!(
        cli(&app, &["lire", &premiere], b"").await.unwrap(),
        "attente\n"
    );

    // Annulée, inconnue, mal formée, expirée : un refus, jamais une ligne.
    let seconde = id(2);
    deposer(&app, &seconde, &demande(&seconde, "Suivante"))
        .await
        .unwrap();
    for refusee in [premiere.clone(), id(9), "court".into(), "A".repeat(32)] {
        assert!(
            cli(&app, &["lire", &refusee], b"").await.is_err(),
            "{refusee}"
        );
    }
    sqlx::query("UPDATE validations SET expire_le = ? WHERE id = ?")
        .bind(time::now() - 1)
        .bind(&seconde)
        .execute(&app.state.db)
        .await
        .unwrap();
    let refus = cli(&app, &["lire", &seconde], b"").await.unwrap_err();
    assert!(refus.contains("expiree"), "{refus}");
    assert_eq!(statut(&app, &seconde).await, "expiree");

    // Le résultat d'une demande close n'est plus une réponse à lire.
    let troisieme = id(3);
    deposer(&app, &troisieme, &demande(&troisieme, "Faite"))
        .await
        .unwrap();
    assert_eq!(
        poster(&app, &troisieme, oui(100, 37, 71, 32)).await.status,
        StatusCode::NO_CONTENT
    );
    assert!(
        cli(&app, &["lire", &troisieme], b"")
            .await
            .unwrap()
            .starts_with("oui ")
    );
    cli(&app, &["resultat", &troisieme, "faite"], b"ok")
        .await
        .unwrap();
    assert!(cli(&app, &["lire", &troisieme], b"").await.is_err());
}

#[tokio::test]
async fn validation_resultat_et_annuler() {
    let app = TestApp::new().await;
    let premiere = id(1);
    deposer(&app, &premiere, &demande(&premiere, "Titre"))
        .await
        .unwrap();

    // Pas de résultat sans Oui.
    assert!(
        cli(&app, &["resultat", &premiere, "faite"], b"ok")
            .await
            .is_err()
    );
    poster(&app, &premiere, oui(100, 37, 71, 32)).await;
    // Résultat inconnu, texte trop long, identifiant faux : refus.
    assert!(
        cli(&app, &["resultat", &premiere, "reussie"], b"ok")
            .await
            .is_err()
    );
    assert!(
        cli(&app, &["resultat", &premiere, "faite"], &vec![b'x'; 2049])
            .await
            .is_err()
    );
    assert!(
        cli(&app, &["resultat", "court", "faite"], b"ok")
            .await
            .is_err()
    );
    assert_eq!(statut(&app, &premiere).await, "oui");
    // Contrôles et caractères invisibles retirés ; 2 Kio exacts acceptés.
    cli(
        &app,
        &["resultat", &premiere, "echouee"],
        "mise à jour\n\u{1b}[31mrouge\u{1b}[0m \u{202e}fin\u{0}".as_bytes(),
    )
    .await
    .unwrap();
    let (etat, texte): (String, String) =
        sqlx::query_as("SELECT statut, resultat FROM validations WHERE id = ?")
            .bind(&premiere)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(etat, "echouee");
    assert_eq!(texte, "mise à jour [31mrouge[0m fin");
    // Un seul résultat par demande.
    assert!(
        cli(&app, &["resultat", &premiere, "faite"], b"ok")
            .await
            .is_err()
    );

    // Une demande qui a reçu un Non n'a pas de résultat.
    let seconde = id(2);
    deposer(&app, &seconde, &demande(&seconde, "Non"))
        .await
        .unwrap();
    poster(&app, &seconde, json!({"non": true}).to_string()).await;
    assert!(
        cli(&app, &["resultat", &seconde, "faite"], b"")
            .await
            .is_err()
    );

    // Annuler : une ligne ouverte devient annulée, une ligne close ne bouge
    // pas, une ligne inconnue est une erreur.
    assert!(
        cli(&app, &["annuler", &seconde], b"")
            .await
            .unwrap()
            .contains("annulée")
    );
    assert_eq!(statut(&app, &seconde).await, "annulee");
    assert!(
        cli(&app, &["annuler", &seconde], b"")
            .await
            .unwrap()
            .contains("déjà close")
    );
    assert!(
        cli(&app, &["annuler", &premiere], b"")
            .await
            .unwrap()
            .contains("déjà close")
    );
    assert_eq!(statut(&app, &premiere).await, "echouee");
    assert!(cli(&app, &["annuler", &id(9)], b"").await.is_err());
    // Une demande sans réponse, expirée : annuler la close sans erreur.
    let troisieme = id(3);
    deposer(&app, &troisieme, &demande(&troisieme, "Expirée"))
        .await
        .unwrap();
    sqlx::query("UPDATE validations SET expire_le = ? WHERE id = ?")
        .bind(time::now() - 1)
        .bind(&troisieme)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert!(cli(&app, &["annuler", &troisieme], b"").await.is_ok());
}

/// `dashu validation …` lancé comme `dashu-validation` le fait : les octets
/// sur l'entrée standard, un refus sur la sortie d'erreur avec le code 1.
#[tokio::test]
async fn validation_commande_du_binaire() {
    let app = TestApp::new().await;
    let premiere = id(1);
    let expire = dans(3600);
    let (ok, sortie, erreur) = app.run_binary_with_input(
        &["validation", "deposer", &premiere, &expire],
        &demande(&premiere, "Par le binaire"),
    );
    assert!(ok, "{erreur}");
    assert!(sortie.contains(&premiere));
    let (ok, sortie, _) = app.run_binary_with_input(&["validation", "lire", &premiere], b"");
    assert!(ok);
    assert_eq!(sortie, "attente\n");
    let (ok, sortie, erreur) = app.run_binary_with_input(
        &["validation", "deposer", &premiere, &expire],
        b"pas du json",
    );
    assert!(!ok);
    assert!(sortie.is_empty());
    assert!(erreur.contains("JSON"), "{erreur}");
    let (ok, sortie, erreur) = app.run_binary_with_input(&["validation", "lire", &id(9)], b"");
    assert!(!ok && sortie.is_empty(), "{erreur}");
    let (ok, _, erreur) = app.run_binary_with_input(&["validation"], b"");
    assert!(!ok);
    assert!(erreur.contains("usage"), "{erreur}");
    // Le binaire et le serveur parlent de la même base.
    assert_eq!(lire_page(&app, &premiere).await.status, StatusCode::OK);
}

#[tokio::test]
async fn validation_notification() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let (origin, got) = fake_service(&app).await;
    let mut telephone_alice = device();
    let telephone_bob = device();
    // Alice est la première inscrite, donc l'administratrice.
    let admin: bool = sqlx::query_scalar("SELECT is_admin FROM users WHERE email = ?")
        .bind(ALICE)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert!(admin);
    let premiere = id(1);
    deposer(
        &app,
        &premiere,
        &demande(&premiere, "Titre\u{202e} piégé\u{200b}"),
    )
    .await
    .unwrap();

    // Aucun appareil : rien ne part, et la notification reste due.
    dashu::push::remind(&app.state, time::now()).await.unwrap();
    assert!(got.lock().unwrap().is_empty());
    let notifiee: Option<i64> =
        sqlx::query_scalar("SELECT notifie_le FROM validations WHERE id = ?")
            .bind(&premiere)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert!(notifiee.is_none());

    for (client, appareil, chemin) in [
        (&mut alice, &telephone_alice, "/alice"),
        (&mut bob, &telephone_bob, "/bob"),
    ] {
        let reponse = client
            .post_json(
                "/settings/notifications/abonnement",
                &subscription(&format!("{origin}{chemin}"), appareil),
            )
            .await;
        assert_eq!(reponse.status, StatusCode::NO_CONTENT);
    }

    // Une fois, aux appareils de l'administratrice seulement.
    dashu::push::remind(&app.state, time::now()).await.unwrap();
    dashu::push::remind(&app.state, time::now()).await.unwrap();
    let recus = got.lock().unwrap().clone();
    assert_eq!(recus.len(), 1, "une seule notification");
    assert_eq!(recus[0].0, "/alice");
    let message = decrypt(&mut telephone_alice, &recus[0].2);
    assert_eq!(message["title"], "Mise à jour à valider");
    assert_eq!(
        message["body"],
        "v1 abcdef0 « Titre piégé » : mémoire, dashu, atelier"
    );
    assert_eq!(message["url"], format!("{ORIGIN}/#{premiere}"));

    // Le Oui, puis le résultat : une seconde notification, une seule fois.
    assert_eq!(
        poster(&app, &premiere, oui(100, 37, 71, 32)).await.status,
        StatusCode::NO_CONTENT
    );
    dashu::push::remind(&app.state, time::now()).await.unwrap();
    assert_eq!(got.lock().unwrap().len(), 1, "la réponse ne notifie pas");
    cli(
        &app,
        &["resultat", &premiere, "faite"],
        b"memoire, dashu, atelier : ok",
    )
    .await
    .unwrap();
    let mut telephone_alice = device();
    // Un nouvel appareil pour lire la seconde (la clé de l'autre est à usage unique).
    let reponse = alice
        .post_json(
            "/settings/notifications/abonnement",
            &subscription(&format!("{origin}/alice"), &telephone_alice),
        )
        .await;
    assert_eq!(reponse.status, StatusCode::NO_CONTENT);
    dashu::push::remind(&app.state, time::now()).await.unwrap();
    dashu::push::remind(&app.state, time::now()).await.unwrap();
    let recus = got.lock().unwrap().clone();
    assert_eq!(recus.len(), 2);
    let message = decrypt(&mut telephone_alice, &recus[1].2);
    assert_eq!(message["title"], "Mise à jour faite : abcdef0");
    assert_eq!(message["body"], "memoire, dashu, atelier : ok");
    assert_eq!(message["url"], "/");

    // Un enregistrement : sa notification ouvre la page d'enregistrement.
    let enreg = id(2);
    deposer(&app, &enreg, &enregistrement(&enreg))
        .await
        .unwrap();
    let mut telephone_alice = device();
    alice
        .post_json(
            "/settings/notifications/abonnement",
            &subscription(&format!("{origin}/alice"), &telephone_alice),
        )
        .await;
    dashu::push::remind(&app.state, time::now()).await.unwrap();
    let recus = got.lock().unwrap().clone();
    assert_eq!(recus.len(), 3);
    let message = decrypt(&mut telephone_alice, &recus[2].2);
    assert_eq!(message["title"], "Enregistrer la clé de validation");
    assert_eq!(message["url"], format!("{ORIGIN}/#enregistrer={enreg}"));

    // Une demande expirée avant d'être notifiée ne part jamais.
    let expiree = id(3);
    deposer(&app, &expiree, &demande(&expiree, "Trop tard"))
        .await
        .unwrap();
    sqlx::query("UPDATE validations SET expire_le = ? WHERE id = ?")
        .bind(time::now() - 1)
        .bind(&expiree)
        .execute(&app.state.db)
        .await
        .unwrap();
    dashu::push::remind(&app.state, time::now()).await.unwrap();
    assert_eq!(got.lock().unwrap().len(), 3);
    assert_eq!(statut(&app, &expiree).await, "expiree");

    // Les lignes de plus de 30 jours sont effacées par la même passe.
    sqlx::query("UPDATE validations SET cree_le = ? WHERE id = ?")
        .bind(time::now() - 31 * 24 * 3600)
        .bind(&premiere)
        .execute(&app.state.db)
        .await
        .unwrap();
    dashu::push::remind(&app.state, time::now()).await.unwrap();
    assert_eq!(nombre(&app).await, 2);
}

/// Abonne un appareil de plus sous `origine/chemin`.
async fn abonner(
    client: &mut crate::common::Client,
    origine: &str,
    chemin: &str,
    tel: &crate::common::Device,
) {
    let reponse = client
        .post_json(
            "/settings/notifications/abonnement",
            &subscription(&format!("{origine}{chemin}"), tel),
        )
        .await;
    assert_eq!(reponse.status, StatusCode::NO_CONTENT);
}

/// Le cas du 20 décembre : l'ancien appareil (icône retirée de l'écran
/// d'accueil) accepte l'envoi sans rien afficher, la demande est marquée
/// notifiée. Sans réponse, elle est renvoyée à 30 minutes puis à 2 heures,
/// à tous les appareils (le nouveau compris), jamais plus de deux fois, ni
/// après une réponse, ni après son expiration.
#[tokio::test]
async fn validation_rappel_sans_reponse() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (origin, got) = fake_service(&app).await;
    let paths = || {
        got.lock()
            .unwrap()
            .iter()
            .map(|(chemin, _, _)| chemin.clone())
            .collect::<Vec<_>>()
    };
    abonner(&mut alice, &origin, "/ancien", &device()).await;
    let premiere = id(1);
    deposer(&app, &premiere, &demande(&premiere, "Mise a jour"))
        .await
        .unwrap();
    let t0 = time::now();
    dashu::push::remind(&app.state, t0).await.unwrap();
    assert_eq!(paths(), ["/ancien"], "première notification");

    // Le nouvel appareil s'abonne après : il ne reçoit rien tant que le
    // délai n'est pas passé, et rien ne repart avant.
    let mut nouveau = device();
    abonner(&mut alice, &origin, "/nouveau", &nouveau).await;
    dashu::push::remind(&app.state, t0 + 29 * 60).await.unwrap();
    assert_eq!(paths(), ["/ancien"], "pas avant 30 minutes");

    // 30 minutes : un rappel, aux deux appareils, une seule fois.
    dashu::push::remind(&app.state, t0 + 31 * 60).await.unwrap();
    dashu::push::remind(&app.state, t0 + 32 * 60).await.unwrap();
    assert_eq!(paths().len(), 3);
    assert_eq!(&paths()[1..], ["/ancien", "/nouveau"]);
    let message = decrypt(&mut nouveau, &got.lock().unwrap()[2].2);
    assert_eq!(message["title"], "Rappel : Mise à jour à valider");
    assert_eq!(message["tag"], format!("validation-{premiere}-rappel1"));
    assert_eq!(message["url"], format!("{ORIGIN}/#{premiere}"));

    // 2 heures : le second et dernier rappel.
    let mut nouveau = device();
    abonner(&mut alice, &origin, "/nouveau", &nouveau).await;
    dashu::push::remind(&app.state, t0 + 119 * 60)
        .await
        .unwrap();
    assert_eq!(paths().len(), 3, "pas avant 2 heures");
    dashu::push::remind(&app.state, t0 + 121 * 60)
        .await
        .unwrap();
    assert_eq!(paths().len(), 5);
    let message = decrypt(&mut nouveau, &got.lock().unwrap()[4].2);
    assert_eq!(message["tag"], format!("validation-{premiere}-rappel2"));

    // Plus de deux rappels, jusqu'à l'expiration.
    dashu::push::remind(&app.state, t0 + 6 * 3600)
        .await
        .unwrap();
    dashu::push::remind(&app.state, t0 + 11 * 3600)
        .await
        .unwrap();
    assert_eq!(paths().len(), 5, "deux rappels au plus");
    dashu::push::remind(&app.state, t0 + 13 * 3600)
        .await
        .unwrap();
    assert_eq!(statut(&app, &premiere).await, "expiree");
    assert_eq!(paths().len(), 5);
}

/// Une demande qui a reçu une réponse, ou qu'une autre a remplacée, n'est
/// pas renvoyée ; un envoi que personne n'a accepté ne consomme pas le
/// rappel.
#[tokio::test]
async fn validation_rappel_seulement_si_sans_reponse() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let (origin, got) = fake_service(&app).await;
    let nombre_recus = || got.lock().unwrap().len();
    abonner(&mut alice, &origin, "/alice", &device()).await;

    // Un Non : plus de rappel.
    let refusee = id(1);
    deposer(&app, &refusee, &demande(&refusee, "Refusée"))
        .await
        .unwrap();
    let t0 = time::now();
    dashu::push::remind(&app.state, t0).await.unwrap();
    assert_eq!(nombre_recus(), 1);
    assert_eq!(
        poster(&app, &refusee, r#"{"non":true}"#).await.status,
        StatusCode::NO_CONTENT
    );
    dashu::push::remind(&app.state, t0 + 31 * 60).await.unwrap();
    assert_eq!(nombre_recus(), 1, "pas de rappel après un Non");

    // Une demande remplacée par une autre : seule la nouvelle est rappelée.
    let ancienne = id(2);
    deposer(&app, &ancienne, &demande(&ancienne, "Ancienne"))
        .await
        .unwrap();
    let nouvelle = id(3);
    deposer(&app, &nouvelle, &demande(&nouvelle, "Nouvelle"))
        .await
        .unwrap();
    dashu::push::remind(&app.state, t0 + 40 * 60).await.unwrap();
    assert_eq!(nombre_recus(), 2, "seule la nouvelle est notifiée");

    // Un abonnement que le service de notification refuse (adresse hors
    // liste) : le rappel n'est pas noté, il repart dès qu'un appareil
    // l'accepte.
    sqlx::query("UPDATE push_subscriptions SET endpoint = 'https://exemple.invalid/x'")
        .execute(&app.state.db)
        .await
        .unwrap();
    dashu::push::remind(&app.state, t0 + 80 * 60).await.unwrap();
    assert_eq!(nombre_recus(), 2, "aucun appareil n'a accepté");
    sqlx::query("UPDATE push_subscriptions SET endpoint = ?")
        .bind(format!("{origin}/alice"))
        .execute(&app.state.db)
        .await
        .unwrap();
    dashu::push::remind(&app.state, t0 + 81 * 60).await.unwrap();
    assert_eq!(
        nombre_recus(),
        3,
        "le rappel repart quand un appareil répond"
    );
}

/// Le service worker n'ouvre que dashu et `https://valider.dashu.dev`, celle-ci
/// par `openWindow` seulement. Joué par `node`, avec de faux `clients` ; sauté
/// si `node` manque.
#[tokio::test]
async fn validation_service_worker() {
    let Ok(version) = std::process::Command::new("node").arg("--version").output() else {
        eprintln!("node absent : service worker non joué");
        return;
    };
    assert!(version.status.success());
    let dossier = std::env::temp_dir().join(format!("dashu-sw-{}", std::process::id()));
    std::fs::create_dir_all(&dossier).unwrap();
    let banc = dossier.join("banc.js");
    std::fs::write(
        &banc,
        r#"
const fs = require("fs");
const source = fs.readFileSync(process.argv[2], "utf8");
const handlers = {};
const opened = [], navigated = [];
let focused = 0;
const fenetre = {
  url: "https://app.dashu.dev/calendar",
  focus: async () => { focused++; },
  navigate: async (url) => { navigated.push(url); },
};
const fausseSelf = {
  location: { origin: "https://app.dashu.dev" },
  addEventListener: (type, fn) => { handlers[type] = fn; },
  skipWaiting() {},
  clients: { claim() {}, matchAll: async () => [fenetre], openWindow: async (url) => { opened.push(url); } },
  registration: { showNotification() {} },
};
new Function("self", source)(fausseSelf);
async function toucher(url) {
  opened.length = 0; navigated.length = 0; focused = 0;
  const attentes = [];
  handlers.notificationclick({ notification: { close() {}, data: { url } }, waitUntil: (p) => attentes.push(p) });
  await Promise.all(attentes);
  return { opened: [...opened], navigated: [...navigated], focused };
}
(async () => {
  const sortie = {};
  for (const url of JSON.parse(process.argv[3])) sortie[url] = await toucher(url);
  console.log(JSON.stringify(sortie));
})();
"#,
    )
    .unwrap();
    let sw = format!("{}/src/push/sw.js", env!("CARGO_MANIFEST_DIR"));
    let valable = format!("{ORIGIN}/#{}", id(1));
    let refusees = [
        "https://evil.example/".to_string(),
        "https://valider.dashu.dev.evil.example/#x".into(),
        "https://evilvalider.dashu.dev/".into(),
        "http://valider.dashu.dev/".into(),
        "https://valider.dashu.dev:8443/".into(),
        "https://dashu.dev/".into(),
        "https://app.dashu.dev.evil.example/".into(),
        "https://user:pass@evil.example/".into(),
        "javascript:alert(1)".into(),
    ];
    let mut urls = vec![valable.clone(), "/calendar?view=day".into()];
    urls.extend(refusees.iter().cloned());
    let sortie = std::process::Command::new("node")
        .arg(&banc)
        .arg(&sw)
        .arg(serde_json::to_string(&urls).unwrap())
        .output()
        .unwrap();
    assert!(
        sortie.status.success(),
        "{}",
        String::from_utf8_lossy(&sortie.stderr)
    );
    let resultat: serde_json::Value = serde_json::from_slice(&sortie.stdout).unwrap();
    // La page de validation : une nouvelle fenêtre, aucune fenêtre de dashu
    // touchée.
    assert_eq!(
        resultat[&valable],
        json!({"opened": [valable], "navigated": [], "focused": 0})
    );
    // Une page de dashu : la fenêtre ouverte est dirigée, rien n'est ouvert.
    assert_eq!(
        resultat["/calendar?view=day"],
        json!({"opened": [], "navigated": ["https://app.dashu.dev/calendar?view=day"], "focused": 1})
    );
    // Toute autre origine reste refusée.
    for refusee in refusees {
        assert_eq!(
            resultat[&refusee],
            json!({"opened": [], "navigated": [], "focused": 0}),
            "{refusee}"
        );
    }
    let _ = std::fs::remove_dir_all(&dossier);
}
