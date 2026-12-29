//! Synchronisation des sources iCal : téléchargement, analyse, remplacement
//! du cache local. Tourne toutes les heures en tâche de fond, et à la demande
//! (bouton « Relire »).
//!
//! L'URL d'un flux Pronote contient un jeton d'accès : elle est chiffrée dans
//! la base ([`super::liens`]) et n'apparaît ni
//! dans les logs, ni dans les messages d'erreur, ni en entier dans l'interface.

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use sqlx::SqlitePool;
use url::{Host, Url};

use super::changements::{self, AFFICHER_CHANGEMENTS, Comparaison};
use super::google;
use super::groupe::DATES_MAX;
use super::ical::{self, Flux, ParsedEvent};
use super::liens;
use crate::AppState;
use crate::notes::cle::cle;
use crate::time;

/// Taille maximale d'un flux (un an d'emploi du temps pèse quelques centaines de Ko).
const MAX_BYTES: usize = 5 * 1024 * 1024;
const HOUR: Duration = Duration::from_secs(3600);
/// « Relire » ne relit pas un agenda partagé tenté depuis moins de cinq
/// minutes : toute une classe peut appuyer en même temps.
const PARTAGE_RELU: i64 = 5 * 60;

/// Au plus 3 redirections (Hyperplanning et d'autres serveurs de campus en
/// font une ou deux), suivies à la main par [`fetch`].
const MAX_REDIRECTIONS: usize = 3;
/// Un agenda entier, redirections comprises (chaque requête a déjà ses 20 s).
const DELAI_FLUX: Duration = Duration::from_secs(30);

/// Résolveur DNS du client iCal : il refuse toute adresse non publique.
/// `validate_url` ne juge que le nom saisi ; seule l'adresse réellement
/// résolue ferme le rebinding, les redirections et un nom public (comme
/// `*.ts.net`) qui mène au réseau local ou au tailnet. Les adresses IP
/// écrites telles quelles dans une URL ne passent pas par ici : `validate_url`
/// les juge.
struct PublicOnly;

impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs: reqwest::dns::Addrs = Box::new(resolve_public(&host).await?.into_iter());
            Ok(addrs)
        })
    }
}

/// Les adresses publiques d'un nom ; une erreur s'il n'en a aucune (ou si
/// l'une est privée : un nom mi-public mi-privé est refusé en entier).
async fn resolve_public(host: &str) -> Result<Vec<SocketAddr>, std::io::Error> {
    let found: Vec<SocketAddr> = tokio::net::lookup_host((host, 0)).await?.collect();
    if found.is_empty() || found.iter().any(|addr| !is_public(addr.ip())) {
        return Err(std::io::Error::other(
            "adresse non publique refusée pour ce nom",
        ));
    }
    Ok(found)
}

/// Pourquoi un flux n'a pas pu être lu. Le texte est celui noté sur la source :
/// il ne contient jamais l'URL.
#[derive(Debug)]
pub enum Echec {
    /// Réponse HTTP qui n'est pas un succès.
    Statut(u16),
    TropGros,
    Delai,
    Injoignable,
    Reseau,
    Redirection(&'static str),
    /// Coupé en route : la fin du calendrier manque.
    Incomplet,
    /// Plus de [`DATES_MAX`] dates, dans un agenda partagé.
    TropDeDates,
    PasUnCalendrier(String),
    /// L'agenda relié (`google::lire`), avec ce qu'il faut en dire.
    Google(String),
}

impl std::fmt::Display for Echec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Echec::Statut(code) => write!(f, "le serveur a répondu {code}"),
            Echec::TropGros => f.write_str("flux trop volumineux (plus de 5 Mo)"),
            Echec::Delai => f.write_str("le serveur n'a pas répondu à temps"),
            Echec::Injoignable => f.write_str("serveur injoignable"),
            Echec::Reseau => f.write_str("erreur réseau pendant le téléchargement"),
            Echec::Redirection(message) => f.write_str(message),
            Echec::Incomplet => f.write_str(ical::INCOMPLET),
            Echec::TropDeDates => write!(
                f,
                "trop de dates pour un agenda partagé (plus de {DATES_MAX})"
            ),
            Echec::PasUnCalendrier(message) | Echec::Google(message) => f.write_str(message),
        }
    }
}

