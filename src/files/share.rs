//! Partage d'un fichier par lien temporaire (SPEC v2, « Partage par lien »).
//!
//! * Le lien contient 32 octets aléatoires ; seule leur empreinte SHA-256 est
//!   en base. Le lien entier ne s'affiche qu'une fois, à sa création.
//! * Valable 1 heure, 1 jour ou 7 jours ; révocable à tout moment depuis
//!   l'aperçu du fichier. Seul un fichier rangé se partage (pas un fichier
//!   de l'onglet Outils).
//! * La page publique `/s/<jeton>` ne montre que le nom et la taille, et
//!   télécharge le fichier (jamais affiché). Elle est limitée en nombre de
//!   requêtes, comme la connexion. Lien expiré, révoqué ou inconnu : la même
//!   page « lien invalide », sans dire lequel des trois.

use std::collections::HashSet;

use askama::Template;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tower_governor::GovernorError;

use crate::AppState;
use crate::auth::session::Ctx;
use crate::time;
use crate::verrou::{self, Element};
use crate::web::{self, AppError, AppResult};

/// Durées proposées : (valeur du formulaire, secondes, libellé).
const DURATIONS: [(&str, i64, &str); 3] = [
    ("1h", 3600, "1 heure"),
    ("1j", 24 * 3600, "1 jour"),
    ("7j", 7 * 24 * 3600, "7 jours"),
];

/// Un lien encore valable, dans l'aperçu du fichier.
pub struct LinkRow {
    pub id: i64,
    /// « expire dans 23 h »
    pub expires: String,
    /// « créé il y a 5 min »
    pub created: String,
    /// Le lien ne marche plus : son auteur n'a plus accès à l'espace du
    /// fichier (fichier rangé ailleurs, membre parti). La page publique le
    /// refuse ; on le dit au lieu de le montrer comme valable.
    pub broken: bool,
}

#[derive(Template)]
#[template(path = "files/_share.html")]
pub(crate) struct ShareFragment {
    pub id: i64,
    /// En lecture seule pour ce compte : il ne crée pas de lien, et ne voit que
    /// les siens, pour les couper.
    pub ferme: bool,
    pub links: Vec<LinkRow>,
    /// Le lien qui vient d'être créé, en entier : affiché une seule fois.
    pub new_link: Option<String>,
    /// Sa durée, pour le message : « 1 jour ».
    pub new_for: &'static str,
    pub durations: [(&'static str, i64, &'static str); 3],
}

impl ShareFragment {
    pub(crate) async fn load(db: &SqlitePool, user: i64, id: i64) -> AppResult<Self> {
        let now = time::now();
        let ferme = verrou::fichiers(db, user, &[id])
            .await?
            .get(&id)
            .is_some_and(|etat| etat.ferme);
        let links = sqlx::query!(
            r#"SELECT l.id AS "id!", l.expires_at, l.created_at,
                      f.space_id NOT IN (SELECT space_id FROM space_access WHERE user_id = l.user_id) AS "broken!: bool"
               FROM share_links l
               JOIN files f ON f.id = l.file_id
               WHERE l.file_id = ?2 AND l.revoked_at IS NULL AND l.expires_at > ?3
                 AND f.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
                 AND (NOT ?4 OR l.user_id = ?1)
               ORDER BY l.created_at DESC, l.id DESC"#,
            user,
            id,
            now,
            ferme
        )
        .fetch_all(db)
        .await?
        .into_iter()
        .map(|row| LinkRow {
            id: row.id,
            expires: format!(
                "expire dans {}",
                crate::tools::time_left(row.expires_at, now)
            ),
            created: format!("créé {}", time::ago(row.created_at, now)),
            broken: row.broken,
        })
        .collect();
        Ok(Self {
            id,
            ferme,
            links,
            new_link: None,
            new_for: "",
            durations: DURATIONS,
        })
    }
}

