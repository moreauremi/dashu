//! « Donner accès à cette conversation » (SPEC, « Messagerie ») : l'auteur d'un
//! message ouvre une note ou un fichier, en lecture, à qui peut lire ce message.
//!
//! LA règle est [`regle`], relue à chaque ouverture. Elle ne sert qu'aux deux
//! portes `files::acces::par_message` et `notes::par_message`, donc aux cartes
//! et aux pages `/messages/acces/…` : partout ailleurs, l'élément reste fermé.

use askama::Template;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use sqlx::{Sqlite, SqliteExecutor, SqlitePool, Transaction};

use super::cartes::Cible;
use super::{REFUS, accord, change, ecriture_ouverte, freiner, message_lisible, refus};
use crate::AppState;
use crate::api::ApiResult;
use crate::api::messagerie::Corps;
use crate::auth::session::{Ctx, Shell};
use crate::verrou::Element;
use crate::web::{self, AppError, AppResult, see_other};
use crate::{files, notes, time};

fn colonne(element: Element) -> &'static str {
    match element {
        Element::Note(_) => "note_id",
        Element::Fichier(_) => "file_id",
    }
}

/// `compte` (une expression SQL) voit l'élément `e` et en est l'auteur ou le
/// propriétaire de son espace : lui seul donne accès, lui seul retire tout.
fn a_lui(compte: &str) -> String {
    format!(
        "(e.space_id IN (SELECT space_id FROM space_access WHERE user_id = {compte})
          AND (e.user_id = {compte}
               OR EXISTS (SELECT 1 FROM spaces chez
                           WHERE chez.id = e.space_id AND chez.user_id = {compte})))"
    )
}

/// [`a_lui`], et l'élément se donne : ni un fichier de Temporaire, ni un fichier
/// venu du téléchargeur, comme pour un lien de partage.
fn donnable(compte: &str, element: Element) -> String {
    let a_lui = a_lui(compte);
    match element {
        Element::Note(_) => a_lui,
        Element::Fichier(_) => format!("({a_lui} AND e.expires_at IS NULL AND e.from_link = 0)"),
    }
}

/// La règle de lecture, en SQL : le compte `?1` lit l'élément `e` (une ligne de
/// `notes` ou de `files`) par un message. `None` : sa messagerie est fermée.
///
/// Un message où il est donné, que `?1` peut lire (membre actif, arrivé avant
/// lui, même école), dont l'auteur est toujours membre actif, arrivé avant lui,
/// ni suspendu ni sans accord, sans blocage entre les deux, et qui pourrait
/// encore donner l'élément.
pub(crate) async fn regle(
    state: &AppState,
    lecteur: i64,
    element: Element,
) -> AppResult<Option<String>> {
    match super::moi(state, lecteur).await {
        Ok(_) => {}
        Err(AppError::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    }
    Ok(Some(format!(
        "EXISTS (SELECT 1 FROM message_acces x
           JOIN messages g ON g.id = x.message_id AND g.supprime_at IS NULL AND g.evenement IS NULL
           JOIN conversations c ON c.id = g.conversation_id
            AND c.organisation_id IS (SELECT organisation_id FROM users WHERE id = ?1)
           JOIN conversation_membres lit ON lit.conversation_id = c.id AND lit.user_id = ?1
            AND lit.etat = 'actif' AND lit.depuis_id < g.id
           JOIN conversation_membres ecrit ON ecrit.conversation_id = c.id
            AND ecrit.user_id = g.auteur_id AND ecrit.etat = 'actif' AND ecrit.depuis_id < g.id
           JOIN users u ON u.id = g.auteur_id AND u.suspended_at IS NULL AND {accord}
          WHERE x.{colonne} = e.id
            AND NOT EXISTS (SELECT 1 FROM blocages_mutuels
                             WHERE user_id = ?1 AND autre_id = g.auteur_id)
            AND {donnable})",
        accord = accord::donne(state),
        colonne = colonne(element),
        donnable = donnable("g.auteur_id", element),
    )))
}