/// Client des flux iCal. Il ne suit aucune redirection tout seul : chaque
/// destination repasse par `validate_url` dans [`fetch`], sinon un 3xx
/// mènerait vers le réseau local (SSRF).
static ICAL_HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(Arc::new(PublicOnly))
        .timeout(Duration::from_secs(20))
        .user_agent(concat!("dashu/", env!("CARGO_PKG_VERSION")))
        .build()
        .expect("client HTTP des flux iCal")
});

/// Lance la synchro horaire de toutes les sources.
pub fn spawn_hourly(state: AppState) {
    tokio::spawn(async move {
        // Laisse le serveur démarrer avant la première passe.
        tokio::time::sleep(Duration::from_secs(10)).await;
        let mut tick = tokio::time::interval(HOUR);
        loop {
            tick.tick().await;
            sync_all(&state).await;
        }
    });
}

async fn sync_all(state: &AppState) {
    if let Err(error) = changements::menage(&state.db, time::now()).await {
        tracing::warn!(%error, "ménage des changements d'agenda");
    }
    let sources = match sqlx::query!(r#"SELECT id AS "id!", ical_url FROM calendar_sources"#)
        .fetch_all(&state.db)
        .await
    {
        Ok(sources) => sources,
        Err(error) => {
            tracing::error!(%error, "lecture des sources iCal impossible");
            return;
        }
    };
    par_quatre(sources, |source| async move {
        // Les erreurs sont enregistrées sur la source par sync_source.
        let _ = relire_un(state, source.id, &source.ical_url).await;
    })
    .await;
}

/// Quatre à la fois : le serveur d'une école en panne ne retarde plus d'autant les agendas de tous les autres.
async fn par_quatre<T, F: Future<Output = ()>>(liste: Vec<T>, faire: impl Fn(T) -> F) {
    let file = Mutex::new(liste.into_iter());
    let suivant = || file.lock().expect("file des agendas").next();
    let travailler = || async {
        while let Some(element) = suivant() {
            faire(element).await;
        }
    };
    tokio::join!(travailler(), travailler(), travailler(), travailler());
}

/// Un agenda que « Relire » relit.
#[derive(sqlx::FromRow)]
pub(crate) struct ARelire {
    id: i64,
    /// Chiffré (`calendar::liens`).
    ical_url: String,
    en_echec: bool,
}

/// Les agendas que ce compte voit, à lui ou partagés : ceux de `espace`, ceux
/// des espaces en service si `overview`, tous sans `espace`.
pub(crate) async fn a_relire(
    db: &SqlitePool,
    user: i64,
    espace: Option<i64>,
    overview: bool,
) -> sqlx::Result<Vec<ARelire>> {
    sqlx::query_as(
        "SELECT s.id, s.ical_url, s.last_error IS NOT NULL AS en_echec
           FROM agendas_vus v JOIN calendar_sources s ON s.id = v.source_id
          WHERE v.user_id = ?1
            AND (?2 IS NULL OR v.space_id = ?2
                 OR ?3 AND v.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL))",
    )
    .bind(user)
    .bind(espace)
    .bind(overview)
    .fetch_all(db)
    .await
}

