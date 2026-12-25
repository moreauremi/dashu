//! Connexion Microsoft Entra ID des écoles (migration 0056) : parcours, cas
//! d'attaque de la spec (§ 5), « Microsoft seul », déclencheurs. Tout passe
//! par le faux émetteur local (common/entra.rs) : aucun appel à Microsoft.

use std::sync::atomic::{AtomicUsize, Ordering};

use axum::http::StatusCode;
use dashu::organisations::{self, Refusees};

use crate::common::entra::{CLE_A, CLE_A_FAUSSE, CLE_B, CLIENT_ID, FauxEntra, Jeton, TID_A, TID_B};
use crate::common::{Client, PASSWORD, TestApp, TestResponse, between};

pub(crate) const ADMIN_A: &str = "direction@ecole-a.test";
const ADMIN_B: &str = "direction@ecole-b.test";
const RETOUR: &str = "http://localhost:3000/auth/microsoft/callback";
const ECHEC: &str = "/login?e=microsoft";
const REFUS: &str = "/login?e=microsoft-refuse";
/// Un locataire qui n'est celui d'aucune école.
const TID_INCONNU: &str = "cccccccc-0000-4000-8000-00000000000c";

pub(crate) struct Pilote {
    pub(crate) app: TestApp,
    faux: FauxEntra,
    pub(crate) a: i64,
    b: i64,
    pub(crate) lien_a: String,
}

/// Deux écoles : A (`ecole-a.test`, locataire A, avec son lien) et B
/// (`ecole-b.test`, locataire B).
pub(crate) async fn pilote() -> Pilote {
    let faux = FauxEntra::demarrer().await;
    let app = TestApp::pilote_microsoft(&faux.base).await;
    let db = &app.state.db;
    let a = organisations::creer(db, "École A", "ecole-a.test", ADMIN_A, &Refusees::default())
        .await
        .unwrap();
    let b = organisations::creer(db, "École B", "ecole-b.test", ADMIN_B, &Refusees::default())
        .await
        .unwrap();
    organisations::microsoft(db, a, TID_A).await.unwrap();
    organisations::microsoft(db, b, TID_B).await.unwrap();
    let lien_a = organisations::lien_creer(db, a, 60, 150).await.unwrap();
    Pilote {
        app,
        faux,
        a,
        b,
        lien_a,
    }
}

/// Ce que l'adresse de Microsoft emporte.
pub(crate) struct Depart {
    url: url::Url,
    state: String,
    nonce: String,
    challenge: String,
}

impl Depart {
    pub(crate) fn param(&self, nom: &str) -> Option<String> {
        self.url
            .query_pairs()
            .find(|(k, _)| k == nom)
            .map(|(_, v)| v.into_owned())
    }
}

pub(crate) fn depart_de(response: &TestResponse) -> Depart {
    assert_eq!(response.status, StatusCode::SEE_OTHER, "{}", response.body);
    let url = url::Url::parse(response.location()).expect("adresse de Microsoft");
    let param = |nom: &str| {
        url.query_pairs()
            .find(|(k, _)| k == nom)
            .map(|(_, v)| v.into_owned())
            .unwrap_or_else(|| panic!("{nom} absent de {url}"))
    };
    Depart {
        state: param("state"),
        nonce: param("nonce"),
        challenge: param("code_challenge"),
        url,
    }
}

pub(crate) fn csrf_de(page: &TestResponse) -> String {
    between(&page.body, "name=\"_csrf\" value=\"", "\"")
        .expect("jeton CSRF")
        .to_string()
}

/// La page de connexion, puis le bouton « Se connecter avec Microsoft ».
pub(crate) async fn partir(navigateur: &mut Client) -> Depart {
    let page = navigateur.get("/login").await;
    assert!(
        page.body.contains("Se connecter avec Microsoft"),
        "{}",
        page.body
    );
    let csrf = csrf_de(&page);
    let response = navigateur
        .post_without_csrf("/auth/microsoft", &[("_csrf", &csrf)])
        .await;
    depart_de(&response)
}

/// Le chemin de l'adresse de Microsoft : `organizations`, jamais `common`.
const AUTORISER: &str = "/organizations/oauth2/v2.0/authorize";

/// Le retour de Microsoft avec ce jeton (un code par départ).
pub(crate) async fn revenir(
    p: &Pilote,
    navigateur: &mut Client,
    depart: &Depart,
    jeton: &Jeton,
) -> TestResponse {
    let code = format!("code-{}", depart.state);
    p.faux.emettre(&code, jeton, &depart.challenge, RETOUR);
    navigateur
        .get(&format!(
            "/auth/microsoft/callback?code={code}&state={}",
            depart.state
        ))
        .await
}

/// Un membre de l'école A avec le nonce du départ.
pub(crate) fn membre_a(p: &Pilote, depart: &Depart, oid: &str, adresse: &str) -> Jeton {
    Jeton::membre(&p.faux.base, TID_A, &depart.nonce, oid, adresse)
}

/// La page « Créer ton compte », puis son envoi (avec ou sans les cases).
pub(crate) async fn creer(navigateur: &mut Client, cases: bool) -> TestResponse {
    creer_nom(navigateur, cases, None).await
}

/// La création de compte. `nom` : ce que la personne tape dans le champ ; sans lui, comme un navigateur : le nom
/// proposé (prénom.nom) part tel quel, et sans proposition la personne en choisit un.
pub(crate) async fn creer_nom(
    navigateur: &mut Client,
    cases: bool,
    nom: Option<&str>,
) -> TestResponse {
    static SUITE: AtomicUsize = AtomicUsize::new(0);
    let page = navigateur.get("/auth/microsoft/creer").await;
    if page.status != StatusCode::OK {
        return page;
    }
    let csrf = csrf_de(&page);
    let propose = between(&page.body, "name=\"username\" value=\"", "\"").unwrap_or_default();
    let nom = match nom {
        Some(nom) => nom.to_string(),
        None if !propose.is_empty() => propose.to_string(),
        None => format!("eleve.{}", SUITE.fetch_add(1, Ordering::Relaxed) + 1),
    };
    let mut form = vec![("_csrf", csrf.as_str()), ("username", nom.as_str())];
    if cases {
        form.extend([("adulte", "on"), ("cgu", "on")]);
    }
    navigateur
        .post_without_csrf("/auth/microsoft/creer", &form)
        .await
}

/// Connexion complète d'un nouveau membre de A : départ, retour, création.
pub(crate) async fn inscrire(p: &Pilote, oid: &str, adresse: &str) -> Client {
    let mut navigateur = p.app.client();
    let depart = partir(&mut navigateur).await;
    let jeton = membre_a(p, &depart, oid, adresse);
    let retour = revenir(p, &mut navigateur, &depart, &jeton).await;
    assert_eq!(
        retour.location(),
        "/auth/microsoft/creer",
        "{}",
        retour.body
    );
    let cree = creer(&mut navigateur, true).await;
    assert_eq!(cree.location(), "/", "{}", cree.body);
    navigateur
}