/// `condition` (sur l'élément `e`) est vraie pour le compte `?1`.
async fn est(
    db: impl SqliteExecutor<'_>,
    compte: i64,
    element: Element,
    condition: &str,
) -> sqlx::Result<bool> {
    let (sql, id) = match element {
        Element::Note(id) => (
            format!("SELECT EXISTS (SELECT 1 FROM notes e WHERE e.id = ?2 AND {condition})"),
            id,
        ),
        Element::Fichier(id) => (
            format!("SELECT EXISTS (SELECT 1 FROM files e WHERE e.id = ?2 AND {condition})"),
            id,
        ),
    };
    sqlx::query_scalar(&sql)
        .bind(compte)
        .bind(id)
        .fetch_one(db)
        .await
}

/// Le compte peut-il donner accès à cet élément ?
pub(super) async fn peut_donner(
    db: impl SqliteExecutor<'_>,
    compte: i64,
    element: Element,
) -> sqlx::Result<bool> {
    est(db, compte, element, &donnable("?1", element)).await
}

/// Le chemin court de l'élément, celui de sa carte.
fn chemin(element: Element) -> String {
    match element {
        Element::Note(id) => format!("/notes/{id}"),
        Element::Fichier(id) => format!("/files/{id}"),
    }
}

/// La note ou le fichier d'un lien, tel que l'écran en fait une carte (ni « ? »
/// ni « # »).
fn element(lien: &str, base: &str) -> Option<Element> {
    if lien.contains(['?', '#']) {
        return None;
    }
    Cible::lire(lien, base)?.element()
}

/// Les notes et les fichiers dont le texte d'un message porte le lien : les
/// mêmes adresses que l'écran (`LIEN`, frontend/js/messages.js).
fn elements(texte: &str, base: &str) -> Vec<Element> {
    texte
        .split(|c: char| c.is_whitespace() || "<>\"'".contains(c))
        .filter_map(|mot| {
            let debut = [mot.find("http://"), mot.find("https://")]
                .into_iter()
                .flatten()
                .min()?;
            // Une adresse entière, jamais un chemin seul.
            element(mot[debut..].strip_prefix(base)?, "")
        })
        .collect()
}

/// Après une modification : l'accès d'un lien qui n'est plus dans le message
/// est effacé, dans la transaction qui change le texte.
pub(super) async fn garder_les_liens(
    tx: &mut Transaction<'_, Sqlite>,
    message: i64,
    texte: &str,
    base: &str,
) -> sqlx::Result<()> {
    let gardes = elements(texte, base);
    let donnes: Vec<(i64, Option<i64>, Option<i64>)> =
        sqlx::query_as("SELECT id, note_id, file_id FROM message_acces WHERE message_id = ?")
            .bind(message)
            .fetch_all(&mut **tx)
            .await?;
    for (id, note, fichier) in donnes {
        let element = note.map(Element::Note).or(fichier.map(Element::Fichier));
        if element.is_none_or(|e| !gardes.contains(&e)) {
            sqlx::query("DELETE FROM message_acces WHERE id = ?")
                .bind(id)
                .execute(&mut **tx)
                .await?;
        }
    }
    Ok(())
}

/// Le message disparaît, ses accès avec lui, dans la même transaction.
pub(super) async fn effacer(tx: &mut Transaction<'_, Sqlite>, message: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM message_acces WHERE message_id = ?")
        .bind(message)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// Les accès donnés dans le message `m`, en SQL : leurs chemins courts, séparés
/// par une espace ; `NULL` s'il n'y en a pas.
pub(super) const DONNES: &str = "(SELECT group_concat(
        CASE WHEN x.note_id IS NULL THEN '/files/' || x.file_id ELSE '/notes/' || x.note_id END, ' ' ORDER BY x.id)
       FROM message_acces x WHERE x.message_id = m.id)";

// ---------------------------------------------------------------------
// Donner, voir, retirer
// ---------------------------------------------------------------------

#[derive(Deserialize)]
pub(super) struct Lien {
    /// `/notes/12` ou `/files/3`, ou l'adresse entière du message.
    link: String,
}

