//! Anti-bruteforce : combien d'essais de mot de passe, et pour qui.
//!
//! * `/login` et « Mot de passe oublié » ([`Connexions`], un jeu de compteurs
//!   chacun) : par compte et par adresse IP. Une classe entière passe par la
//!   même adresse : elle ne doit pas se bloquer.
//! * Les autres formulaires sensibles (mot de passe redemandé, code
//!   d'installation) : 5 par minute et par adresse IP.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::num::NonZeroU32;
use std::time::Duration;

use axum::extract::ConnectInfo;
use axum::http::{Extensions, HeaderMap, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use governor::clock::{Clock, DefaultClock};
use governor::{DefaultKeyedRateLimiter, Quota};
use tower_governor::GovernorError;
use tower_governor::key_extractor::KeyExtractor;

use super::tokens;
use crate::web::error::ErrorInfo;

/// Nombre de tentatives autorisées d'un coup.
pub const BURST: u32 = 5;
/// Une nouvelle tentative est rendue toutes les 12 s, soit 5 par minute.
pub const REFILL_SECONDS: u64 = 12;

/// `burst` d'un coup, puis un de plus toutes les `every`.
pub fn quota(burst: u32, every: Duration) -> Quota {
    Quota::with_period(every)
        .zip(NonZeroU32::new(burst))
        .map(|(quota, burst)| quota.allow_burst(burst))
        .expect("quota valide")
}

/// Passage compté pour cette clé, ou le nombre de secondes à attendre.
pub fn passer<K: std::hash::Hash + Eq + Clone>(
    compteur: &DefaultKeyedRateLimiter<K>,
    cle: &K,
) -> Result<(), u64> {
    compteur.check_key(cle).map_err(|refus| {
        refus
            .wait_time_from(DefaultClock::default().now())
            .as_secs()
            + 1
    })
}

/// Les compteurs de `POST /login`, et ceux de `POST /mot-de-passe-oublie`. Un
/// compte y est gardé par l'empreinte de l'adresse tapée, qu'il existe ou non.
pub struct Connexions {
    /// Une adresse IP, tous comptes confondus : 60 d'un coup, puis 30 par minute.
    adresse: DefaultKeyedRateLimiter<IpAddr>,
    /// Un compte depuis une adresse IP : 5 d'un coup, puis 5 par minute.
    couple: DefaultKeyedRateLimiter<(IpAddr, String)>,
    /// Un compte, depuis partout : 50 d'un coup, puis un par seconde. Chaque
    /// adresse n'y compte que pour 5 par minute : il en faut plus de douze, en
    /// continu, pour tenir ce plafond et bloquer quelqu'un d'autre.
    compte: DefaultKeyedRateLimiter<String>,
}

impl Default for Connexions {
    fn default() -> Self {
        let recharge = Duration::from_secs(REFILL_SECONDS);
        Self {
            adresse: DefaultKeyedRateLimiter::keyed(quota(60, Duration::from_secs(2))),
            couple: DefaultKeyedRateLimiter::keyed(quota(BURST, recharge)),
            compte: DefaultKeyedRateLimiter::keyed(quota(50, Duration::from_secs(1))),
        }
    }
}

impl Connexions {
    /// Un essai pour ce compte, ou le nombre de secondes à attendre. Un essai
    /// refusé par un compteur n'entame pas les suivants.
    pub fn essai(&self, ip: IpAddr, email: &str) -> Result<(), u64> {
        let compte = tokens::hash(email);
        passer(&self.adresse, &ip)?;
        passer(&self.couple, &(ip, compte.clone()))?;
        passer(&self.compte, &compte)
    }

    /// Oublie ceux qui ne se sont plus présentés.
    pub fn retain_recent(&self) {
        self.adresse.retain_recent();
        self.couple.retain_recent();
        self.compte.retain_recent();
    }
}

/// Identifie le visiteur par son adresse IP.
///
/// En production dashu est derrière le tunnel Cloudflare : toutes les
/// connexions TCP viennent du conteneur `cloudflared`. La vraie adresse du
/// visiteur est dans l'en-tête `CF-Connecting-IP`, que Cloudflare écrase
/// toujours lui-même (un visiteur ne peut pas le falsifier à travers le
/// tunnel, contrairement à `X-Forwarded-For`). L'en-tête n'est cru que d'un
/// relais local (pair de bouclage) ou sans socket (tests, démo) ; sinon on
/// prend l'adresse de la connexion.
#[derive(Clone, Copy, Debug)]
pub struct ClientIp;

impl KeyExtractor for ClientIp {
    type Key = IpAddr;

    fn extract<T>(&self, request: &Request<T>) -> Result<IpAddr, GovernorError> {
        Ok(adresse(request.headers(), request.extensions()))
    }
}

/// L'adresse du visiteur (voir [`ClientIp`]), ramenée à son réseau en IPv6.
pub fn adresse(headers: &HeaderMap, extensions: &Extensions) -> IpAddr {
    let from_socket = extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip());
    // Un visiteur qui atteint le port directement pourrait sinon changer
    // d'en-tête à chaque essai et repartir d'un compteur neuf.
    let from_cloudflare = from_socket
        .is_none_or(|ip| ip.is_loopback())
        .then(|| headers.get("cf-connecting-ip"))
        .flatten()
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<IpAddr>().ok());
    // Dernier recours : un seul compteur commun, plutôt que pas de limite.
    let ip = from_cloudflare
        .or(from_socket)
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    // Un abonné en IPv6 dispose de tout un réseau /64 : il compte pour un.
    match ip.to_canonical() {
        IpAddr::V6(v6) => IpAddr::V6(Ipv6Addr::from_bits(v6.to_bits() >> 64 << 64)),
        v4 => v4,
    }
}