/// Prend la lecture d'un agenda, avant de la commencer : une classe entière qui
/// appuie en même temps n'en fait qu'une. Faux : agenda partagé, lu ou en cours
/// de lecture depuis moins de [`PARTAGE_RELU`].
async fn reserver(db: &SqlitePool, source: i64) -> sqlx::Result<bool> {
    let prise = sqlx::query(
        "UPDATE calendar_sources SET last_attempt_at = ?2
          WHERE id = ?1 AND (partagee = 0 OR COALESCE(last_attempt_at, 0) <= ?2 - ?3)",
    )
    .bind(source)
    .bind(time::now())
    .bind(PARTAGE_RELU)
    .execute(db)
    .await?;
    Ok(prise.rows_affected() == 1)
}

/// Relit ces agendas ; rend combien sont en échec. Un agenda qu'on ne relit pas
/// garde l'état de sa dernière lecture.
pub(crate) async fn relire(state: &AppState, agendas: &[ARelire]) -> usize {
    let mut echecs = 0;
    for agenda in agendas {
        let echec = match reserver(&state.db, agenda.id).await {
            Ok(true) => relire_un(state, agenda.id, &agenda.ical_url).await.is_err(),
            Ok(false) => agenda.en_echec,
            Err(error) => {
                tracing::error!(%error, "réservation d'une lecture d'agenda impossible");
                true
            }
        };
        echecs += usize::from(echec);
    }
    echecs
}

/// [`sync_source`], d'après le lien chiffré de l'agenda. S'il ne s'ouvre pas,
/// l'agenda est en échec et garde ses dates.
async fn relire_un(state: &AppState, id: i64, lien: &str) -> Result<usize, String> {
    match cle().lien_d_agenda(id, lien) {
        Ok(url) => sync_source(state, id, &url).await,
        Err(_) => {
            noter_echec(&state.db, id, None, time::now(), liens::ILLISIBLE).await;
            Err(liens::ILLISIBLE.to_string())
        }
    }
}

/// Note l'échec d'une lecture ; avec `url`, seulement si l'agenda a encore ce lien.
async fn noter_echec(db: &SqlitePool, id: i64, url: Option<&str>, now: i64, message: &str) {
    tracing::warn!(error = %message, "échec de synchro de l'agenda");
    let _ = sqlx::query(
        "UPDATE calendar_sources SET last_attempt_at = ?1, last_error = ?2
          WHERE id = ?3 AND (?4 IS NULL OR ical_empreinte = ?4)",
    )
    .bind(now)
    .bind(message)
    .bind(id)
    .bind(url.map(liens::empreinte))
    .execute(db)
    .await;
}

/// Télécharge et lit un flux, sans rien enregistrer. L'URL sort de [`validate_url`],
/// ou désigne l'agenda Google relié au compte `user`.
pub async fn lire(state: &AppState, user: i64, url: &str) -> Result<Flux, Echec> {
    if url == google::SOURCE {
        return tokio::time::timeout(DELAI_FLUX, google::lire(state, user))
            .await
            .map_err(|_| Echec::Delai)?;
    }
    let text = tokio::time::timeout(DELAI_FLUX, fetch(&ICAL_HTTP, url))
        .await
        .map_err(|_| Echec::Delai)??;
    ical::analyser(&text, time::now()).map_err(|message| {
        if message == ical::INCOMPLET {
            Echec::Incomplet
        } else {
            Echec::PasUnCalendrier(message)
        }
    })
}

/// Synchronise une source. En cas d'échec, le cache existant est conservé et
/// l'erreur est enregistrée sur la source pour être affichée.
pub async fn sync_source(state: &AppState, source_id: i64, url: &str) -> Result<usize, String> {
    let now = time::now();
    let user: i64 = sqlx::query_scalar("SELECT user_id FROM calendar_sources WHERE id = ?")
        .bind(source_id)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten()
        .ok_or("agenda retiré")?;
    let lu = match lire(state, user, url).await {
        Ok(flux) if trop_pour_le_groupe(&state.db, source_id, &flux).await => {
            Err(Echec::TropDeDates)
        }
        lu => lu,
    };
    match lu {
        Ok(flux) => {
            let count = flux.events.len();
            let comparaison = Comparaison::de(state.config.changements);
            ranger(&state.db, source_id, Some(url), &flux, now, comparaison)
                .await
                .map_err(|error| {
                    tracing::error!(%error, "enregistrement des événements impossible");
                    "erreur d'enregistrement".to_string()
                })?;
            tracing::info!(events = count, "agenda synchronisé");
            Ok(count)
        }
        Err(echec) => {
            let message = echec.to_string();
            noter_echec(&state.db, source_id, Some(url), now, &message).await;
            Err(message)
        }
    }
}