async fn comptes(app: &TestApp) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn lien_de(app: &TestApp, email: &str) -> (Option<String>, Option<String>) {
    sqlx::query_as("SELECT entra_tid, entra_oid FROM users WHERE email = ?")
        .bind(email)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn sans_croisement(app: &TestApp) {
    assert!(
        organisations::croisements(&app.state.db)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn premiere_connexion_creation_puis_retour_par_oid() {
    let p = pilote().await;
    let mut navigateur = p.app.client();
    let depart = partir(&mut navigateur).await;

    // L'adresse de Microsoft : `organizations` (comptes d'école), jamais
    // `common` ; aucune adresse demandée à l'élève.
    assert_eq!(
        format!(
            "{}://{}{}",
            depart.url.scheme(),
            depart.url.authority(),
            depart.url.path()
        ),
        format!("{}{AUTORISER}", p.faux.base)
    );
    assert_eq!(depart.param("client_id").as_deref(), Some(CLIENT_ID));
    assert_eq!(depart.param("redirect_uri").as_deref(), Some(RETOUR));
    assert_eq!(
        depart.param("code_challenge_method").as_deref(),
        Some("S256")
    );
    assert_eq!(depart.param("prompt").as_deref(), Some("select_account"));
    assert_eq!(depart.param("login_hint"), None);
    assert_eq!(depart.param("response_mode"), None, "retour en GET");
    let scope = depart.param("scope").unwrap();
    for s in ["openid", "profile", "email"] {
        assert!(scope.split(' ').any(|x| x == s), "{scope}");
    }
    // `User.Read` : la photo du profil, par Graph ; rien d'autre.
    assert!(scope.split(' ').any(|x| x == "User.Read"), "{scope}");
    assert_eq!(scope.split(' ').count(), 4, "{scope}");

    let jeton = membre_a(&p, &depart, "oid-eleve1", "Eleve1@ecole-a.test");
    let retour = revenir(&p, &mut navigateur, &depart, &jeton).await;
    assert_eq!(retour.location(), "/auth/microsoft/creer");
    let avant = comptes(&p.app).await;

    // La page dit l'école et l'adresse ; sans les cases, rien n'est créé.
    let page = navigateur.get("/auth/microsoft/creer").await;
    assert!(page.body.contains("École A"), "{}", page.body);
    assert!(page.body.contains("eleve1@ecole-a.test"));
    assert!(page.body.contains("Si ton école ouvre l'annuaire, ses inscrits y verront ton prénom, ton nom et ton @nom, jamais ton adresse ni ta photo sans ton accord."));
    // Deux liens distincts : la note d'information et les CGU.
    assert!(
        page.body
            .contains("href=\"/confidentialite#ecole\">note d'information</a>")
    );
    assert!(page.body.contains("href=\"/cgu\">CGU de Survol</a>"));
    let sans = creer(&mut navigateur, false).await;
    assert_eq!(sans.status, StatusCode::BAD_REQUEST);
    assert_eq!(comptes(&p.app).await, avant);

    let cree = creer(&mut navigateur, true).await;
    assert_eq!(cree.location(), "/");
    assert_eq!(navigateur.get("/").await.status, StatusCode::OK);
    let (org, mdp, tid, oid, adulte): (i64, Option<String>, String, String, Option<i64>) =
        sqlx::query_as(
            "SELECT organisation_id, password_hash, entra_tid, entra_oid, adult_confirmed_at
               FROM users WHERE email = 'eleve1@ecole-a.test'",
        )
        .fetch_one(&p.app.state.db)
        .await
        .unwrap();
    assert_eq!(
        (org, mdp, tid.as_str(), oid.as_str()),
        (p.a, None, TID_A, "oid-eleve1")
    );
    assert!(adulte.is_some());
    // La page de création ne sert plus.
    assert_eq!(
        navigateur.get("/auth/microsoft/creer").await.status,
        StatusCode::NOT_FOUND
    );

    // Seconde connexion : par (tid, oid), même si l'adresse a changé.
    let mut autre = p.app.client();
    let depart = partir(&mut autre).await;
    let jeton = membre_a(&p, &depart, "oid-eleve1", "prenom.nom@ecole-a.test");
    let retour = revenir(&p, &mut autre, &depart, &jeton).await;
    assert_eq!(retour.location(), "/", "{} {}", retour.status, retour.body);
    assert_eq!(autre.get("/").await.status, StatusCode::OK);
    assert_eq!(comptes(&p.app).await, avant + 1);

    // Le code s'échange sur `organizations` ; seules les métadonnées et les
    // clés du locataire de A ont été lues.
    for appel in p.faux.appels() {
        assert!(
            appel.starts_with(&format!("/{TID_A}/"))
                || appel == "/organizations/oauth2/v2.0/token"
                || appel == "/graph/v1.0/me/photo/$value",
            "{appel}"
        );
    }
    sans_croisement(&p.app).await;
}

#[tokio::test]
async fn bouton_du_lien_de_l_ecole() {
    let p = pilote().await;
    let mut navigateur = p.app.client();
    let chemin = format!("/rejoindre/{}", p.lien_a);
    let page = navigateur.get(&chemin).await;
    assert!(
        page.body.contains(&format!("{chemin}/microsoft")),
        "{}",
        page.body
    );
    let csrf = csrf_de(&page);
    let response = navigateur
        .post_without_csrf(&format!("{chemin}/microsoft"), &[("_csrf", &csrf)])
        .await;
    let depart = depart_de(&response);
    assert_eq!(depart.url.path(), AUTORISER);
    assert_eq!(depart.param("login_hint"), None);
    let jeton = membre_a(&p, &depart, "oid-lien", "lien@ecole-a.test");
    assert_eq!(
        revenir(&p, &mut navigateur, &depart, &jeton)
            .await
            .location(),
        "/auth/microsoft/creer"
    );

    // Un jeton valide de l'école B dans le flux du lien de A : refusé.
    let mut navigateur = p.app.client();
    let page = navigateur.get(&chemin).await;
    let csrf = csrf_de(&page);
    let response = navigateur
        .post_without_csrf(&format!("{chemin}/microsoft"), &[("_csrf", &csrf)])
        .await;
    let depart = depart_de(&response);
    let jeton = Jeton::membre(
        &p.faux.base,
        TID_B,
        &depart.nonce,
        "oid-b",
        "x@ecole-b.test",
    );
    let retour = revenir(&p, &mut navigateur, &depart, &jeton).await;
    assert_eq!(retour.location(), REFUS);
    assert_eq!(
        navigateur.get("/auth/microsoft/creer").await.status,
        StatusCode::NOT_FOUND
    );

    // Une école sans locataire : pas de bouton, et le départ est un 404.
    let db = &p.app.state.db;
    let c = organisations::creer(
        db,
        "École C",
        "ecole-c.test",
        "direction@ecole-c.test",
        &Refusees::default(),
    )
    .await
    .unwrap();
    let lien_c = organisations::lien_creer(db, c, 60, 150).await.unwrap();
    let mut navigateur = p.app.client();
    let page = navigateur.get(&format!("/rejoindre/{lien_c}")).await;
    assert!(!page.body.contains("/microsoft"), "{}", page.body);
    let csrf = csrf_de(&page);
    let response = navigateur
        .post_without_csrf(
            &format!("/rejoindre/{lien_c}/microsoft"),
            &[("_csrf", &csrf)],
        )
        .await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
}

type Piege = fn(&mut Jeton, &str);

/// Chaque jeton piégé est refusé, et aucun compte n'est créé.
#[tokio::test]
async fn jetons_pieges_refuses() {
    let p = pilote().await;
    let base = p.faux.base.clone();
    let cas: Vec<(&str, Piege, &str)> = vec![
        ("nonce faux", |j, _| j.nonce = "autre".into(), ECHEC),
        (
            "aud d'une autre appli",
            |j, _| j.aud = vec!["autre-appli".into()],
            ECHEC,
        ),
        (
            "audience multiple",
            |j, _| j.aud = vec![CLIENT_ID.into(), "autre-appli".into()],
            ECHEC,
        ),
        (
            "iss d'un autre locataire",
            |j, base| j.iss = format!("{base}/{TID_B}/v2.0"),
            ECHEC,
        ),
        (
            "tid de l'école B, iss de A",
            |j, _| j.extra.tid = Some(TID_B.into()),
            ECHEC,
        ),
        (
            "tid inconnu",
            |j, base| {
                j.extra.tid = Some(TID_INCONNU.into());
                j.iss = format!("{base}/{TID_INCONNU}/v2.0");
            },
            REFUS,
        ),
        ("tid absent", |j, _| j.extra.tid = None, REFUS),
        (
            "tid qui n'est pas un GUID",
            |j, _| j.extra.tid = Some("organizations".into()),
            REFUS,
        ),
        ("expiré", |j, _| j.exp = -600, ECHEC),
        ("clé inconnue", |j, _| j.cle = CLE_B, ECHEC),
        ("mauvaise signature", |j, _| j.cle = CLE_A_FAUSSE, ECHEC),
        ("invité acct=1", |j, _| j.extra.acct = Some(1), REFUS),
        ("acct absent", |j, _| j.extra.acct = None, REFUS),
        (
            "idp ≠ iss",
            |j, _| j.extra.idp = Some("https://sts.windows.net/autre/".into()),
            REFUS,
        ),
        (
            "#EXT#",
            |j, _| j.preferred_username = Some("x_gmail.com#EXT#@ecole-a.test".into()),
            REFUS,
        ),
        (
            "domaine suffixe",
            |j, _| j.preferred_username = Some("x@ecole-a.test.pirate.com".into()),
            REFUS,
        ),
        (
            "autre domaine",
            |j, _| j.preferred_username = Some("x@ecole-b.test".into()),
            REFUS,
        ),
        (
            "email et preferred_username en désaccord",
            |j, _| j.email = Some("x@pirate.test".into()),
            REFUS,
        ),
        (
            "aucune adresse",
            |j, _| {
                j.preferred_username = None;
                j.email = None;
            },
            REFUS,
        ),
        ("oid absent", |j, _| j.extra.oid = None, REFUS),
    ];
    let avant = comptes(&p.app).await;
    for (nom, piege, attendu) in cas {
        let mut navigateur = p.app.client();
        let depart = partir(&mut navigateur).await;
        let mut jeton = membre_a(&p, &depart, "oid-piege", "x@ecole-a.test");
        piege(&mut jeton, &base);
        let retour = revenir(&p, &mut navigateur, &depart, &jeton).await;
        assert_eq!(retour.location(), attendu, "{nom}");
        assert_eq!(
            navigateur.get("/auth/microsoft/creer").await.status,
            StatusCode::NOT_FOUND,
            "{nom}"
        );
    }
    assert_eq!(comptes(&p.app).await, avant);
}

/// Le bouton unique : l'école vient du `tid` du jeton, que la crate vérifie
/// ensuite avec les métadonnées de ce locataire.
#[tokio::test]
async fn bouton_unique_l_ecole_vient_du_jeton() {
    let p = pilote().await;
    // Un membre de B, par le même bouton : compte créé dans B.
    let mut navigateur = p.app.client();
    let depart = partir(&mut navigateur).await;
    let jeton = Jeton::membre(
        &p.faux.base,
        TID_B,
        &depart.nonce,
        "oid-b",
        "eleve@ecole-b.test",
    );
    let retour = revenir(&p, &mut navigateur, &depart, &jeton).await;
    assert_eq!(
        retour.location(),
        "/auth/microsoft/creer",
        "{}",
        retour.body
    );
    assert!(
        navigateur
            .get("/auth/microsoft/creer")
            .await
            .body
            .contains("École B")
    );
    assert_eq!(creer(&mut navigateur, true).await.location(), "/");
    assert_eq!(
        lien_de(&p.app, "eleve@ecole-b.test").await,
        (Some(TID_B.into()), Some("oid-b".into()))
    );

    // Le nonce d'un départ précédent (rejoué) : refusé par la crate.
    let mut navigateur = p.app.client();
    let ancien = partir(&mut navigateur).await;
    let depart = partir(&mut navigateur).await;
    let jeton = membre_a(&p, &ancien, "oid-rejeu", "rejeu@ecole-a.test");
    let retour = revenir(&p, &mut navigateur, &depart, &jeton).await;
    assert_eq!(retour.location(), ECHEC);

    // Un locataire qui n'est celui d'aucune école : refusé, sans même lire
    // ses métadonnées.
    let mut navigateur = p.app.client();
    let depart = partir(&mut navigateur).await;
    let jeton = Jeton::membre(
        &p.faux.base,
        TID_INCONNU,
        &depart.nonce,
        "oid-x",
        "x@ecole-a.test",
    );
    assert_eq!(
        revenir(&p, &mut navigateur, &depart, &jeton)
            .await
            .location(),
        REFUS
    );
    assert!(
        !p.faux
            .appels()
            .iter()
            .any(|a| a.starts_with(&format!("/{TID_INCONNU}/"))),
        "{:?}",
        p.faux.appels()
    );

    // Le locataire des comptes personnels, même posé à la main en base sur
    // une école : refusé, sans lire ses métadonnées.
    let db = &p.app.state.db;
    let perso = organisations::TID_COMPTES_PERSONNELS;
    let d = organisations::creer(
        db,
        "École D",
        "ecole-d.test",
        "direction@ecole-d.test",
        &Refusees::default(),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE organisations SET entra_tid = ? WHERE id = ?")
        .bind(perso)
        .bind(d)
        .execute(db)
        .await
        .unwrap();
    let mut navigateur = p.app.client();
    let depart = partir(&mut navigateur).await;
    let jeton = Jeton::membre(
        &p.faux.base,
        perso,
        &depart.nonce,
        "oid-perso",
        "x@ecole-d.test",
    );
    assert_eq!(
        revenir(&p, &mut navigateur, &depart, &jeton)
            .await
            .location(),
        REFUS
    );
    assert!(
        !p.faux
            .appels()
            .iter()
            .any(|a| a.starts_with(&format!("/{perso}/")))
    );

    // Deux écoles ouvertes sur un même locataire : le bouton ne choisit pas.
    let c = organisations::creer(
        db,
        "École C",
        "ecole-c.test",
        "direction@ecole-c.test",
        &Refusees::default(),
    )
    .await
    .unwrap();
    organisations::microsoft(db, c, TID_A).await.unwrap();
    let mut navigateur = p.app.client();
    let depart = partir(&mut navigateur).await;
    let jeton = membre_a(&p, &depart, "oid-c", "x@ecole-a.test");
    assert_eq!(
        revenir(&p, &mut navigateur, &depart, &jeton)
            .await
            .location(),
        REFUS
    );
    sans_croisement(&p.app).await;
}

/// Le bouton n'apparaît que si au moins une école ouverte a un locataire.
#[tokio::test]
async fn bouton_seulement_avec_une_ecole_liee() {
    let faux = FauxEntra::demarrer().await;
    let app = TestApp::pilote_microsoft(&faux.base).await;
    let db = &app.state.db;
    let a = organisations::creer(db, "École A", "ecole-a.test", ADMIN_A, &Refusees::default())
        .await
        .unwrap();
    async fn bouton(app: &TestApp) -> bool {
        let page = app.client().get("/login").await;
        page.body.contains("/auth/microsoft")
    }
    assert!(!bouton(&app).await, "aucune école liée");
    organisations::microsoft(db, a, TID_A).await.unwrap();
    assert!(bouton(&app).await);
    sqlx::query("UPDATE organisations SET closed_at = 1 WHERE id = ?")
        .bind(a)
        .execute(db)
        .await
        .unwrap();
    assert!(!bouton(&app).await, "école fermée");
}

fn png(cote: u32) -> Vec<u8> {
    let mut out = Vec::new();
    image::RgbImage::from_pixel(cote, cote, image::Rgb([20, 120, 200]))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

async fn profil(app: &TestApp, email: &str) -> (String, String, Option<Vec<u8>>) {
    sqlx::query_as("SELECT first_name, last_name, avatar FROM users WHERE email = ?")
        .bind(email)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Prénom, nom (jeton) et photo (Graph) pré-remplissent le profil à la
/// création ; une photo absente (404), illisible ou trop grosse n'empêche
/// jamais la création.
#[tokio::test]
async fn profil_pre_rempli_a_la_creation() {
    let p = pilote().await;
    let cas: [(&str, Option<Vec<u8>>, bool); 4] = [
        ("photo@ecole-a.test", Some(png(64)), true),
        ("sans-photo@ecole-a.test", None, false),
        (
            "pas-image@ecole-a.test",
            Some(b"<html>pas une image".to_vec()),
            false,
        ),
        (
            "trop-grosse@ecole-a.test",
            Some(vec![0; 2 * 1024 * 1024 + 1]),
            false,
        ),
    ];
    for (adresse, photo, attendue) in cas {
        p.faux.photo(photo);
        let mut navigateur = p.app.client();
        let depart = partir(&mut navigateur).await;
        let mut jeton = membre_a(&p, &depart, &format!("oid-{adresse}"), adresse);
        jeton.prenom = Some("Léa".into());
        jeton.nom = Some("Martin".into());
        let retour = revenir(&p, &mut navigateur, &depart, &jeton).await;
        assert_eq!(retour.location(), "/auth/microsoft/creer", "{adresse}");
        assert_eq!(
            creer(&mut navigateur, true).await.location(),
            "/",
            "{adresse}"
        );
        let (prenom, nom, avatar) = profil(&p.app, adresse).await;
        assert_eq!(
            (prenom.as_str(), nom.as_str()),
            ("Léa", "Martin"),
            "{adresse}"
        );
        assert_eq!(avatar.is_some(), attendue, "{adresse}");
        if let Some(jpeg) = avatar {
            let image = image::load_from_memory(&jpeg).unwrap();
            assert_eq!((image.width(), image.height()), (256, 256));
        }
    }
}

/// À une connexion : le profil encore vide est pré-rempli, une seule fois ;
/// ce que la personne retire ensuite ne revient pas, et rien n'est cherché.
#[tokio::test]
async fn profil_pre_rempli_a_la_connexion_sans_rien_ecraser() {
    let p = pilote().await;
    let adresse = "lea@ecole-a.test";
    inscrire(&p, "oid-lea", adresse).await;
    assert_eq!(
        profil(&p.app, adresse).await,
        (String::new(), String::new(), None)
    );
    // La création a marqué la tentative ; un compte d'avant 0058 (ou créé par
    // mot de passe puis lié) ne l'est pas : on le simule.
    let marque = || {
        sqlx::query_scalar::<_, Option<i64>>("SELECT profil_externe_le FROM users WHERE email = ?")
            .bind(adresse)
            .fetch_one(&p.app.state.db)
    };
    assert!(marque().await.unwrap().is_some());
    sqlx::query("UPDATE users SET profil_externe_le = NULL WHERE email = ?")
        .bind(adresse)
        .execute(&p.app.state.db)
        .await
        .unwrap();

    let connexion = |prenom: &'static str| {
        let p = &p;
        async move {
            let mut navigateur = p.app.client();
            let depart = partir(&mut navigateur).await;
            let mut jeton = membre_a(p, &depart, "oid-lea", adresse);
            jeton.prenom = Some(prenom.into());
            let retour = revenir(p, &mut navigateur, &depart, &jeton).await;
            assert_eq!(retour.location(), "/");
        }
    };
    p.faux.photo(Some(png(32)));
    connexion("Léa").await;
    let (prenom, _, avatar) = profil(&p.app, adresse).await;
    assert_eq!(prenom, "Léa");
    assert!(avatar.is_some());

    // Tout retiré par la personne : prénom, nom, photo.
    sqlx::query("UPDATE users SET first_name = '', last_name = '', avatar = NULL WHERE email = ?")
        .bind(adresse)
        .execute(&p.app.state.db)
        .await
        .unwrap();
    let avant = p.faux.appels().len();
    connexion("Autre").await;
    assert_eq!(
        profil(&p.app, adresse).await,
        (String::new(), String::new(), None)
    );
    assert!(
        !p.faux.appels()[avant..]
            .iter()
            .any(|a| a.starts_with("/graph/")),
        "Graph n'est plus appelé après la première tentative"
    );
}

#[tokio::test]
async fn state_flux_et_code_verifier() {
    let p = pilote().await;
    let echec = |r: &TestResponse| assert_eq!(r.location(), ECHEC, "{}", r.body);

    // state faux : le flux est consommé quand même.
    let mut navigateur = p.app.client();
    let depart = partir(&mut navigateur).await;
    let jeton = membre_a(&p, &depart, "o", "x@ecole-a.test");
    p.faux.emettre("c1", &jeton, &depart.challenge, RETOUR);
    echec(
        &navigateur
            .get("/auth/microsoft/callback?code=c1&state=faux")
            .await,
    );
    echec(
        &navigateur
            .get(&format!(
                "/auth/microsoft/callback?code=c1&state={}",
                depart.state
            ))
            .await,
    );
    // state absent.
    partir(&mut navigateur).await;
    echec(&navigateur.get("/auth/microsoft/callback?code=c1").await);

    // Rejeu : le second retour ne trouve plus de flux.
    let mut navigateur = p.app.client();
    let depart = partir(&mut navigateur).await;
    let jeton = membre_a(&p, &depart, "o", "x@ecole-a.test");
    let premier = revenir(&p, &mut navigateur, &depart, &jeton).await;
    assert_eq!(premier.location(), "/auth/microsoft/creer");
    echec(&revenir(&p, &mut navigateur, &depart, &jeton).await);

    // code_verifier faux : le challenge enregistré n'est pas celui du départ.
    let mut navigateur = p.app.client();
    let depart = partir(&mut navigateur).await;
    let jeton = membre_a(&p, &depart, "o", "x@ecole-a.test");
    p.faux
        .emettre("c2", &jeton, "challenge-d-un-autre-depart", RETOUR);
    echec(
        &navigateur
            .get(&format!(
                "/auth/microsoft/callback?code=c2&state={}",
                depart.state
            ))
            .await,
    );

    // Un retour sans départ, dans un navigateur neuf.
    echec(
        &p.app
            .client()
            .get("/auth/microsoft/callback?code=c3&state=x")
            .await,
    );
}

#[tokio::test]
async fn rotation_des_cles_apres_relecture() {
    let p = pilote().await;
    inscrire(&p, "oid-rot", "rot@ecole-a.test").await;
    let lues = p.faux.decouvertes();
    assert_eq!(lues, 1, "métadonnées gardées en cache");

    // Microsoft passe à la clé B : une relecture, puis la connexion passe.
    p.faux.publier(&[CLE_A, CLE_B]);
    let mut navigateur = p.app.client();
    let depart = partir(&mut navigateur).await;
    let mut jeton = membre_a(&p, &depart, "oid-rot", "rot@ecole-a.test");
    jeton.cle = CLE_B;
    assert_eq!(
        revenir(&p, &mut navigateur, &depart, &jeton)
            .await
            .location(),
        "/"
    );
    assert_eq!(p.faux.decouvertes(), lues + 1);
}

#[tokio::test]
async fn adresse_d_un_compte_existant_jamais_rattachee() {
    let p = pilote().await;
    // L'administrateur de A existe (console), sans lien Microsoft.
    let mut navigateur = p.app.client();
    let depart = partir(&mut navigateur).await;
    let jeton = membre_a(&p, &depart, "oid-admin", ADMIN_A);
    let retour = revenir(&p, &mut navigateur, &depart, &jeton).await;
    assert_eq!(retour.status, StatusCode::OK);
    assert!(retour.body.contains("Réglages › Compte"), "{}", retour.body);
    assert_eq!(lien_de(&p.app, ADMIN_A).await, (None, None));
    assert_eq!(
        navigateur.get("/").await.status,
        StatusCode::SEE_OTHER,
        "aucune session ouverte"
    );
}

#[tokio::test]
async fn liaison_depuis_les_reglages() {
    let p = pilote().await;
    let db = &p.app.state.db;
    dashu::auth::set_password(db, ADMIN_A, PASSWORD.into())
        .await
        .unwrap();
    let mut admin = p.app.logged_in(ADMIN_A).await;
    let page = admin.get("/settings/compte").await;
    assert!(
        page.body.contains("href=\"/microsoft/lier\""),
        "{}",
        page.body
    );

    // Adresse différente de celle du compte : refusé, rien n'est lié.
    let depart = depart_de(&admin.post("/settings/microsoft/lier", &[]).await);
    assert_eq!(depart.url.path(), AUTORISER);
    assert_eq!(depart.param("login_hint"), None);
    let jeton = membre_a(&p, &depart, "oid-admin", "autre@ecole-a.test");
    assert_eq!(
        revenir(&p, &mut admin, &depart, &jeton).await.location(),
        "/settings/compte"
    );
    assert_eq!(lien_de(&p.app, ADMIN_A).await, (None, None));

    // Un oid déjà lié à un autre compte : refusé.
    inscrire(&p, "oid-pris", "eleve@ecole-a.test").await;
    let depart = depart_de(&admin.post("/settings/microsoft/lier", &[]).await);
    let jeton = membre_a(&p, &depart, "oid-pris", ADMIN_A);
    revenir(&p, &mut admin, &depart, &jeton).await;
    assert_eq!(lien_de(&p.app, ADMIN_A).await, (None, None));

    // La bonne identité : lié.
    let depart = depart_de(&admin.post("/settings/microsoft/lier", &[]).await);
    let jeton = membre_a(&p, &depart, "oid-admin", ADMIN_A);
    assert_eq!(
        revenir(&p, &mut admin, &depart, &jeton).await.location(),
        "/settings/compte"
    );
    assert_eq!(
        lien_de(&p.app, ADMIN_A).await,
        (Some(TID_A.into()), Some("oid-admin".into()))
    );
    // Ensuite, par Microsoft, dans un autre navigateur.
    let mut autre = p.app.client();
    let depart = partir(&mut autre).await;
    let jeton = membre_a(&p, &depart, "oid-admin", ADMIN_A);
    assert_eq!(
        revenir(&p, &mut autre, &depart, &jeton).await.location(),
        "/"
    );

    // Un compte sans organisation n'a ni carte ni liaison.
    let mut alice = p.app.logged_in(crate::common::ALICE).await;
    let page = alice.get("/settings/compte").await;
    assert!(!page.body.contains("/microsoft/lier"));
    assert_eq!(
        alice.post("/settings/microsoft/lier", &[]).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn deux_creations_simultanees_une_seule_place() {
    let p = pilote().await;
    let db = &p.app.state.db;
    // L'école A a son administrateur : une seule place de plus.
    organisations::plafond(db, p.a, 2).await.unwrap();
    let mut un = p.app.client();
    let mut deux = p.app.client();
    for (navigateur, oid, adresse) in [
        (&mut un, "o1", "un@ecole-a.test"),
        (&mut deux, "o2", "deux@ecole-a.test"),
    ] {
        let depart = partir(navigateur).await;
        let jeton = membre_a(&p, &depart, oid, adresse);
        let retour = revenir(&p, navigateur, &depart, &jeton).await;
        assert_eq!(retour.location(), "/auth/microsoft/creer");
    }
    let (r1, r2) = tokio::join!(creer(&mut un, true), creer(&mut deux, true));
    let passes = [&r1, &r2].iter().filter(|r| r.location() == "/").count();
    assert_eq!(passes, 1, "{} / {}", r1.body, r2.body);
    assert!(r1.body.contains("Essai complet") || r2.body.contains("Essai complet"));
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE organisation_id = ?")
        .bind(p.a)
        .fetch_one(db)
        .await
        .unwrap();
    assert_eq!(n, 2);
}

#[tokio::test]
async fn ecole_fermee_ou_domaine_retire_avant_la_creation() {
    let p = pilote().await;
    let db = &p.app.state.db;
    let mut retire = p.app.client();
    let mut ferme = p.app.client();
    for (navigateur, oid, adresse) in [
        (&mut retire, "o-dom", "dom@ecole-a.test"),
        (&mut ferme, "o-ferme", "ferme@ecole-a.test"),
    ] {
        let depart = partir(navigateur).await;
        let jeton = membre_a(&p, &depart, oid, adresse);
        let retour = revenir(&p, navigateur, &depart, &jeton).await;
        assert_eq!(retour.location(), "/auth/microsoft/creer");
    }
    let avant = comptes(&p.app).await;

    sqlx::query("DELETE FROM organisation_domaines WHERE organisation_id = ?")
        .bind(p.a)
        .execute(db)
        .await
        .unwrap();
    assert_eq!(creer(&mut retire, true).await.status, StatusCode::NOT_FOUND);

    sqlx::query("UPDATE organisations SET closed_at = 1 WHERE id = ?")
        .bind(p.a)
        .execute(db)
        .await
        .unwrap();
    assert_eq!(creer(&mut ferme, true).await.status, StatusCode::NOT_FOUND);
    assert_eq!(comptes(&p.app).await, avant);
}

#[tokio::test]
async fn declencheurs_et_console() {
    let p = pilote().await;
    let db = &p.app.state.db;
    inscrire(&p, "oid-1", "eleve@ecole-a.test").await;
    let refus = |r: Result<sqlx::sqlite::SqliteQueryResult, sqlx::Error>, motif: &str| {
        let e = r.expect_err("refusé par la base").to_string();
        assert!(e.contains(motif), "{e}");
    };

    // INSERT : tid d'une autre école, oid sans organisation, tid sans oid.
    for (org, tid, oid) in [
        (Some(p.a), Some(TID_B), Some("x")),
        (None, Some(TID_A), Some("y")),
        (Some(p.a), Some(TID_A), None),
    ] {
        refus(
            sqlx::query(
                "INSERT INTO users (email, created_at, organisation_id, entra_tid, entra_oid)
                 VALUES ('t@ecole-a.test', 0, ?, ?, ?)",
            )
            .bind(org)
            .bind(tid)
            .bind(oid)
            .execute(db)
            .await,
            "locataire Microsoft différent",
        );
    }
    // UPDATE : changer de tid, ou d'organisation en gardant le tid.
    refus(
        sqlx::query("UPDATE users SET entra_tid = ? WHERE email = 'eleve@ecole-a.test'")
            .bind(TID_B)
            .execute(db)
            .await,
        "locataire Microsoft différent",
    );
    refus(
        sqlx::query("UPDATE users SET organisation_id = ? WHERE email = 'eleve@ecole-a.test'")
            .bind(p.b)
            .execute(db)
            .await,
        "locataire Microsoft différent",
    );
    // Le couple (tid, oid) est unique.
    let e = sqlx::query(
        "INSERT INTO users (email, created_at, organisation_id, entra_tid, entra_oid)
         VALUES ('t@ecole-a.test', 0, ?, ?, 'oid-1')",
    )
    .bind(p.a)
    .bind(TID_A)
    .execute(db)
    .await
    .unwrap_err();
    assert!(
        matches!(&e, sqlx::Error::Database(d) if d.is_unique_violation()),
        "{e}"
    );
    // Le locataire d'une école qui a des comptes liés ne change plus.
    refus(
        sqlx::query("UPDATE organisations SET entra_tid = ? WHERE id = ?")
            .bind(TID_B)
            .bind(p.a)
            .execute(db)
            .await,
        "comptes Microsoft liés",
    );
    let e = organisations::microsoft(db, p.a, TID_B).await.unwrap_err();
    assert!(e.to_string().contains("déjà liés"), "{e}");

    // Console : identifiants refusés.
    for faux in [
        "common",
        "organizations",
        organisations::TID_COMPTES_PERSONNELS,
        "x",
    ] {
        assert!(
            organisations::microsoft(db, p.b, faux).await.is_err(),
            "{faux}"
        );
    }
    let c = organisations::creer(
        db,
        "École C",
        "ecole-c.test",
        "direction@ecole-c.test",
        &Refusees::default(),
    )
    .await
    .unwrap();
    assert!(organisations::microsoft_seul(db, c, true).await.is_err());
    // Un domaine désigne une seule école.
    let e = organisations::creer(
        db,
        "Doublon",
        "ecole-a.test",
        "x@ecole-a.test",
        &Refusees::default(),
    )
    .await
    .unwrap_err();
    assert!(e.to_string().contains("déjà celui"), "{e}");
    // L'adresse adminconsent : locataire de l'école, retour dérivé de BASE_URL.
    let url = organisations::consentement(db, p.a, CLIENT_ID, "https://app.survol.dev")
        .await
        .unwrap();
    assert!(
        url.starts_with(&format!(
            "https://login.microsoftonline.com/{TID_A}/v2.0/adminconsent?client_id={CLIENT_ID}"
        )),
        "{url}"
    );
    assert!(
        url.contains("redirect_uri=https%3A%2F%2Fapp.survol.dev%2Fauth%2Fmicrosoft%2Fconsentement"),
        "{url}"
    );
    assert!(
        organisations::consentement(db, c, CLIENT_ID, "x")
            .await
            .is_err()
    );
    sans_croisement(&p.app).await;
}

#[tokio::test]
async fn microsoft_seul() {
    let p = pilote().await;
    let db = &p.app.state.db;
    // Un compte lié (créé par Microsoft) qui a aussi un mot de passe ; un
    // compte non lié (l'administrateur, mot de passe seulement).
    inscrire(&p, "oid-lie", "lie@ecole-a.test").await;
    dashu::auth::set_password(db, "lie@ecole-a.test", PASSWORD.into())
        .await
        .unwrap();
    dashu::auth::set_password(db, ADMIN_A, PASSWORD.into())
        .await
        .unwrap();
    // Une session par mot de passe ouverte avant l'activation.
    let mut ancienne = p.app.logged_in("lie@ecole-a.test").await;
    organisations::microsoft_seul(db, p.a, true).await.unwrap();

    // Le lien de l'école : plus d'inscription par e-mail.
    let mut navigateur = p.app.client();
    let chemin = format!("/rejoindre/{}", p.lien_a);
    let page = navigateur.get(&chemin).await;
    let csrf = csrf_de(&page);
    let r = navigateur
        .post_without_csrf(
            &chemin,
            &[("_csrf", &csrf), ("email", "nouveau@ecole-a.test")],
        )
        .await;
    assert!(
        r.body.contains("utilise la connexion Microsoft"),
        "{}",
        r.body
    );

    // Compte lié : mot de passe refusé après vérification ; un mot de passe
    // faux reçoit l'erreur neutre. L'ancienne session ne vaut plus rien.
    let mut navigateur = p.app.client();
    let r = navigateur.login("lie@ecole-a.test", PASSWORD).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert!(
        r.body.contains("utilise la connexion Microsoft"),
        "{}",
        r.body
    );
    let r = navigateur
        .login("lie@ecole-a.test", "mauvais mot de passe")
        .await;
    assert!(
        r.body.contains("E-mail ou mot de passe incorrect."),
        "{}",
        r.body
    );
    assert_eq!(ancienne.get("/").await.location(), "/login");

    // Compte non lié : la seule page ouverte est la liaison.
    let mut admin = p.app.logged_in(ADMIN_A).await;
    assert_eq!(admin.get("/").await.location(), "/microsoft/lier");
    assert_eq!(
        admin.get("/settings/compte").await.location(),
        "/microsoft/lier"
    );
    let page = admin.get("/microsoft/lier").await;
    assert_eq!(page.status, StatusCode::OK);
    let csrf = csrf_de(&page);
    let depart = depart_de(
        &admin
            .post_without_csrf("/settings/microsoft/lier", &[("_csrf", &csrf)])
            .await,
    );
    let jeton = membre_a(&p, &depart, "oid-admin", ADMIN_A);
    revenir(&p, &mut admin, &depart, &jeton).await;
    assert_eq!(admin.get("/").await.status, StatusCode::OK);

    // Par Microsoft : ouvert.
    let mut navigateur = p.app.client();
    let depart = partir(&mut navigateur).await;
    let jeton = membre_a(&p, &depart, "oid-lie", "lie@ecole-a.test");
    assert_eq!(
        revenir(&p, &mut navigateur, &depart, &jeton)
            .await
            .location(),
        "/"
    );
    assert_eq!(navigateur.get("/").await.status, StatusCode::OK);

    // Secours (panne de Microsoft) : `off` depuis la console.
    organisations::microsoft_seul(db, p.a, false).await.unwrap();
    let mut navigateur = p.app.client();
    let r = navigateur.login("lie@ecole-a.test", PASSWORD).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn erreurs_de_microsoft_et_consentement() {
    let p = pilote().await;
    let mut navigateur = p.app.client();
    partir(&mut navigateur).await;
    let r = navigateur
        .get("/auth/microsoft/callback?error=access_denied&error_description=AADSTS65001")
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains("doit d&#39;abord autoriser"), "{}", r.body);
    let r = navigateur
        .get("/auth/microsoft/callback?error=invalid_request")
        .await;
    assert_eq!(r.location(), ECHEC);
    // Le retour de l'adminconsent ne lit rien de l'adresse.
    let r = p
        .app
        .client()
        .get("/auth/microsoft/consentement?tenant=pirate-tenant&admin_consent=True")
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(!r.body.contains("pirate-tenant"));
}

#[tokio::test]
async fn sans_configuration_rien_ne_change() {
    let app = TestApp::new().await;
    let mut navigateur = app.client();
    let page = navigateur.get("/login").await;
    assert!(!page.body.contains("/auth/microsoft"));
    let csrf = csrf_de(&page);
    let r = navigateur
        .post_without_csrf(
            "/auth/microsoft",
            &[("_csrf", &csrf), ("email", "x@ecole.test")],
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(
        navigateur
            .get("/auth/microsoft/callback?code=x&state=y")
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // L'environnement donne l'application, jamais l'autorité : le vrai
    // Microsoft en production, le faux seulement dans les tests.
    let relance = app
        .restarted(&[
            ("MICROSOFT_CLIENT_ID", "id"),
            ("MICROSOFT_CLIENT_SECRET", "secret-a-masquer"),
            ("MICROSOFT_AUTHORITY", "http://127.0.0.1:1"),
        ])
        .await;
    let ms = relance.state.config.microsoft.as_ref().unwrap();
    assert_eq!(ms.authority, dashu::config::MICROSOFT_AUTORITE);
    assert_eq!(ms.graph, dashu::config::MICROSOFT_GRAPH);
    assert!(!format!("{ms:?}").contains("secret-a-masquer"), "{ms:?}");
    let seule = app.restarted(&[("MICROSOFT_CLIENT_ID", "id")]).await;
    assert!(seule.state.config.microsoft.is_none());
}

// ---------------------------------------------------------------------
// Revue de sécurité (Nicolas Girard, 19 déc. 2026) : tests de preuve.
// ---------------------------------------------------------------------

/// H1 : `sign_in` ne retire pas `par_microsoft`. Un navigateur ouvert par
/// Microsoft (compte M, n'importe quel élève) garde la marque quand il ouvre
/// ensuite une autre session par un lien « mot de passe oublié » (compte V,
/// lié, école « Microsoft seul ») : la session de V passe `Ctx` sans que V
/// soit passé par Microsoft. Contrôle positif : le même lien dans un
/// navigateur neuf est bien refusé par `Ctx`.
#[tokio::test]
async fn revue_par_microsoft_ne_survit_pas_a_une_autre_connexion() {
    use dashu::courrier::jetons::{self, Genre};
    let p = pilote().await;
    let db = &p.app.state.db;
    inscrire(&p, "oid-victime", "victime@ecole-a.test").await;
    organisations::microsoft_seul(db, p.a, true).await.unwrap();
    let victime: i64 =
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'victime@ecole-a.test'")
            .fetch_one(db)
            .await
            .unwrap();
    async fn changer(nav: &mut Client, jeton: &str) -> TestResponse {
        let page = nav.get(&format!("/mot-de-passe/nouveau?t={jeton}")).await;
        assert_eq!(page.status, StatusCode::OK, "{}", page.body);
        let csrf = csrf_de(&page);
        let nouveau = "un mot de passe tout neuf de la revue";
        nav.post_without_csrf(
            "/mot-de-passe/nouveau",
            &[
                ("_csrf", csrf.as_str()),
                ("t", jeton),
                ("password", nouveau),
                ("password2", nouveau),
            ],
        )
        .await
    }

    // Contrôle positif : navigateur neuf, lien de V : Ctx renvoie à /login.
    let jeton = jetons::creer(
        db,
        Genre::Reinit,
        "victime@ecole-a.test",
        Some(victime),
        None,
        dashu::time::now(),
    )
    .await
    .unwrap();
    let mut neuf = p.app.client();
    assert_eq!(changer(&mut neuf, &jeton).await.location(), "/");
    assert_eq!(neuf.get("/").await.location(), "/login", "contrôle positif");

    // L'attaque : le navigateur de M (ouvert par Microsoft), puis le lien de V.
    let mut nav = inscrire(&p, "oid-pirate", "pirate@ecole-a.test").await;
    let jeton = jetons::creer(
        db,
        Genre::Reinit,
        "victime@ecole-a.test",
        Some(victime),
        None,
        dashu::time::now(),
    )
    .await
    .unwrap();
    assert_eq!(changer(&mut nav, &jeton).await.location(), "/");
    let r = nav.get("/settings/compte").await;
    assert_ne!(
        r.status,
        StatusCode::OK,
        "session de V ouverte sans Microsoft sous « Microsoft seul »"
    );
}

/// B1 : 0056 laisse passer un `entra_oid` sans `entra_tid` quand l'école
/// n'a pas de locataire (ou pour un compte sans organisation) : l'index
/// unique (tid, oid) ne joue plus (NULL), deux comptes ont le même oid.
#[tokio::test]
async fn revue_oid_sans_tid_refuse_par_la_base() {
    let p = pilote().await;
    let db = &p.app.state.db;
    let sans_tid = organisations::creer(
        db,
        "École C",
        "ecole-c.test",
        "direction@ecole-c.test",
        &Refusees::default(),
    )
    .await
    .unwrap();
    for (email, org) in [("o1@ecole-c.test", Some(sans_tid)), ("o2@perso.test", None)] {
        let r = sqlx::query(
            "INSERT INTO users (email, created_at, organisation_id, entra_oid)
             VALUES (?, 0, ?, 'oid-orphelin')",
        )
        .bind(email)
        .bind(org)
        .execute(db)
        .await;
        assert!(r.is_err(), "{email} : oid sans tid accepté");
    }
}

/// Décision de l'orchestrateur (revue M2) : sous « Microsoft seul », un
/// compte lié ne reçoit aucun lien « mot de passe oublié » ; la réponse est
/// celle d'une adresse inconnue. Un compte non lié le reçoit toujours.
#[tokio::test]
async fn microsoft_seul_pas_de_mot_de_passe_oublie_pour_un_compte_lie() {
    let smtp = crate::common::smtp::FauxSmtp::demarrer().await;
    let faux = FauxEntra::demarrer().await;
    let app = TestApp::pilote_microsoft_smtp(&faux.base, Some(smtp.config())).await;
    let db = &app.state.db;
    let a = organisations::creer(db, "École A", "ecole-a.test", ADMIN_A, &Refusees::default())
        .await
        .unwrap();
    organisations::microsoft(db, a, TID_A).await.unwrap();
    let lien_a = organisations::lien_creer(db, a, 60, 150).await.unwrap();
    let p = Pilote {
        app,
        faux,
        a,
        b: 0,
        lien_a,
    };
    inscrire(&p, "oid-lie", "lie@ecole-a.test").await;
    organisations::microsoft_seul(&p.app.state.db, p.a, true)
        .await
        .unwrap();

    let demander = |email: &'static str| {
        let app = &p.app;
        async move {
            let mut c = app.client();
            let page = c.get("/mot-de-passe-oublie").await;
            let csrf = csrf_de(&page);
            c.post_without_csrf(
                "/mot-de-passe-oublie",
                &[("_csrf", csrf.as_str()), ("email", email)],
            )
            .await
        }
    };
    let lie = demander("lie@ecole-a.test").await;
    let inconnu = demander("inconnu@ecole-a.test").await;
    assert_eq!((lie.status, &lie.body), (inconnu.status, &inconnu.body));
    // Contrôle : le compte non lié reçoit son lien.
    demander(ADMIN_A).await;
    let recus = crate::rejoindre::attendre(&smtp, 1).await;
    assert_eq!(recus[0].a, [ADMIN_A]);
    crate::rejoindre::pas_plus_de(&smtp, 1).await;
}

/// Revue B5 : la console refuse « Microsoft seul » sans l'application
/// Microsoft (personne ne pourrait plus se connecter) ; `off` reste possible.
#[tokio::test]
async fn microsoft_seul_refuse_sans_configuration() {
    let p = pilote().await;
    let a = p.a.to_string();
    let (ok, _, err) = p
        .app
        .run_binary(&["organisation", "microsoft-seul", &a, "on"]);
    assert!(!ok);
    assert!(err.contains("MICROSOFT_CLIENT_ID"), "{err}");
    let (ok, out, err) = p
        .app
        .run_binary(&["organisation", "microsoft-seul", &a, "off"]);
    assert!(ok, "{err}");
    assert!(out.contains("de nouveau acceptés"), "{out}");
}

#[tokio::test]
async fn le_nom_d_utilisateur_vient_du_prenom_et_du_nom_jamais_de_l_adresse() {
    let p = pilote().await;
    let nom_de = |adresse: &'static str| {
        let db = p.app.state.db.clone();
        async move {
            sqlx::query_scalar::<_, Option<String>>("SELECT username FROM users WHERE email = ?")
                .bind(adresse)
                .fetch_one(&db)
                .await
                .unwrap()
        }
    };
    // Prénom et nom du jeton : `prenom.nom` sans accents, et la page le propose.
    let mut navigateur = p.app.client();
    let depart = partir(&mut navigateur).await;
    let mut jeton = membre_a(&p, &depart, "oid-nom", "xk42@ecole-a.test");
    jeton.prenom = Some("Hélène".into());
    jeton.nom = Some("Müller".into());
    revenir(&p, &mut navigateur, &depart, &jeton).await;
    let page = navigateur.get("/auth/microsoft/creer").await.body;
    assert!(page.contains("value=\"helene.muller\""), "{page}");
    assert!(!page.contains("value=\"xk42\""));
    assert_eq!(creer(&mut navigateur, true).await.location(), "/");
    assert_eq!(
        nom_de("xk42@ecole-a.test").await.as_deref(),
        Some("helene.muller")
    );
    // Sans prénom ni nom : le champ est vide (ni « membre », ni la partie locale
    // de l'adresse). Rien tapé : refusé avec son message, aucun compte créé.
    let mut navigateur = p.app.client();
    let depart = partir(&mut navigateur).await;
    let jeton = membre_a(&p, &depart, "oid-nu", "jean.martin@ecole-a.test");
    revenir(&p, &mut navigateur, &depart, &jeton).await;
    let page = navigateur.get("/auth/microsoft/creer").await.body;
    assert!(page.contains("name=\"username\" value=\"\""), "{page}");
    assert!(page.contains("mia.lune"), "{page}");
    let avant = comptes(&p.app).await;
    let vide = creer_nom(&mut navigateur, true, Some("")).await;
    assert_eq!(vide.status, StatusCode::BAD_REQUEST, "{}", vide.body);
    assert!(
        vide.body
            .contains(&dashu::noms::VIDE.replace('\'', "&#39;"))
    );
    assert_eq!(comptes(&p.app).await, avant);
    assert_eq!(
        creer_nom(&mut navigateur, true, Some("Jean.M"))
            .await
            .location(),
        "/"
    );
    assert_eq!(
        nom_de("jean.martin@ecole-a.test").await.as_deref(),
        Some("jean.m")
    );
}

#[tokio::test]
async fn une_session_coupee_ne_lie_pas_de_compte_microsoft() {
    let p = pilote().await;
    dashu::auth::set_password(&p.app.state.db, ADMIN_A, PASSWORD.into())
        .await
        .unwrap();
    let mut mac = p.app.logged_in(ADMIN_A).await;
    let mut autre = p.app.logged_in(ADMIN_A).await;
    let depart = depart_de(&autre.post("/settings/microsoft/lier", &[]).await);
    sqlx::query("DELETE FROM user_sessions")
        .execute(&p.app.state.db)
        .await
        .unwrap();
    mac.post("/settings/sessions/revoke-others", &[]).await;

    let jeton = membre_a(&p, &depart, "oid-admin", ADMIN_A);
    let retour = revenir(&p, &mut autre, &depart, &jeton).await;
    assert_eq!(retour.location(), "/login?e=microsoft");
    assert_eq!(lien_de(&p.app, ADMIN_A).await, (None, None));
}

/// Le bouton part par une redirection : `form-action` doit nommer Microsoft,
/// sur les pages qui ont le bouton et sur aucune autre.
#[tokio::test]
async fn seules_les_pages_du_bouton_partent_chez_microsoft() {
    let p = pilote().await;
    let db = &p.app.state.db;
    dashu::auth::set_password(db, ADMIN_A, PASSWORD.into())
        .await
        .unwrap();
    let csp = |page: &TestResponse| page.header("content-security-policy").to_string();
    let regle = format!(
        "form-action 'self' {} https://accounts.google.com",
        p.faux.base
    );

    let mut admin = p.app.logged_in(ADMIN_A).await;
    let mut visiteur = p.app.client();
    for page in [
        visiteur.get("/login").await,
        visiteur.get(&format!("/rejoindre/{}", p.lien_a)).await,
        admin.get("/microsoft/lier").await,
    ] {
        assert_eq!(page.status, StatusCode::OK, "{}", page.body);
        assert!(csp(&page).contains(&regle), "{}", csp(&page));
        assert!(csp(&page).contains("script-src 'self';"));
    }
    for page in [
        admin.get("/").await,
        admin.get("/settings/compte").await,
        visiteur.get("/mot-de-passe-oublie").await,
    ] {
        assert!(!csp(&page).contains(&p.faux.base), "{}", csp(&page));
        assert!(csp(&page).contains("form-action 'self' https://accounts.google.com"));
    }
    // Session expirée pendant une navigation d'htmx : la page de connexion est
    // chargée en entier, avec sa propre CSP.
    let page = visiteur.get_boosted("/notes").await;
    assert_eq!(page.header("hx-redirect"), "/login");
}

/// La création reprend ce qui attendait la connexion, comme une connexion.
#[tokio::test]
async fn la_creation_reprend_la_page_demandee() {
    use crate::oauth;
    let p = pilote().await;
    let creer_depuis = async |attente: &str, oid: &str, adresse: &str| {
        let mut navigateur = p.app.client();
        assert_eq!(navigateur.get(attente).await.location(), "/login");
        let depart = partir(&mut navigateur).await;
        let jeton = membre_a(&p, &depart, oid, adresse);
        revenir(&p, &mut navigateur, &depart, &jeton).await;
        creer(&mut navigateur, true).await.location().to_string()
    };
    assert_eq!(
        creer_depuis("/e/ecole/notes", "oid-1", "un@ecole-a.test").await,
        "/e/ecole/notes"
    );
    let client = oauth::register(&p.app, oauth::CLAUDE_CALLBACK).await;
    let url = oauth::authorize_url(&client, oauth::CLAUDE_CALLBACK, oauth::CHALLENGE);
    assert_eq!(
        creer_depuis(&url, "oid-2", "deux@ecole-a.test").await,
        "/oauth/authorize"
    );
}

#[tokio::test]
async fn une_adresse_suspendue_puis_supprimee_n_ouvre_pas_de_compte() {
    let mut p = pilote().await;
    p.app = p.app.avec_signalement();
    let eleve = "eleve@ecole-a.test";
    // Une page « Créer ton compte » ouverte avant la suspension.
    let mut avant = p.app.client();
    let depart = partir(&mut avant).await;
    let jeton = membre_a(&p, &depart, "oid-1", eleve);
    let retour = revenir(&p, &mut avant, &depart, &jeton).await;
    assert_eq!(retour.location(), "/auth/microsoft/creer");
    crate::empreintes::suspendu_puis_parti(&p.app, eleve, Some(p.a)).await;
    let comptes_avant = comptes(&p.app).await;
    let reponse = creer(&mut avant, true).await;
    assert!(
        reponse
            .body
            .contains("Cette adresse ne peut pas ouvrir de compte pour le moment"),
        "{}",
        reponse.body
    );
    // Un nouveau départ : refusé dès le retour de Microsoft.
    let mut navigateur = p.app.client();
    let depart = partir(&mut navigateur).await;
    let jeton = membre_a(&p, &depart, "oid-2", eleve);
    let retour = revenir(&p, &mut navigateur, &depart, &jeton).await;
    assert!(
        retour
            .body
            .contains("Cette adresse ne peut pas ouvrir de compte pour le moment"),
        "{}",
        retour.body
    );
    assert_eq!(comptes(&p.app).await, comptes_avant);
    inscrire(&p, "oid-3", "autre@ecole-a.test").await;
}

/// Relecture de Yasmine, E1 : une classe entière crée ses comptes en même temps
/// alors qu'une empreinte est gardée ; aucune création n'échoue.
#[tokio::test]
async fn une_classe_s_inscrit_en_meme_temps_malgre_une_empreinte() {
    let p = pilote().await;
    sqlx::query("INSERT INTO empreintes_suspension VALUES ('autre', 9999999999, NULL)")
        .execute(&p.app.state.db)
        .await
        .unwrap();
    let mut navigateurs = Vec::new();
    for n in 0..12 {
        let mut navigateur = p.app.client();
        let depart = partir(&mut navigateur).await;
        let adresse = format!("classe{n}@ecole-a.test");
        let jeton = membre_a(&p, &depart, &format!("oid-classe-{n}"), &adresse);
        revenir(&p, &mut navigateur, &depart, &jeton).await;
        navigateurs.push(navigateur);
    }
    let avant = comptes(&p.app).await;
    let mut classe = tokio::task::JoinSet::new();
    for (n, mut navigateur) in navigateurs.into_iter().enumerate() {
        // Un nom à chacun : sans lui, tous proposent « membre » et un seul l'obtient.
        classe.spawn(async move {
            let page = navigateur.get("/auth/microsoft/creer").await;
            let csrf = csrf_de(&page);
            let nom = format!("classe-{n}");
            navigateur
                .post_without_csrf(
                    "/auth/microsoft/creer",
                    &[
                        ("_csrf", csrf.as_str()),
                        ("username", nom.as_str()),
                        ("adulte", "on"),
                        ("cgu", "on"),
                    ],
                )
                .await
        });
    }
    for cree in classe.join_all().await {
        assert_eq!(cree.location(), "/", "{}: {}", cree.status, cree.body);
    }
    assert_eq!(comptes(&p.app).await, avant + 12);
}
