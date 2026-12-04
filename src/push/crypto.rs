//! Chiffrement et signature des notifications web, avec `ring` (déjà une
//! dépendance) : rien de plus à embarquer.
//!
//! * **Chiffrement du message** (RFC 8291, codage `aes128gcm` de la RFC
//!   8188) : le service de notification (Apple, Google…) transporte le
//!   message sans pouvoir le lire. Une clé éphémère ECDH P-256 par message,
//!   le secret partagé avec la clé de l'appareil (`p256dh`) et son secret
//!   d'authentification (`auth`) donnent, par HKDF-SHA-256, la clé AES-128-GCM
//!   et le nonce d'un unique enregistrement.
//! * **Signature VAPID** (RFC 8292) : un jeton JWT ES256 prouve au service
//!   que l'envoi vient bien du serveur dont l'appareil a reçu la clé
//!   publique à l'abonnement.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::rand::{SecureRandom, SystemRandom};
use ring::{aead, agreement, hkdf, signature};

/// Taille d'enregistrement annoncée (un seul enregistrement par message).
const RECORD_SIZE: u32 = 4096;
/// Un message plus long ne tiendrait pas dans un enregistrement.
pub const MAX_PLAINTEXT: usize = 3000;

/// Longueur demandée à HKDF.
struct Len(usize);

impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

fn hkdf(salt: &[u8], ikm: &[u8], info: &[&[u8]], len: usize) -> Vec<u8> {
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(ikm);
    let mut out = vec![0u8; len];
    prk.expand(info, Len(len))
        .and_then(|okm| okm.fill(&mut out))
        .expect("longueur HKDF valable");
    out
}

/// Chiffre `plaintext` pour un appareil, une fois le secret ECDH connu :
/// la partie déterministe de la RFC 8291, vérifiée par ses vecteurs de test.
/// `as_public` : la clé publique éphémère du serveur (65 octets), `salt` :
/// 16 octets au hasard.
pub fn encrypt_with(
    ecdh_secret: &[u8],
    ua_public: &[u8],
    auth_secret: &[u8],
    as_public: &[u8],
    salt: &[u8; 16],
    plaintext: &[u8],
) -> Result<Vec<u8>, &'static str> {
    if plaintext.len() > MAX_PLAINTEXT {
        return Err("message trop long");
    }
    // IKM = HKDF(auth_secret, ecdh_secret, "WebPush: info" 0x00 ua as, 32)
    let ikm = hkdf(
        auth_secret,
        ecdh_secret,
        &[b"WebPush: info\0", ua_public, as_public],
        32,
    );
    let cek = hkdf(salt, &ikm, &[b"Content-Encoding: aes128gcm\0"], 16);
    let nonce = hkdf(salt, &ikm, &[b"Content-Encoding: nonce\0"], 12);

    // Un seul enregistrement : le texte, puis le délimiteur de fin (0x02).
    let mut record = Vec::with_capacity(plaintext.len() + 1 + 16);
    record.extend_from_slice(plaintext);
    record.push(2);
    let key = aead::LessSafeKey::new(
        aead::UnboundKey::new(&aead::AES_128_GCM, &cek).map_err(|_| "clé AES")?,
    );
    let nonce = aead::Nonce::try_assume_unique_for_key(&nonce).map_err(|_| "nonce")?;
    key.seal_in_place_append_tag(nonce, aead::Aad::empty(), &mut record)
        .map_err(|_| "chiffrement")?;

    // En-tête : sel, taille d'enregistrement, identifiant (la clé publique).
    let mut message = Vec::with_capacity(16 + 4 + 1 + as_public.len() + record.len());
    message.extend_from_slice(salt);
    message.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    message.push(u8::try_from(as_public.len()).map_err(|_| "clé publique")?);
    message.extend_from_slice(as_public);
    message.extend_from_slice(&record);
    Ok(message)
}

/// Chiffre `plaintext` pour l'appareil de clé `ua_public` (p256dh, 65
/// octets) et de secret `auth_secret` (16 octets) : clé éphémère et sel
/// neufs à chaque message.
pub fn encrypt(
    ua_public: &[u8],
    auth_secret: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, &'static str> {
    let rng = SystemRandom::new();
    let private = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng)
        .map_err(|_| "clé éphémère")?;
    let as_public = private.compute_public_key().map_err(|_| "clé publique")?;
    let mut salt = [0u8; 16];
    rng.fill(&mut salt).map_err(|_| "sel")?;
    let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, ua_public);
    agreement::agree_ephemeral(private, &peer, |secret| {
        encrypt_with(
            secret,
            ua_public,
            auth_secret,
            as_public.as_ref(),
            &salt,
            plaintext,
        )
    })
    .map_err(|_| "clé de l'appareil invalide")?
}