/// Un agenda partagé garde ses anciennes dates plutôt que d'en recevoir plus que
/// permis au moment du partage.
async fn trop_pour_le_groupe(db: &SqlitePool, source_id: i64, flux: &Flux) -> bool {
    flux.events.len() as i64 > DATES_MAX
        && sqlx::query_scalar("SELECT partagee FROM calendar_sources WHERE id = ?")
            .bind(source_id)
            .fetch_optional(db)
            .await
            .is_ok_and(|partagee| partagee == Some(true))
}

/// [`ranger`], pour des dates qui ne viennent pas d'un flux (démo, essais).
pub async fn store(
    db: &SqlitePool,
    source_id: i64,
    events: &[ParsedEvent],
    now: i64,
) -> sqlx::Result<()> {
    let flux = Flux {
        events: events.to_vec(),
        annules: Vec::new(),
        complet: true,
    };
    // Jamais dans les nombres du journal : ce n'est pas un agenda reçu.
    let comparaison = if AFFICHER_CHANGEMENTS {
        Comparaison::Noter
    } else {
        Comparaison::Eteinte
    };
    ranger(db, source_id, None, &flux, now, comparaison).await
}

/// Remplace tous les événements d'une source, dans une transaction : un
/// lecteur voit soit l'ancienne version complète, soit la nouvelle. Compte ou
/// note aussi ce qui a changé depuis la dernière lecture, selon `comparaison`.
/// Ne fait rien si l'agenda a été retiré, ou n'a plus l'adresse `url` : son
/// numéro a pu resservir pendant la lecture.
pub async fn ranger(
    db: &SqlitePool,
    source_id: i64,
    url: Option<&str>,
    flux: &Flux,
    now: i64,
    comparaison: Comparaison,
) -> sqlx::Result<()> {
    let events = &flux.events;
    let avant = match comparaison {
        Comparaison::Compter if events.len() <= changements::MAX_DATES => {
            changements::lecture_d_avant(db, source_id).await
        }
        _ => None,
    };
    let mut tx = db.begin().await?;
    // Une écriture d'abord : elle prend le verrou, deux relectures en même temps
    // passent l'une après l'autre. Aucune ligne : l'agenda n'est plus celui qui a
    // été lu, il vient d'être partagé avec trop de dates, ou (en `Noter`) une
    // lecture commencée après celle-ci est déjà rangée.
    let prise = sqlx::query(
        "UPDATE calendar_sources SET last_attempt_at = ?1
          WHERE id = ?2 AND (?3 IS NULL OR ical_empreinte = ?3)
            AND (partagee = 0 OR ?4 <= ?5)
            AND (NOT ?6 OR last_fetched_at IS NULL OR last_fetched_at <= ?1)",
    )
    .bind(now)
    .bind(source_id)
    .bind(url.map(liens::empreinte))
    .bind(events.len() as i64)
    .bind(DATES_MAX)
    .bind(comparaison == Comparaison::Noter)
    .execute(&mut *tx)
    .await?;
    if prise.rows_affected() == 0 {
        return Ok(());
    }
    let mut bilan = None;
    if comparaison == Comparaison::Noter {
        bilan = changements::noter(&mut tx, source_id, flux, now).await?;
    }
    sqlx::query!("DELETE FROM calendar_events WHERE source_id = ?", source_id)
        .execute(&mut *tx)
        .await?;
    for event in events {
        sqlx::query!(
            "INSERT INTO calendar_events (source_id, uid, title, location, starts_at, ends_at, all_day)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
            source_id,
            event.uid,
            event.title,
            event.location,
            event.starts_at,
            event.ends_at,
            event.all_day
        )
        .execute(&mut *tx)
        .await?;
    }
    crate::dashboard::jour::moment::suivre_source(&mut tx, source_id, now).await?;
    sqlx::query!(
        "UPDATE calendar_sources SET last_fetched_at = ?, last_attempt_at = ?, last_error = NULL WHERE id = ?",
        now,
        now,
        source_id
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    // L'agenda est à jour : la suite ne peut plus lui nuire.
    if let Some(avant) = avant {
        bilan = changements::compter(avant, flux.clone(), now).await;
    }
    if let Some(bilan) = bilan {
        bilan.journal();
    }
    Ok(())
}

/// Où mène une redirection : l'adresse du `Location`, résolue contre l'URL
/// courante, en https seulement et avec le contrôle de `validate_url` (rien
/// vers le réseau local). Le message d'erreur ne contient jamais l'URL.
fn redirection(courante: &str, location: &str) -> Result<String, &'static str> {
    const REFUSEE: &str = "redirection refusée (https et réseau public seulement)";
    let cible = Url::parse(courante)
        .and_then(|base| base.join(location))
        .map_err(|_| "redirection illisible")?;
    if cible.scheme() != "https" {
        return Err(REFUSEE);
    }
    validate_url(cible.as_str()).map_err(|_| REFUSEE)
}