/// `POST /messages/api/messages/{id}/access` : l'auteur du message donne accès
/// à une note ou à un fichier dont ce message porte le lien. Tout refus de
/// droit : 404.
pub(super) async fn donner(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    corps: Corps<Lien>,
) -> ApiResult<StatusCode> {
    let Json(corps) = corps?;
    let user = ctx.user.id;
    let (conversation, a) = message_lisible(&state, user, id).await?;
    freiner(&state, user)?;
    let element = element(&corps.link, &state.config.base_url).ok_or(AppError::NotFound)?;
    if eteint(&ctx, element) {
        return Err(AppError::NotFound.into());
    }
    // Le verrou d'écriture d'entrée : le texte lu est encore celui du message.
    let mut tx = files::quota::begin(&state.db).await?;
    let texte: Option<String> = sqlx::query_scalar(
        "SELECT corps FROM messages WHERE id = ? AND auteur_id = ? AND supprime_at IS NULL",
    )
    .bind(id)
    .bind(user)
    .fetch_optional(&mut *tx)
    .await?;
    let dans_le_message =
        texte.is_some_and(|t| elements(&t, &state.config.base_url).contains(&element));
    if !dans_le_message || !peut_donner(&mut *tx, user, element).await? {
        return Err(AppError::NotFound.into());
    }
    if !ecriture_ouverte(&mut *tx, &state, user, conversation, &a).await? {
        return Err(refus(REFUS).into());
    }
    let (note, fichier) = match element {
        Element::Note(id) => (Some(id), None),
        Element::Fichier(id) => (None, Some(id)),
    };
    sqlx::query(
        "INSERT INTO message_acces (message_id, note_id, file_id, created_at) VALUES (?, ?, ?, ?)
         ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(note)
    .bind(fichier)
    .bind(time::now())
    .execute(&mut *tx)
    .await?;
    tx.commit().await.map_err(AppError::from)?;
    prevenir(&state, vec![id]).await;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /messages/api/messages/{id}/access/remove` : l'auteur du message
/// retire cet accès, même en compte lecture seule, sorti du groupe ou Messages
/// fermé. Déjà retiré : même réponse.
pub(super) async fn retirer(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    corps: Corps<Lien>,
) -> ApiResult<StatusCode> {
    let Json(corps) = corps?;
    let element = element(&corps.link, &state.config.base_url).ok_or(AppError::NotFound)?;
    let mien: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM messages WHERE id = ? AND auteur_id = ?)")
            .bind(id)
            .bind(ctx.user.id)
            .fetch_one(&state.db)
            .await?;
    if !mien {
        return Err(AppError::NotFound.into());
    }
    let retires = sqlx::query_scalar(&format!(
        "DELETE FROM message_acces WHERE {} = ? AND message_id = ? RETURNING message_id",
        colonne(element)
    ))
    .bind(numero(element))
    .bind(id)
    .fetch_all(&state.db)
    .await?;
    prevenir(&state, retires).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
pub(super) struct Donnes {
    given: Vec<DonnesDUnMessage>,
}

#[derive(Serialize)]
struct DonnesDUnMessage {
    message: i64,
    /// Chemins courts, comme dans les cartes : `/notes/12`.
    links: Vec<String>,
}

/// `GET /messages/api/conversations/{id}/access` : les accès que le compte a
/// donnés dans cette conversation. Ceux des autres n'y sont pas.
pub(super) async fn donnes(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<Donnes>> {
    super::acces(&state, ctx.user.id, id).await?;
    let lignes: Vec<(i64, String)> = sqlx::query_as(&format!(
        "SELECT m.id, {DONNES} FROM messages m
          WHERE m.conversation_id = ? AND m.auteur_id = ?
            AND m.id IN (SELECT message_id FROM message_acces) ORDER BY m.id"
    ))
    .bind(id)
    .bind(ctx.user.id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(Donnes {
        given: lignes
            .into_iter()
            .map(|(message, liens)| DonnesDUnMessage {
                message,
                links: liens.split(' ').map(str::to_owned).collect(),
            })
            .collect(),
    }))
}

fn numero(element: Element) -> i64 {
    match element {
        Element::Note(id) | Element::Fichier(id) => id,
    }
}

/// Les pages ouvertes relisent les cartes de ces messages. L'accès est déjà
/// donné ou retiré en base : un échec se journalise, sans changer la réponse ni
/// arrêter les messages suivants.
async fn prevenir(state: &AppState, messages: Vec<i64>) {
    for id in messages {
        if let Err(error) = rediffuser(state, id).await {
            tracing::warn!("messagerie : accès changé, message {id} non rediffusé ({error:?})");
        }
    }
}

async fn rediffuser(state: &AppState, id: i64) -> AppResult<()> {
    let conversation: i64 = sqlx::query_scalar("SELECT conversation_id FROM messages WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await?;
    change(state, conversation, id, 0).await?;
    Ok(())
}

/// 404 si l'élément n'est pas à ce compte (son auteur, ou le propriétaire de
/// l'espace) : lui seul voit combien de messages l'ouvrent, et retire tout.
async fn exiger_a_lui(db: &SqlitePool, compte: i64, element: Element) -> AppResult<()> {
    if est(db, compte, element, &a_lui("?1")).await? {
        Ok(())
    } else {
        Err(AppError::NotFound)
    }
}

#[derive(Serialize)]
struct Nombre {
    count: i64,
}

/// « Ouvert dans N messages » : ni la conversation, ni qui a écrit.
async fn compter(ctx: Ctx, state: AppState, element: Element) -> AppResult<Response> {
    exiger_a_lui(&state.db, ctx.user.id, element).await?;
    let count = sqlx::query_scalar(&format!(
        "SELECT count(*) FROM message_acces x JOIN messages m ON m.id = x.message_id
          WHERE x.{} = ? AND m.auteur_id IS NOT NULL",
        colonne(element)
    ))
    .bind(numero(element))
    .fetch_one(&state.db)
    .await?;
    Ok(Json(Nombre { count }).into_response())
}

/// « Tout retirer », puis retour à la page de l'élément.
async fn tout_retirer(ctx: Ctx, state: AppState, element: Element) -> AppResult<Response> {
    exiger_a_lui(&state.db, ctx.user.id, element).await?;
    let retires = sqlx::query_scalar(&format!(
        "DELETE FROM message_acces WHERE {} = ? RETURNING message_id",
        colonne(element)
    ))
    .bind(numero(element))
    .fetch_all(&state.db)
    .await?;
    prevenir(&state, retires).await;
    Ok(see_other(&chemin(element)))
}

/// `GET /messages/acces/files/{id}/messages`
pub async fn compter_fichier(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Response {
    sans_trace(compter(ctx, state, Element::Fichier(id)).await)
}

/// `GET /messages/acces/notes/{id}/messages`
pub async fn compter_note(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Response {
    sans_trace(compter(ctx, state, Element::Note(id)).await)
}

/// `POST /messages/acces/files/{id}/retirer`
pub async fn retirer_fichier(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Response {
    sans_trace(tout_retirer(ctx, state, Element::Fichier(id)).await)
}

/// `POST /messages/acces/notes/{id}/retirer`
pub async fn retirer_note(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Response {
    sans_trace(tout_retirer(ctx, state, Element::Note(id)).await)
}

// ---------------------------------------------------------------------
// Lire
// ---------------------------------------------------------------------

/// Outil éteint chez ce compte : ses éléments sont introuvables, ici aussi.
fn eteint(ctx: &Ctx, element: Element) -> bool {
    ctx.tools.is_cut(match element {
        Element::Note(_) => "notes",
        Element::Fichier(_) => "files",
    })
}

/// Un accès se retire : rien n'en reste dans le navigateur, refus compris.
fn sans_trace(reponse: AppResult<Response>) -> Response {
    let mut reponse = reponse.into_response();
    reponse.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    reponse
}

/// Une note ou un fichier donné, en lecture seule. L'habillage : lot suivant.
#[derive(Template)]
#[template(path = "messages/acces.html")]
struct Page {
    shell: Shell,
    nom: String,
    /// Type et taille d'un fichier ; vide pour une note.
    detail: String,
    /// Adresse des routes du fichier ; vide pour une note.
    fichier: String,
    image: bool,
    /// Le texte d'une note, déjà nettoyé.
    texte_html: String,
}

async fn fichier_donne(ctx: &Ctx, state: &AppState, id: i64) -> AppResult<files::Donne> {
    if eteint(ctx, Element::Fichier(id)) {
        return Err(AppError::NotFound);
    }
    files::par_message(state, ctx.user.id, id)
        .await?
        .ok_or(AppError::NotFound)
}

/// `GET /messages/acces/files/{id}`
pub async fn page_fichier(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Response {
    let page = async {
        let f = fichier_donne(&ctx, &state, id).await?;
        Ok(web::html(Page {
            shell: ctx.shell("messages").await?,
            detail: format!(
                "{} · {}",
                files::kind_label(&f.mime),
                files::human_size(f.size)
            ),
            fichier: format!("/messages/acces/files/{id}"),
            image: files::image_sure(&f.mime),
            nom: f.name,
            texte_html: String::new(),
        }))
    };
    sans_trace(page.await)
}

/// `GET /messages/acces/files/{id}/image` : la vignette, pour le fil.
pub async fn image(ctx: Ctx, State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let image = async {
        let config = state.config.files.as_ref().ok_or(AppError::NotFound)?;
        let f = fichier_donne(&ctx, &state, id).await?;
        if !f.thumb {
            return Err(AppError::NotFound);
        }
        files::jpeg_response(&f.contenu.vignette(config)).await
    };
    sans_trace(image.await)
}

/// `GET /messages/acces/files/{id}/raw` : l'original d'une image, pour sa page.
/// Tout autre type : « Télécharger ».
pub async fn original(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Response {
    let original = async {
        let config = state.config.files.as_ref().ok_or(AppError::NotFound)?;
        let f = fichier_donne(&ctx, &state, id).await?;
        if !files::image_sure(&f.mime) {
            return Err(AppError::NotFound);
        }
        files::raw_response(config, &headers, &f.name, &f.mime, f.size, &f.contenu).await
    };
    sans_trace(original.await)
}

/// `GET /messages/acces/files/{id}/download`
pub async fn telecharger(ctx: Ctx, State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let contenu = async {
        let config = state.config.files.as_ref().ok_or(AppError::NotFound)?;
        let f = fichier_donne(&ctx, &state, id).await?;
        files::attachment_response(config, &f.name, f.size, &f.contenu).await
    };
    sans_trace(contenu.await)
}

/// `GET /messages/acces/notes/{id}`
pub async fn page_note(ctx: Ctx, State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let page = async {
        if eteint(&ctx, Element::Note(id)) {
            return Err(AppError::NotFound);
        }
        let note = notes::par_message(&state, ctx.user.id, id)
            .await?
            .ok_or(AppError::NotFound)?;
        Ok(web::html(Page {
            shell: ctx.shell("messages").await?,
            nom: note.nom,
            detail: String::new(),
            fichier: String::new(),
            image: false,
            texte_html: notes::markdown::render_donnee(&note.body_md),
        }))
    };
    sans_trace(page.await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_liens_d_un_message_sont_ceux_que_l_ecran_montre() {
        let base = "https://survol.test";
        let lus = |texte: &str| elements(texte, base);
        assert_eq!(
            lus(
                "Voici https://survol.test/notes/12\net (https://survol.test/files/3 ) <https://survol.test/e/ecole/files/4>"
            ),
            [Element::Note(12), Element::Fichier(3), Element::Fichier(4)]
        );
        for sans in [
            "",
            "/notes/12",
            "note 12",
            "https://survol.test/tasks/12",
            "https://survol.test/spaces/12",
            "https://survol.test/notes/12?x=1",
            "https://survol.test/notes/12#a",
            "https://survol.test/notes/12.",
            "https://survol.test/notes/123a",
            "https://autre.test/notes/12",
            "https://autre.test/https://survol.test/notes/12",
            "https://survol.test.autre.test/notes/12",
        ] {
            assert_eq!(lus(sans), [], "{sans}");
        }
    }
}