/// La paire de clés VAPID du serveur.
pub struct Vapid {
    pair: signature::EcdsaKeyPair,
    /// Clé publique, point non compressé (65 octets), en base64url : celle
    /// que le navigateur reçoit (`applicationServerKey`).
    pub public: String,
}

impl Vapid {
    /// Une nouvelle paire ; rend aussi sa forme PKCS#8, à garder.
    pub fn generate() -> Result<(Self, Vec<u8>), &'static str> {
        let rng = SystemRandom::new();
        let pkcs8 = signature::EcdsaKeyPair::generate_pkcs8(
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            &rng,
        )
        .map_err(|_| "génération")?;
        let vapid = Self::from_pkcs8(pkcs8.as_ref())?;
        Ok((vapid, pkcs8.as_ref().to_vec()))
    }

    pub fn from_pkcs8(pkcs8: &[u8]) -> Result<Self, &'static str> {
        let rng = SystemRandom::new();
        let pair = signature::EcdsaKeyPair::from_pkcs8(
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            pkcs8,
            &rng,
        )
        .map_err(|_| "clé VAPID illisible")?;
        use signature::KeyPair as _;
        let public = URL_SAFE_NO_PAD.encode(pair.public_key().as_ref());
        Ok(Vapid { pair, public })
    }

    /// En-tête `Authorization` pour un envoi vers `audience` (l'origine du
    /// service : `https://web.push.apple.com`), valable `ttl` secondes.
    /// `subject` : un contact (`mailto:` ou adresse `https:`), exigé par Apple.
    pub fn authorization(
        &self,
        audience: &str,
        subject: &str,
        now: i64,
        ttl: i64,
    ) -> Result<String, &'static str> {
        let header = URL_SAFE_NO_PAD.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = serde_json::json!({ "aud": audience, "exp": now + ttl, "sub": subject });
        let claims = URL_SAFE_NO_PAD.encode(claims.to_string());
        let signing_input = format!("{header}.{claims}");
        let signature = self
            .pair
            .sign(&SystemRandom::new(), signing_input.as_bytes())
            .map_err(|_| "signature")?;
        let token = format!(
            "{signing_input}.{}",
            URL_SAFE_NO_PAD.encode(signature.as_ref())
        );
        Ok(format!("vapid t={token}, k={}", self.public))
    }
}

