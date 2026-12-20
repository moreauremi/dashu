//! Prénom, nom et photo donnés par Google ou Microsoft, pour pré-remplir le
//! profil (demande de Rémi du 20 déc. 2026).
//!
//! Une seule fois par compte (`profil_externe_le`, migration 0058), et
//! seulement s'il n'a encore ni prénom, ni nom, ni photo : à sa création, ou
//! à la première connexion qui suit. Rien de ce que la personne a saisi n'est
//! écrasé (conditions dans les UPDATE eux-mêmes), et ce qu'elle retire ne
//! revient pas.
//!
//! La photo ne bloque jamais la connexion : un échec est journalisé par son
//! code seul (jamais l'adresse ni le jeton), et le compte reste sans photo.
//! Elle passe par la même relecture que l'envoi des Réglages
//! (`settings::profile::normalize_avatar` : type lu dans le contenu, 2048 px
//! au plus, JPEG de 256 px sans métadonnées) ; l'adresse d'origine n'est pas
//! gardée.

use std::time::Duration;

use openidconnect::reqwest;
use url::Url;

/// Taille maximale d'une photo reçue : celle de l'envoi de photo des Réglages
/// (`DefaultBodyLimit` des routes à session, `lib.rs`).
pub(crate) const PHOTO_MAX: usize = 2 * 1024 * 1024;
/// Délai d'une photo : la connexion attend, il reste court.
const DELAI: Duration = Duration::from_secs(5);

/// L'adresse de photo de Google acceptée : `https`, port par défaut, sans
/// identifiant, sur un hôte `*.googleusercontent.com`. Sinon `None`.
pub(crate) fn url_google(brute: &str) -> Option<Url> {
    let url = Url::parse(brute).ok()?;
    let hote = url.host_str()?;
    (url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && hote.ends_with(".googleusercontent.com"))
    .then_some(url)
}

/// Jamais tenté, et le compte n'a encore ni prénom, ni nom, ni photo.
pub(crate) async fn a_completer(db: &sqlx::SqlitePool, user: i64) -> sqlx::Result<bool> {
    let vide: Option<bool> = sqlx::query_scalar(
        "SELECT profil_externe_le IS NULL AND first_name = '' AND last_name = '' AND avatar IS NULL
           FROM users WHERE id = ?",
    )
    .bind(user)
    .fetch_optional(db)
    .await?;
    Ok(vide.unwrap_or(false))
}

/// Télécharge une photo (sans suivre de redirection : le client des
/// fournisseurs n'en suit aucune) et la relit comme l'envoi des Réglages.
/// `Ok(None)` : pas de photo (404). `Err` : le code de l'échec.
pub(crate) async fn photo(
    http: &reqwest::Client,
    url: Url,
    jeton: Option<&str>,
) -> Result<Option<Vec<u8>>, &'static str> {
    let mut demande = http.get(url).timeout(DELAI);
    if let Some(jeton) = jeton {
        demande = demande.bearer_auth(jeton);
    }
    let mut reponse = demande.send().await.map_err(|_| "reseau")?;
    if reponse.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !reponse.status().is_success() {
        return Err("statut");
    }
    if reponse
        .content_length()
        .is_some_and(|n| n > PHOTO_MAX as u64)
    {
        return Err("trop_grosse");
    }
    let mut octets = Vec::new();
    while let Some(morceau) = reponse.chunk().await.map_err(|_| "reseau")? {
        if octets.len() + morceau.len() > PHOTO_MAX {
            return Err("trop_grosse");
        }
        octets.extend_from_slice(&morceau);
    }
    tokio::task::spawn_blocking(move || crate::settings::profile::normalize_avatar(&octets))
        .await
        .map_err(|_| "image")?
        .map(Some)
        .map_err(|_| "image")
}

/// [`photo`], avec l'échec journalisé et oublié.
pub(crate) async fn photo_ou_rien(
    http: &reqwest::Client,
    fournisseur: &'static str,
    url: Url,
    jeton: Option<&str>,
) -> Option<Vec<u8>> {
    photo(http, url, jeton).await.unwrap_or_else(|code| {
        tracing::warn!(fournisseur, code, "photo du fournisseur ignorée");
        None
    })
}