impl ShareFragment {
    /// Le bloc que l'aperçu propose pour ce fichier ; `None` : pas de bloc. Rien pour un
    /// fichier de Temporaire ni venu du téléchargeur de liens ; en lecture seule pour ce
    /// compte, seulement s'il lui reste un lien à couper.
    pub(crate) async fn pour(
        db: &SqlitePool,
        user: i64,
        id: i64,
        fichier: &super::acces::Fichier,
    ) -> AppResult<Option<Self>> {
        if fichier.expires_at.is_some() || fichier.from_link {
            return Ok(None);
        }
        let partage = Self::load(db, user, id).await?;
        Ok((!partage.ferme || !partage.links.is_empty()).then_some(partage))
    }
}

/// `GET /files/{id}/share` : le bloc de l'aperçu, pour la fenêtre « Partager… » du menu
/// « … » d'une ligne de la liste. Les mêmes droits que l'aperçu ; ce que la liste ne sait
/// pas (fichier venu du téléchargeur de liens) est dit dans la fenêtre.
pub async fn bloc(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let fichier = super::acces::voir(&state.db, ctx.user.id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    // Le titre de la fenêtre commune (layout.html, `aria-labelledby`).
    let titre = format!(
        r#"<p class="pop-dialog-title" id="picker-title">Partager « {} »</p>"#,
        crate::web::escape(&fichier.name)
    );
    if fichier.from_link && fichier.expires_at.is_none() {
        return Ok(Html(format!(
            r#"{titre}<p class="muted" role="status">{FROM_LINK}</p>"#
        ))
        .into_response());
    }
    let partage = ShareFragment::pour(&state.db, ctx.user.id, id, &fichier)
        .await?
        .ok_or(AppError::NotFound)?;
    let note = match super::share_note(&fichier.mime) {
        Some(note) if !partage.ferme => format!(r#"<p class="share-note">{note}</p>"#),
        _ => String::new(),
    };
    let bloc = partage.render().map_err(|e| AppError::Internal(e.into()))?;
    Ok(Html(titre + &note + &bloc).into_response())
}

/// Empreinte d'un jeton, telle qu'elle est en base.
fn hash(token: &str) -> String {
    super::to_hex(&Sha256::digest(token.as_bytes()))
}

/// 404 si le fichier n'est pas au compte, ou pas encore rangé (onglet Outils).
/// Dans l'espace d'un compte d'organisation, seuls l'auteur du fichier et le
/// propriétaire de l'espace le publient par lien : pas un autre membre.
async fn ensure_shareable(db: &SqlitePool, user: i64, id: i64) -> AppResult<()> {
    sqlx::query_scalar!(
        r#"SELECT f.id AS "id!" FROM files f
           JOIN spaces s ON s.id = f.space_id JOIN users o ON o.id = s.user_id
           WHERE f.id = ?1 AND f.expires_at IS NULL
             AND f.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?2)
             AND (o.organisation_id IS NULL OR f.user_id = ?2 OR s.user_id = ?2)"#,
        id,
        user
    )
    .fetch_optional(db)
    .await?
    .map(|_| ())
    .ok_or(AppError::NotFound)
}

#[derive(Deserialize)]
pub struct CreateForm {
    duree: String,
}

/// `POST /files/{id}/share` : crée un lien. Répond par le bloc « Partager »,
/// qui montre le lien entier cette fois-ci seulement.
pub async fn create(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<CreateForm>,
) -> AppResult<Response> {
    let user = ctx.user.id;
    let created = create_link(&state, user, id, &form.duree).await?;
    let mut fragment = ShareFragment::load(&state.db, user, id).await?;
    fragment.new_link = Some(created.url);
    fragment.new_for = created.label;
    Ok(web::html(fragment))
}

/// Un lien tout juste créé : son adresse entière, montrée une seule fois.
pub(crate) struct NewLink {
    pub id: i64,
    pub url: String,
    pub label: &'static str,
    pub expires_at: i64,
}

/// Refus de partager un fichier venu du téléchargeur de liens.
pub(crate) const FROM_LINK: &str =
    "Un fichier venu du téléchargeur de liens ne se partage pas par lien.";

/// Crée un lien vers un fichier rangé et accessible (404 sinon), pour une
/// durée de `DURATIONS` (`1h`, `1j`, `7j`). Aussi pour l'API.
pub(crate) async fn create_link(
    state: &AppState,
    user: i64,
    id: i64,
    duration: &str,
) -> AppResult<NewLink> {
    ensure_shareable(&state.db, user, id).await?;
    // Un fichier venu du téléchargeur de liens ne se partage jamais par lien
    // (SPEC v2, « Outils : téléchargeur de liens »), ni ses conversions.
    let from_link = sqlx::query_scalar!(
        r#"SELECT from_link AS "from_link!: bool" FROM files WHERE id = ?"#,
        id
    )
    .fetch_one(&state.db)
    .await?;
    if from_link {
        return Err(AppError::BadRequest(FROM_LINK.into()));
    }
    let (_, seconds, label) = DURATIONS
        .iter()
        .find(|(key, _, _)| *key == duration)
        .copied()
        .ok_or_else(|| AppError::BadRequest("Durée inconnue : 1h, 1j ou 7j.".into()))?;
    let token = web::csrf::random_token();
    let token_hash = hash(&token);
    let now = time::now();
    let expires_at = now + seconds;
    let mut tx = verrou::ecrire(&state.db, user, Element::Fichier(id)).await?;
    let link = sqlx::query!(
        "INSERT INTO share_links (user_id, file_id, token_hash, expires_at, created_at) VALUES (?, ?, ?, ?, ?)",
        user,
        id,
        token_hash,
        expires_at,
        now
    )
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    tx.commit().await?;
    Ok(NewLink {
        id: link,
        url: format!("{}/s/{token}", state.config.base_url.trim_end_matches('/')),
        label,
        expires_at,
    })
}

/// Révoque un lien d'un fichier accessible (404 sinon). Qui a créé un lien peut
/// toujours le couper, même quand le fichier est passé en lecture seule. Aussi
/// pour l'API.
pub(crate) async fn revoke_link(db: &SqlitePool, user: i64, id: i64, link: i64) -> AppResult<()> {
    let now = time::now();
    let mut tx = super::quota::begin(db).await?;
    let a_lui: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM share_links WHERE id = ? AND file_id = ? AND user_id = ?)",
    )
    .bind(link)
    .bind(id)
    .bind(user)
    .fetch_one(&mut *tx)
    .await?;
    if !a_lui {
        verrou::verifier(&mut *tx, user, Element::Fichier(id)).await?;
    }
    let revoked = sqlx::query!(
        "UPDATE share_links SET revoked_at = ?1 WHERE id = ?2 AND file_id = ?3 AND revoked_at IS NULL
           AND file_id IN (SELECT id FROM files WHERE expires_at IS NULL
                           AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?4))",
        now,
        link,
        id,
        user
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if revoked == 0 {
        return Err(AppError::NotFound);
    }
    tx.commit().await?;
    Ok(())
}