/// Décode du base64url (avec ou sans `=`, comme l'envoient les navigateurs).
pub fn b64url(value: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD
        .decode(value.trim().trim_end_matches('='))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Déchiffre comme le ferait l'appareil : sert à vérifier un aller-retour
    /// complet avec une vraie clé ECDH.
    fn decrypt(
        ua_private: agreement::EphemeralPrivateKey,
        ua_public: &[u8],
        auth: &[u8],
        message: &[u8],
    ) -> Vec<u8> {
        let salt = &message[..16];
        assert_eq!(
            u32::from_be_bytes(message[16..20].try_into().unwrap()),
            RECORD_SIZE
        );
        let id_len = message[20] as usize;
        let as_public = &message[21..21 + id_len];
        let mut record = message[21 + id_len..].to_vec();
        let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, as_public);
        let ikm = agreement::agree_ephemeral(ua_private, &peer, |secret| {
            hkdf(
                auth,
                secret,
                &[b"WebPush: info\0", ua_public, as_public],
                32,
            )
        })
        .unwrap();
        let cek = hkdf(salt, &ikm, &[b"Content-Encoding: aes128gcm\0"], 16);
        let nonce = hkdf(salt, &ikm, &[b"Content-Encoding: nonce\0"], 12);
        let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek).unwrap());
        let plain = key
            .open_in_place(
                aead::Nonce::try_assume_unique_for_key(&nonce).unwrap(),
                aead::Aad::empty(),
                &mut record,
            )
            .unwrap();
        assert_eq!(
            plain.last(),
            Some(&2),
            "délimiteur du dernier enregistrement"
        );
        plain[..plain.len() - 1].to_vec()
    }

    /// Vecteurs de la RFC 8291, annexe A (« Intermediate Values for
    /// Encryption »), relus sur rfc-editor.org le 4 décembre 2026.
    #[test]
    fn vecteurs_de_la_rfc_8291() {
        let v = |s: &str| b64url(s).unwrap();
        let plaintext = v("V2hlbiBJIGdyb3cgdXAsIEkgd2FudCB0byBiZSBhIHdhdGVybWVsb24");
        let as_public = v(
            "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8",
        );
        let ua_public = v(
            "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
        );
        let salt: [u8; 16] = v("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        let auth = v("BTBZMqHH6r4Tts7J_aSIgg");
        let ecdh_secret = v("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs");

        // Valeurs intermédiaires.
        let ikm = hkdf(
            &auth,
            &ecdh_secret,
            &[b"WebPush: info\0", &ua_public, &as_public],
            32,
        );
        assert_eq!(ikm, v("S4lYMb_L0FxCeq0WhDx813KgSYqU26kOyzWUdsXYyrg"));
        let prk = {
            // PRK = HMAC-SHA-256(salt, IKM), l'extraction seule.
            let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, &salt);
            ring::hmac::sign(&key, &ikm).as_ref().to_vec()
        };
        assert_eq!(prk, v("09_eUZGrsvxChDCGRCdkLiDXrReGOEVeSCdCcPBSJSc"));
        assert_eq!(
            hkdf(&salt, &ikm, &[b"Content-Encoding: aes128gcm\0"], 16),
            v("oIhVW04MRdy2XN9CiKLxTg")
        );
        assert_eq!(
            hkdf(&salt, &ikm, &[b"Content-Encoding: nonce\0"], 12),
            v("4h_95klXJ5E_qnoN")
        );

        // Le message entier : l'en-tête de 86 octets, puis le chiffré.
        let message = encrypt_with(
            &ecdh_secret,
            &ua_public,
            &auth,
            &as_public,
            &salt,
            &plaintext,
        )
        .unwrap();
        let mut expected = v(
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8",
        );
        assert_eq!(expected.len(), 86);
        expected.extend(v(
            "8pfeW0KbunFT06SuDKoJH9Ql87S1QUrdirN6GcG7sFz1y1sqLgVi1VhjVkHsUoEsbI_0LpXMuGvnzQ",
        ));
        assert_eq!(message, expected);
    }

    #[test]
    fn aller_retour_avec_une_vraie_cle() {
        let rng = SystemRandom::new();
        let ua_private =
            agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).unwrap();
        let ua_public = ua_private.compute_public_key().unwrap().as_ref().to_vec();
        let mut auth = [0u8; 16];
        rng.fill(&mut auth).unwrap();
        let text = "{\"title\":\"Rendre le TP\",\"body\":\"Aujourd'hui\"}".as_bytes();
        let message = encrypt(&ua_public, &auth, text).unwrap();
        assert_eq!(decrypt(ua_private, &ua_public, &auth, &message), text);
        // Deux envois du même texte ne se ressemblent pas (clé et sel neufs).
        let again = encrypt(&ua_public, &auth, text).unwrap();
        assert_ne!(message, again);
    }

    #[test]
    fn refus() {
        assert!(
            encrypt(&[4u8; 65], &[0u8; 16], b"x").is_err(),
            "point hors de la courbe"
        );
        assert!(encrypt(b"court", &[0u8; 16], b"x").is_err());
        let rng = SystemRandom::new();
        let ua = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).unwrap();
        let ua_public = ua.compute_public_key().unwrap().as_ref().to_vec();
        assert!(encrypt(&ua_public, &[0u8; 16], &vec![b'a'; MAX_PLAINTEXT + 1]).is_err());
    }

    #[test]
    fn jeton_vapid_signe_et_verifiable() {
        let (vapid, pkcs8) = Vapid::generate().unwrap();
        let again = Vapid::from_pkcs8(&pkcs8).unwrap();
        assert_eq!(again.public, vapid.public, "la clé gardée redonne la même");
        let header = vapid
            .authorization(
                "https://web.push.apple.com",
                "https://app.dashu.dev",
                1000,
                3600,
            )
            .unwrap();
        let (token, key) = header
            .strip_prefix("vapid t=")
            .unwrap()
            .split_once(", k=")
            .unwrap();
        assert_eq!(key, vapid.public);
        let parts: Vec<&str> = token.split('.').collect();
        assert_eq!(parts.len(), 3);
        let claims: serde_json::Value = serde_json::from_slice(&b64url(parts[1]).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://web.push.apple.com");
        assert_eq!(claims["exp"], 4600);
        assert_eq!(claims["sub"], "https://app.dashu.dev");
        let public = b64url(&vapid.public).unwrap();
        assert_eq!(public.len(), 65);
        signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, &public)
            .verify(
                format!("{}.{}", parts[0], parts[1]).as_bytes(),
                &b64url(parts[2]).unwrap(),
            )
            .expect("signature ES256 valable");
    }
}