/// Télécharge un flux, en suivant au plus [`MAX_REDIRECTIONS`] redirections,
/// chacune contrôlée par [`redirection`]. Les messages d'erreur ne contiennent
/// jamais l'URL.
async fn fetch(http: &reqwest::Client, url: &str) -> Result<String, Echec> {
    let mut url = url.to_string();
    let mut sauts = 0;
    let mut response = loop {
        let response = http
            .get(&url)
            .header(
                reqwest::header::ACCEPT,
                "text/calendar, text/plain;q=0.9, */*;q=0.5",
            )
            .send()
            .await
            .map_err(describe)?;
        if !response.status().is_redirection() {
            break response;
        }
        if sauts == MAX_REDIRECTIONS {
            return Err(Echec::Redirection("trop de redirections (3 au plus)"));
        }
        sauts += 1;
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .ok_or(Echec::Redirection("redirection sans destination"))?;
        url = redirection(&url, location).map_err(Echec::Redirection)?;
    };
    if !response.status().is_success() {
        return Err(Echec::Statut(response.status().as_u16()));
    }

    // Lecture par morceaux pour pouvoir s'arrêter dès que la limite est dépassée.
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(describe)? {
        if body.len() + chunk.len() > MAX_BYTES {
            return Err(Echec::TropGros);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}

pub(super) fn describe(error: reqwest::Error) -> Echec {
    if error.is_timeout() {
        Echec::Delai
    } else if error.is_connect() {
        Echec::Injoignable
    } else {
        Echec::Reseau
    }
}

/// Valide l'URL saisie pour une source iCal et la renvoie normalisée.
///
/// Le serveur va télécharger cette URL : on refuse donc tout ce qui pointe
/// vers lui-même ou vers le réseau local (attaque dite SSRF). La vérification
/// porte sur le nom saisi ; un nom public qui résoudrait vers une adresse
/// privée n'est pas détecté ici.
pub fn validate_url(input: &str) -> Result<String, &'static str> {
    let input = input.trim();
    // Hyperplanning, Apple et d'autres donnent le lien en webcal:// : c'est du HTTPS.
    let normalized = match input.get(..9) {
        Some(scheme) if scheme.eq_ignore_ascii_case("webcal://") => {
            format!("https://{}", &input[9..])
        }
        _ => input.to_string(),
    };
    let url = Url::parse(&normalized).map_err(|_| "Cette URL n'est pas valide.")?;

    let dev = std::env::var_os("DASHU_ALLOW_LOCAL_ICAL").is_some();
    if dev && matches!(url.scheme(), "http" | "https") {
        return Ok(url.to_string());
    }

    if url.scheme() != "https" {
        return Err("Le lien doit commencer par https://.");
    }
    let local = match url.host() {
        Some(Host::Domain(domain)) => {
            // « localhost. » (point final) est le même nom que « localhost ».
            let domain = domain.to_lowercase();
            let domain = domain.trim_end_matches('.');
            domain == "localhost"
                || !domain.contains('.')
                || [".localhost", ".local", ".internal", ".lan", ".home"]
                    .iter()
                    .any(|s| domain.ends_with(s))
        }
        Some(Host::Ipv4(ip)) => !is_public(IpAddr::V4(ip)),
        Some(Host::Ipv6(ip)) => !is_public(IpAddr::V6(ip)),
        None => true,
    };
    if local {
        return Err("Ce lien pointe vers le réseau local : il n'est pas accepté.");
    }
    Ok(url.to_string())
}

fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || ip.is_documentation()
                // 100.64.0.0/10 : plage CGNAT, utilisée notamment par Tailscale.
                || (ip.octets()[0] == 100 && (ip.octets()[1] & 0xc0) == 64))
        }
        IpAddr::V6(ip) => {
            !(ip.is_loopback()
                || ip.is_unspecified()
                // ::/96 (::a.b.c.d, adresse IPv4 « compatible », ancienne),
                // 64:ff9b::/96 (NAT64) et 2002::/16 (6to4) : une adresse IPv4
                // s'y cache, on refuse toute la plage.
                || ip.segments()[..6].iter().all(|&s| s == 0)
                || (ip.segments()[..6] == [0x64, 0xff9b, 0, 0, 0, 0])
                || ip.segments()[0] == 0x2002
                // fc00::/7 (adresses locales uniques) et fe80::/10 (lien local).
                || (ip.segments()[0] & 0xfe00) == 0xfc00
                || (ip.segments()[0] & 0xffc0) == 0xfe80
                || ip.to_ipv4_mapped().is_some_and(|v4| !is_public(IpAddr::V4(v4))))
        }
    }
}