/// `POST /files/{id}/share/{link}/revoke` : le lien ne marche plus, tout de suite.
pub async fn revoke(
    ctx: Ctx,
    State(state): State<AppState>,
    Path((id, link)): Path<(i64, i64)>,
) -> AppResult<Response> {
    let user = ctx.user.id;
    revoke_link(&state.db, user, id, link).await?;
    Ok(web::html(ShareFragment::load(&state.db, user, id).await?))
}

/// Liens encore valables d'un fichier que leur auteur ne peut plus servir
/// (il n'a pas accès à l'espace du fichier) : un déplacement le dit.
pub(crate) async fn broken_links(db: &SqlitePool, file: i64) -> AppResult<i64> {
    let now = time::now();
    Ok(sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!: i64" FROM share_links l JOIN files f ON f.id = l.file_id
           WHERE l.file_id = ?1 AND l.revoked_at IS NULL AND l.expires_at > ?2
             AND f.space_id NOT IN (SELECT space_id FROM space_access WHERE user_id = l.user_id)"#,
        file,
        now
    )
    .fetch_one(db)
    .await?)
}

/// Les fichiers accessibles au compte (les siens et ceux de ses espaces) qui ont un lien valable (repère dans la liste).
pub(crate) async fn shared_files(db: &SqlitePool, user: i64) -> AppResult<HashSet<i64>> {
    let now = time::now();
    Ok(sqlx::query_scalar!(
        r#"SELECT DISTINCT l.file_id AS "file_id!" FROM share_links l
           JOIN files f ON f.id = l.file_id
           WHERE f.space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)
             AND l.revoked_at IS NULL AND l.expires_at > ?2
             AND f.space_id IN (SELECT space_id FROM space_access WHERE user_id = l.user_id)"#,
        user,
        now
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .collect())
}

