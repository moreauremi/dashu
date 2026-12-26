//! Faux Microsoft Entra ID (tests/integration/microsoft.rs) : un axum local
//! qui sert, pour chaque locataire, la découverte OpenID Connect, les clés et
//! l'échange du code. Il vérifie le code (à usage unique), le `code_verifier`
//! contre le challenge, le client, le secret et l'adresse de retour, puis
//! rend le jeton d'identité que le test a préparé et signé. Les clés RSA sont
//! tirées au lancement (aucune clé commitée). Aucun appel au vrai Microsoft.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use chrono::{Duration, Utc};
use openidconnect::core::{
    CoreGenderClaim, CoreJsonWebKeySet, CoreJweContentEncryptionAlgorithm, CoreJwsSigningAlgorithm,
    CoreRsaPrivateSigningKey,
};
use openidconnect::{
    AdditionalClaims, Audience, EndUserEmail, EndUserFamilyName, EndUserGivenName, EndUserUsername,
    IdToken, IdTokenClaims, IssuerUrl, JsonWebKeyId, Nonce, PrivateSigningKey, StandardClaims,
    SubjectIdentifier,
};
use rsa::pkcs1::EncodeRsaPrivateKey;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

pub const CLIENT_ID: &str = "client-survol-test";
pub const CLIENT_SECRET: &str = "secret-survol-test";
pub const TID_A: &str = "aaaaaaaa-0000-4000-8000-00000000000a";
pub const TID_B: &str = "bbbbbbbb-0000-4000-8000-00000000000b";

/// Les clés de signature : 0 (`kid` a), 1 (`kid` b), et 2 : la clé 1 qui se
/// présente sous le `kid` de la clé 0 (mauvaise signature d'une clé connue).
pub const CLE_A: usize = 0;
pub const CLE_B: usize = 1;
pub const CLE_A_FAUSSE: usize = 2;

static CLES: LazyLock<Vec<CoreRsaPrivateSigningKey>> = LazyLock::new(|| {
    let pem = || {
        rsa::RsaPrivateKey::new(&mut rsa::rand_core::OsRng, 2048)
            .expect("clé RSA")
            .to_pkcs1_pem(rsa::pkcs1::LineEnding::LF)
            .expect("PEM")
            .to_string()
    };
    let (a, b) = (pem(), pem());
    let cle = |pem: &str, kid: &str| {
        CoreRsaPrivateSigningKey::from_pem(pem, Some(JsonWebKeyId::new(kid.into())))
            .expect("clé de signature")
    };
    vec![cle(&a, "a"), cle(&b, "b"), cle(&b, "a")]
});

type FauxIdToken =
    IdToken<Extra, CoreGenderClaim, CoreJweContentEncryptionAlgorithm, CoreJwsSigningAlgorithm>;

/// Les claims d'Entra, tels que le test veut les envoyer (absents compris).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Extra {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acct: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idp: Option<String>,
}
impl AdditionalClaims for Extra {}

/// Un jeton d'identité à signer.
#[derive(Debug, Clone)]
pub struct Jeton {
    pub iss: String,
    pub aud: Vec<String>,
    /// Secondes avant l'expiration (négatif : déjà expiré).
    pub exp: i64,
    pub nonce: String,
    pub preferred_username: Option<String>,
    pub email: Option<String>,
    /// `given_name`, `family_name` (claims facultatifs d'Entra).
    pub prenom: Option<String>,
    pub nom: Option<String>,
    /// `auth_time`, en secondes Unix (absent par défaut).
    pub auth_time: Option<i64>,
    pub extra: Extra,
    pub cle: usize,
}