/// Version affichable d'une URL de flux : le domaine seulement.
/// Le chemin et les paramètres, qui portent le jeton d'accès, sont masqués.
pub fn mask_url(url: &str) -> String {
    match Url::parse(url) {
        Ok(parsed) => format!(
            "{}://{}/…",
            parsed.scheme(),
            parsed.host_str().unwrap_or("?")
        ),
        Err(_) => "…".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn quatre_agendas_a_la_fois_et_chacun_une_fois() {
        let en_cours = Mutex::new((0, 0));
        let faits = Mutex::new(Vec::new());
        let (en_cours, faits) = (&en_cours, &faits);
        par_quatre((0..10).collect(), |n: i32| async move {
            {
                let mut e = en_cours.lock().unwrap();
                e.0 += 1;
                e.1 = e.1.max(e.0);
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
            en_cours.lock().unwrap().0 -= 1;
            faits.lock().unwrap().push(n);
        })
        .await;
        assert_eq!(en_cours.lock().unwrap().1, 4);
        let mut faits = faits.lock().unwrap().clone();
        faits.sort();
        assert_eq!(faits, (0..10).collect::<Vec<_>>());
    }

    #[test]
    fn url_https_publique_acceptee() {
        assert!(
            validate_url("https://campus.example.fr/pronote/ical/Edt.ics?icalsecurise=ABC").is_ok()
        );
        assert_eq!(
            validate_url("webcal://campus.example.fr/a.ics").unwrap(),
            "https://campus.example.fr/a.ics"
        );
    }

    #[test]
    fn webcal_en_majuscules_aussi() {
        assert_eq!(
            validate_url(" WebCal://campus.example.fr/a.ics?k=1 ").unwrap(),
            "https://campus.example.fr/a.ics?k=1"
        );
        assert!(validate_url("webcal://127.0.0.1/a.ics").is_err());
    }

    #[test]
    fn redirections_https_publiques_seulement() {
        let flux = "https://campus.example.fr/edt/a.ics?k=1";
        assert_eq!(
            redirection(flux, "/autre/b.ics").unwrap(),
            "https://campus.example.fr/autre/b.ics"
        );
        assert_eq!(
            redirection(flux, "https://cdn.example.org/b.ics").unwrap(),
            "https://cdn.example.org/b.ics"
        );
        for location in [
            "http://campus.example.fr/b.ics",
            "https://127.0.0.1/b.ics",
            "https://192.168.1.10/b.ics",
            "https://localhost/b.ics",
            "https://nas/b.ics",
            "https://[::1]/b.ics",
            "webcal://campus.example.fr/b.ics",
            "file:///etc/passwd",
        ] {
            let erreur = redirection(flux, location).expect_err(location);
            assert!(
                !erreur.contains("example") && !erreur.contains("k=1"),
                "{erreur}"
            );
        }
    }

    #[test]
    fn adresses_ipv6_deguisees_refusees() {
        for ip in [
            "::1.2.3.4",
            "::7f00:1",
            "64:ff9b::7f00:1",
            "64:ff9b::808:808",
            "2002:7f00:1::",
            "2002:c0a8:101::1",
            "::ffff:127.0.0.1",
            "fd00::1",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        assert!(is_public("2606:4700:4700::1111".parse().unwrap()));
        assert!(is_public("93.184.216.34".parse().unwrap()));
        assert!(!is_public("100.64.1.2".parse().unwrap()));
    }

    #[test]
    fn nom_avec_point_final_refuse() {
        for url in [
            "https://localhost./a.ics",
            "https://nas./a.ics",
            "https://proxmox.local./a.ics",
        ] {
            assert!(validate_url(url).is_err(), "{url}");
        }
    }

    /// Le résolveur juge l'adresse obtenue, pas le nom (adresses en dur : la
    /// recherche d'une adresse littérale ne sort pas sur le réseau).
    #[tokio::test]
    async fn le_resolveur_refuse_les_adresses_non_publiques() {
        for host in [
            "127.0.0.1",
            "10.0.0.5",
            "100.64.12.34",
            "192.168.1.1",
            "::1",
            "fd00::1",
        ] {
            assert!(resolve_public(host).await.is_err(), "{host}");
        }
        assert_eq!(
            resolve_public("93.184.216.34").await.unwrap(),
            vec!["93.184.216.34:0".parse::<SocketAddr>().unwrap()]
        );
    }

    #[test]
    fn url_locale_ou_non_chiffree_refusee() {
        for url in [
            "http://campus.example.fr/a.ics",
            "https://localhost/a.ics",
            "https://127.0.0.1/a.ics",
            "https://192.168.1.10/a.ics",
            "https://10.0.0.5/a.ics",
            "https://100.100.1.1/a.ics",
            "https://[::1]/a.ics",
            "https://[fd00::1]/a.ics",
            "https://nas/a.ics",
            "https://proxmox.local/a.ics",
            "file:///etc/passwd",
            "pas une url",
        ] {
            assert!(validate_url(url).is_err(), "{url} aurait dû être refusée");
        }
    }

    #[test]
    fn url_masquee_sans_jeton() {
        let masked =
            mask_url("https://campus.example.fr/pronote/ical/Edt.ics?icalsecurise=SECRET123");
        assert_eq!(masked, "https://campus.example.fr/…");
        assert!(!masked.contains("SECRET"));
    }
}