/// Réponse 429 : le middleware des pages d'erreur la met en forme.
pub fn too_many_requests(error: GovernorError) -> Response {
    let message = match error {
        // `wait_time` est arrondi à la seconde du dessous.
        GovernorError::TooManyRequests { wait_time, .. } => return trop_d_essais(wait_time + 1),
        _ => "Trop de tentatives. Réessaie dans une minute.".to_string(),
    };
    refus(message)
}

/// La même réponse, quand le compteur est lu par le formulaire lui-même.
pub fn trop_d_essais(attente: u64) -> Response {
    refus(format!(
        "Trop de tentatives. Réessaie dans {}.",
        secondes(attente)
    ))
}

/// « 1 seconde », « 12 secondes ».
pub fn secondes(n: u64) -> String {
    format!("{n} seconde{}", if n > 1 { "s" } else { "" })
}

fn refus(message: String) -> Response {
    let status = StatusCode::TOO_MANY_REQUESTS;
    let mut response = (status, message.clone()).into_response();
    response
        .extensions_mut()
        .insert(ErrorInfo { status, message });
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip_of(peer: Option<&str>) -> IpAddr {
        let mut request = Request::builder()
            .header("cf-connecting-ip", "203.0.113.7")
            .body(())
            .unwrap();
        if let Some(peer) = peer {
            let socket: SocketAddr = peer.parse().unwrap();
            request.extensions_mut().insert(ConnectInfo(socket));
        }
        ClientIp.extract(&request).unwrap()
    }

    #[test]
    fn en_tete_cru_seulement_d_un_relais_local() {
        let cloudflare: IpAddr = "203.0.113.7".parse().unwrap();
        assert_eq!(ip_of(Some("127.0.0.1:5000")), cloudflare);
        assert_eq!(ip_of(Some("[::1]:5000")), cloudflare);
        assert_eq!(ip_of(None), cloudflare);
        assert_eq!(
            ip_of(Some("192.168.1.20:5000")),
            "192.168.1.20".parse::<IpAddr>().unwrap()
        );
    }

    #[test]
    fn un_reseau_ipv6_compte_pour_une_adresse() {
        let ip = |texte: &str| {
            let mut headers = HeaderMap::new();
            headers.insert("cf-connecting-ip", texte.parse().unwrap());
            adresse(&headers, &Extensions::new())
        };
        assert_eq!(ip("2001:db8:1:2:aaaa::1"), ip("2001:db8:1:2:bbbb::2"));
        assert_ne!(ip("2001:db8:1:2::1"), ip("2001:db8:1:3::1"));
        assert_eq!(ip("::ffff:203.0.113.7"), ip("203.0.113.7"));
    }

    #[test]
    fn essais_comptes_par_compte_et_par_adresse() {
        let ip = |n: u8| IpAddr::V4(Ipv4Addr::new(203, 0, 113, n));
        // Une classe de quarante derrière une adresse : tous passent.
        let c = Connexions::default();
        assert!((0..40).all(|n| c.essai(ip(1), &format!("eleve{n}")).is_ok()));
        // Un compte depuis une adresse : cinq, sans gêner une autre adresse.
        let c = Connexions::default();
        let passes = (0..30).filter(|_| c.essai(ip(1), "alice").is_ok()).count();
        assert_eq!(passes, 5);
        assert!(
            c.essai(ip(1), "alice")
                .is_err_and(|s| (1..=12).contains(&s))
        );
        assert!(c.essai(ip(2), "alice").is_ok());
        // Un compte visé depuis beaucoup d'adresses : plafonné.
        let c = Connexions::default();
        let passes = (0..200)
            .filter(|n| c.essai(ip(*n), "alice").is_ok())
            .count();
        assert_eq!(passes, 50);
        // Une adresse qui essaie beaucoup de comptes : plafonnée.
        let c = Connexions::default();
        let passes = (0..200)
            .filter(|n| c.essai(ip(1), &format!("eleve{n}")).is_ok())
            .count();
        assert_eq!(passes, 60);
    }
}