// ---------------------------------------------------------------------
// Page publique
// ---------------------------------------------------------------------

/// Le fichier d'un jeton, si le lien est valable : bon format, connu, ni
/// expiré ni révoqué, fichier toujours là et rangé.
async fn lookup(db: &SqlitePool, token: &str) -> AppResult<Option<super::acces::Partage>> {
    if !super::is_token(token) {
        return Ok(None);
    }
    Ok(super::acces::par_lien(db, &hash(token), time::now()).await?)
}

#[derive(Template)]
#[template(path = "share/page.html")]
struct PublicPage {
    /// `None` : lien invalide (expiré, révoqué ou inconnu, sans distinction).
    file: Option<PublicFile>,
    token: String,
}

struct PublicFile {
    name: String,
    size: String,
    /// « jusqu'au 16 novembre à 14:05 »
    until: String,
}

/// `GET /s/{token}` : la page du lien, sans connexion.
pub async fn page(State(state): State<AppState>, Path(token): Path<String>) -> AppResult<Response> {
    let shared = match state.config.files {
        Some(_) => lookup(&state.db, &token).await?,
        None => None,
    };
    let valid = shared.is_some();
    let page = PublicPage {
        file: shared.map(|s| PublicFile {
            size: super::human_size(s.size),
            until: format!(
                "jusqu'au {} à {}",
                time::day_month(time::paris_date(s.expires_at)),
                time::hm(s.expires_at)
            ),
            name: s.name,
        }),
        token: if valid { token } else { String::new() },
    };
    let mut response = web::html(page);
    if !valid {
        *response.status_mut() = StatusCode::NOT_FOUND;
    }
    // La page d'un lien n'a rien à faire dans un moteur de recherche.
    response.headers_mut().insert(
        "x-robots-tag",
        HeaderValue::from_static("noindex, nofollow"),
    );
    Ok(response)
}

/// `GET /s/{token}/fichier` : le téléchargement, comme celui de l'app.
pub async fn download(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> AppResult<Response> {
    let files = state.config.files.as_ref().ok_or(AppError::NotFound)?;
    let shared = lookup(&state.db, &token).await?.ok_or(AppError::NotFound)?;
    let mut response =
        super::attachment_response(files, &shared.name, shared.size, &shared.contenu).await?;
    response.headers_mut().insert(
        "x-robots-tag",
        HeaderValue::from_static("noindex, nofollow"),
    );
    Ok(response)
}

/// Réponse 429 d'un lien trop sollicité : le middleware des pages d'erreur
/// la met en forme.
pub fn too_many_requests(error: GovernorError) -> Response {
    let message = match error {
        GovernorError::TooManyRequests { wait_time, .. } => {
            // Arrondi à la seconde du dessous : sans le « + 1 », « 0 seconde ».
            format!(
                "Trop de demandes sur ce lien. Réessaie dans {}.",
                crate::auth::ratelimit::secondes(wait_time + 1)
            )
        }
        _ => "Trop de demandes sur ce lien. Réessaie dans une minute.".to_string(),
    };
    let status = StatusCode::TOO_MANY_REQUESTS;
    let mut response = (status, message.clone()).into_response();
    response
        .extensions_mut()
        .insert(web::error::ErrorInfo { status, message });
    response
}