impl Jeton {
    /// Un membre du locataire `tid`, tel que Microsoft le rendrait.
    pub fn membre(base: &str, tid: &str, nonce: &str, oid: &str, adresse: &str) -> Self {
        Self {
            iss: format!("{base}/{tid}/v2.0"),
            aud: vec![CLIENT_ID.into()],
            exp: 600,
            nonce: nonce.into(),
            preferred_username: Some(adresse.into()),
            email: None,
            prenom: None,
            nom: None,
            auth_time: None,
            extra: Extra {
                tid: Some(tid.into()),
                oid: Some(oid.into()),
                acct: Some(0),
                idp: None,
            },
            cle: CLE_A,
        }
    }

    pub fn signer(&self) -> String {
        let standard = StandardClaims::new(SubjectIdentifier::new("sub-par-appli".into()))
            .set_preferred_username(self.preferred_username.clone().map(EndUserUsername::new))
            .set_email(self.email.clone().map(EndUserEmail::new))
            .set_email_verified(self.email.is_some().then_some(true))
            .set_given_name(self.prenom.clone().map(|p| EndUserGivenName::new(p).into()))
            .set_family_name(self.nom.clone().map(|n| EndUserFamilyName::new(n).into()));
        let claims = IdTokenClaims::<Extra, CoreGenderClaim>::new(
            IssuerUrl::new(self.iss.clone()).unwrap(),
            self.aud.iter().cloned().map(Audience::new).collect(),
            Utc::now() + Duration::seconds(self.exp),
            Utc::now() - Duration::seconds(5),
            standard,
            self.extra.clone(),
        )
        .set_nonce(Some(Nonce::new(self.nonce.clone())))
        .set_auth_time(
            self.auth_time
                .and_then(|le| chrono::DateTime::from_timestamp(le, 0)),
        );
        FauxIdToken::new(
            claims,
            &CLES[self.cle],
            CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256,
            None,
            None,
        )
        .expect("signature du jeton")
        .to_string()
    }
}

struct Emission {
    id_token: String,
    challenge: String,
    redirect_uri: String,
}

#[derive(Default)]
struct Etat {
    codes: HashMap<String, Emission>,
    /// Clés publiées (indices de `CLES`).
    publiees: Vec<usize>,
    /// Chemins demandés, dans l'ordre.
    appels: Vec<String>,
    /// Ce que Graph rend pour `/me/photo/$value` : `None` = 404 (pas de photo).
    photo: Option<Vec<u8>>,
}

#[derive(Clone)]
pub struct FauxEntra {
    pub base: String,
    etat: Arc<Mutex<Etat>>,
}