/// Pose le prénom et le nom si les deux sont vides, et la photo (déjà
/// relue par [`photo`]) s'il n'y en a pas. Un nom illisible est ignoré.
/// Marque la tentative, même si rien n'est venu : plus jamais d'autre.
pub(crate) async fn completer(
    db: &sqlx::SqlitePool,
    user: i64,
    prenom: Option<&str>,
    nom: Option<&str>,
    photo: Option<Vec<u8>>,
) -> sqlx::Result<()> {
    let propre = |n: Option<&str>| {
        n.and_then(|n| crate::settings::profile::clean(n).ok())
            .unwrap_or_default()
    };
    let (prenom, nom) = (propre(prenom), propre(nom));
    if !prenom.is_empty() || !nom.is_empty() {
        sqlx::query(
            "UPDATE users SET first_name = ?, last_name = ?
              WHERE id = ? AND first_name = '' AND last_name = ''",
        )
        .bind(&prenom)
        .bind(&nom)
        .bind(user)
        .execute(db)
        .await?;
    }
    if let Some(jpeg) = photo {
        sqlx::query(
            "UPDATE users SET avatar = ?, avatar_version = avatar_version + 1
              WHERE id = ? AND avatar IS NULL",
        )
        .bind(jpeg)
        .bind(user)
        .execute(db)
        .await?;
    }
    sqlx::query(
        "UPDATE users SET profil_externe_le = ? WHERE id = ? AND profil_externe_le IS NULL",
    )
    .bind(crate::time::now())
    .bind(user)
    .execute(db)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::http::{StatusCode, header};
    use axum::response::IntoResponse;
    use axum::routing::get;

    #[test]
    fn seules_les_adresses_de_google_passent() {
        assert!(url_google("https://lh3.googleusercontent.com/a/photo=s96-c").is_some());
        for faux in [
            "http://lh3.googleusercontent.com/a/x",
            "https://googleusercontent.com/a/x",
            "https://lh3.googleusercontent.com.pirate.test/a/x",
            "https://pirate.test/lh3.googleusercontent.com/x",
            "https://x@lh3.googleusercontent.com/a/x",
            "https://lh3.googleusercontent.com:8443/a/x",
            "https://127.0.0.1/a/x",
            "file:///etc/passwd",
            "pas une adresse",
        ] {
            assert!(url_google(faux).is_none(), "{faux}");
        }
    }

    fn png(cote: u32) -> Vec<u8> {
        let mut out = Vec::new();
        image::RgbImage::from_pixel(cote, cote, image::Rgb([200, 30, 30]))
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    /// Un serveur local : `/png`, `/grosse`, `/html`, `/absente`, `/ailleurs`.
    async fn serveur() -> String {
        let app = Router::new()
            .route("/png", get(|| async { png(64) }))
            .route("/grosse", get(|| async { vec![0u8; PHOTO_MAX + 1] }))
            .route(
                "/html",
                get(|| async { ([(header::CONTENT_TYPE, "image/png")], "<html>pas une image") }),
            )
            .route("/absente", get(|| async { StatusCode::NOT_FOUND }))
            .route(
                "/ailleurs",
                get(|| async { (StatusCode::FOUND, [(header::LOCATION, "/png")]).into_response() }),
            );
        let ecoute = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", ecoute.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(ecoute, app).await.unwrap() });
        base
    }

    #[tokio::test]
    async fn la_photo_est_relue_ou_ignoree() {
        let base = serveur().await;
        let http = reqwest::ClientBuilder::new()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let url = |chemin: &str| Url::parse(&format!("{base}{chemin}")).unwrap();
        let jpeg = photo(&http, url("/png"), None).await.unwrap().unwrap();
        let relue = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((relue.width(), relue.height()), (256, 256));
        assert_eq!(
            image::guess_format(&jpeg).unwrap(),
            image::ImageFormat::Jpeg
        );
        assert_eq!(photo(&http, url("/absente"), None).await, Ok(None));
        assert_eq!(photo(&http, url("/grosse"), None).await, Err("trop_grosse"));
        assert_eq!(photo(&http, url("/html"), None).await, Err("image"));
        assert_eq!(photo(&http, url("/ailleurs"), None).await, Err("statut"));
    }

    #[tokio::test]
    async fn rien_de_saisi_n_est_ecrase() {
        let path =
            std::env::temp_dir().join(format!("dashu-profil-externe-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = crate::db::connect(&format!("sqlite://{}", path.display()))
            .await
            .unwrap();
        for sql in [
            "INSERT INTO users (id, email, created_at) VALUES (1, 'vide@example.test', 0)",
            "INSERT INTO users (id, email, created_at, first_name) VALUES (2, 'nom@example.test', 0, 'Choisi')",
            "INSERT INTO users (id, email, created_at, avatar) VALUES (3, 'photo@example.test', 0, x'00')",
        ] {
            sqlx::query(sql).execute(&db).await.unwrap();
        }
        assert!(a_completer(&db, 1).await.unwrap());
        assert!(!a_completer(&db, 2).await.unwrap());
        assert!(!a_completer(&db, 3).await.unwrap());
        assert!(!a_completer(&db, 99).await.unwrap());

        let jpeg = || Some(vec![1, 2, 3]);
        for id in [1, 2, 3] {
            completer(&db, id, Some("  Léa "), Some("Martin\u{0}"), jpeg())
                .await
                .unwrap();
        }
        let ligne = |id: i64| {
            sqlx::query_as::<_, (String, String, Option<Vec<u8>>)>(
                "SELECT first_name, last_name, avatar FROM users WHERE id = ?",
            )
            .bind(id)
            .fetch_one(&db)
        };
        // Nom illisible (caractère de contrôle) : ignoré, le prénom passe.
        assert_eq!(
            ligne(1).await.unwrap(),
            ("Léa".into(), String::new(), Some(vec![1, 2, 3]))
        );
        // Prénom saisi : gardé ; la photo, absente, est posée.
        assert_eq!(
            ligne(2).await.unwrap(),
            ("Choisi".into(), String::new(), Some(vec![1, 2, 3]))
        );
        // Photo déjà là : gardée ; les noms, vides, sont posés.
        assert_eq!(
            ligne(3).await.unwrap(),
            ("Léa".into(), String::new(), Some(vec![0]))
        );
        // Tentative marquée : vidé ensuite, le compte n'est plus complété.
        sqlx::query("UPDATE users SET first_name = '', last_name = '', avatar = NULL")
            .execute(&db)
            .await
            .unwrap();
        for id in [1, 2, 3] {
            assert!(!a_completer(&db, id).await.unwrap(), "{id}");
        }
        db.close().await;
        let _ = std::fs::remove_file(&path);
    }
}