impl FauxEntra {
    /// Démarre le faux émetteur, avec la clé A publiée.
    pub async fn demarrer() -> Self {
        LazyLock::force(&CLES);
        let etat = Arc::new(Mutex::new(Etat {
            publiees: vec![CLE_A],
            ..Etat::default()
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let faux = Self { base, etat };
        let app = Router::new()
            .route(
                "/{tid}/v2.0/.well-known/openid-configuration",
                get(decouverte),
            )
            .route("/{tid}/discovery/v2.0/keys", get(cles))
            .route("/{tid}/oauth2/v2.0/token", post(jeton))
            .route("/graph/v1.0/me/photo/$value", get(photo))
            .with_state(faux.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        faux
    }

    /// Prépare le code que Microsoft aurait rendu au navigateur.
    pub fn emettre(&self, code: &str, jeton: &Jeton, challenge: &str, redirect_uri: &str) {
        self.etat.lock().unwrap().codes.insert(
            code.into(),
            Emission {
                id_token: jeton.signer(),
                challenge: challenge.into(),
                redirect_uri: redirect_uri.into(),
            },
        );
    }

    /// La photo que Graph rendra (`None` : 404).
    pub fn photo(&self, octets: Option<Vec<u8>>) {
        self.etat.lock().unwrap().photo = octets;
    }

    pub fn publier(&self, cles: &[usize]) {
        self.etat.lock().unwrap().publiees = cles.to_vec();
    }

    /// Nombre de lectures de la découverte.
    pub fn decouvertes(&self) -> usize {
        self.etat
            .lock()
            .unwrap()
            .appels
            .iter()
            .filter(|a| a.ends_with("openid-configuration"))
            .count()
    }

    pub fn appels(&self) -> Vec<String> {
        self.etat.lock().unwrap().appels.clone()
    }
}

async fn decouverte(
    State(faux): State<FauxEntra>,
    Path(tid): Path<String>,
) -> Json<serde_json::Value> {
    faux.etat
        .lock()
        .unwrap()
        .appels
        .push(format!("/{tid}/v2.0/.well-known/openid-configuration"));
    let b = &faux.base;
    Json(json!({
        "issuer": format!("{b}/{tid}/v2.0"),
        "authorization_endpoint": format!("{b}/{tid}/oauth2/v2.0/authorize"),
        "token_endpoint": format!("{b}/{tid}/oauth2/v2.0/token"),
        "jwks_uri": format!("{b}/{tid}/discovery/v2.0/keys"),
        "response_types_supported": ["code", "id_token", "code id_token"],
        "subject_types_supported": ["pairwise"],
        "id_token_signing_alg_values_supported": ["RS256"],
        "token_endpoint_auth_methods_supported": ["client_secret_post", "client_secret_basic"],
        "scopes_supported": ["openid", "profile", "email"],
    }))
}

/// Graph : la photo, seulement avec le jeton d'accès que rend l'échange.
async fn photo(State(faux): State<FauxEntra>, headers: axum::http::HeaderMap) -> Response {
    let mut etat = faux.etat.lock().unwrap();
    etat.appels.push("/graph/v1.0/me/photo/$value".into());
    let autorise =
        headers.get("authorization").and_then(|v| v.to_str().ok()) == Some("Bearer jeton-d-acces");
    match (autorise, &etat.photo) {
        (false, _) => StatusCode::UNAUTHORIZED.into_response(),
        (true, None) => StatusCode::NOT_FOUND.into_response(),
        (true, Some(octets)) => octets.clone().into_response(),
    }
}

async fn cles(State(faux): State<FauxEntra>, Path(tid): Path<String>) -> Json<serde_json::Value> {
    let mut etat = faux.etat.lock().unwrap();
    etat.appels.push(format!("/{tid}/discovery/v2.0/keys"));
    let keys = etat
        .publiees
        .iter()
        .map(|&i| CLES[i].as_verification_key())
        .collect();
    Json(serde_json::to_value(CoreJsonWebKeySet::new(keys)).unwrap())
}

async fn jeton(
    State(faux): State<FauxEntra>,
    Path(tid): Path<String>,
    headers: axum::http::HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let mut etat = faux.etat.lock().unwrap();
    etat.appels.push(format!("/{tid}/oauth2/v2.0/token"));
    let champ = |nom: &str| form.get(nom).map(String::as_str).unwrap_or("");
    let refus = || {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid_grant"})),
        )
            .into_response()
    };
    // Microsoft reçoit le secret dans le formulaire, Google dans l'en-tête.
    let client = if tid == "google" {
        let attendu = STANDARD.encode(format!("{CLIENT_ID}:{CLIENT_SECRET}"));
        headers.get("authorization").and_then(|v| v.to_str().ok())
            == Some(&format!("Basic {attendu}"))
    } else {
        champ("client_id") == CLIENT_ID && champ("client_secret") == CLIENT_SECRET
    };
    if champ("grant_type") != "authorization_code" || !client {
        return refus();
    }
    // Usage unique : retiré au premier échange, réussi ou non.
    let Some(emission) = etat.codes.remove(champ("code")) else {
        return refus();
    };
    let calcule = URL_SAFE_NO_PAD.encode(Sha256::digest(champ("code_verifier").as_bytes()));
    if calcule != emission.challenge || champ("redirect_uri") != emission.redirect_uri {
        return refus();
    }
    Json(json!({
        "access_token": "jeton-d-acces",
        "token_type": "Bearer",
        "expires_in": 3600,
        "id_token": emission.id_token,
    }))
    .into_response()
}
