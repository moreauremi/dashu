//! Modèles de notes, par compte (SPEC, « Modèles de notes ») : un nom et du
//! Markdown. `#cours` et `#date` y sont remplacés à la création de la note,
//! comme dans la barre de commandes (`commands::expand`). La première ligne
//! `# Titre` devient le titre de la note, le reste son texte.
//!
//! Trois modèles sont fournis d'office ([`BUILTIN`]), dans le code : un
//! modèle du compte de même nom (sans tenir compte des majuscules) les
//! remplace, et le supprimer rend l'original.

use askama::Template;
use axum::Form;
use axum::extract::State;
use axum::response::Response;
use serde::Deserialize;
use sqlx::SqlitePool;

use super::TITLE_MAX_CHARS;
use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::commands::{Vars, expand};
use crate::time;
use crate::web::{self, AppError, AppResult, see_other};

/// Les modèles d'origine : nom, Markdown.
pub const BUILTIN: [(&str, &str); 3] = [
    (
        "Cours",
        "# #cours du #date\n\n## Notions\n\n## À retenir\n\n## Questions\n",
    ),
    (
        "Réunion",
        "# Réunion du #date\n\n## Participants\n\n## Ordre du jour\n\n## Décisions\n\n## Actions\n",
    ),
    (
        "Fiche E5",
        "# Fiche E5\n\n## Contexte\n\n## Besoin\n\n## Solution\n\n## Compétences\n\n## Preuves\n",
    ),
];

const NAME_MAX_CHARS: usize = 60;
const BODY_MAX_BYTES: usize = 20_000;
const MAX_PER_USER: i64 = 30;
const BACK: &str = "/notes/modeles";

pub struct Modele {
    pub name: String,
    pub body_md: String,
    /// Un modèle du compte (créé ou remplaçant un modèle d'origine), à
    /// l'inverse d'un modèle d'origine tel que livré.
    pub custom: bool,
    /// Il existe un modèle d'origine de ce nom : le supprimer le rétablit.
    pub restores: bool,
}

/// Les modèles du compte : ceux d'origine dans leur ordre (remplacés par
/// ceux du compte de même nom), puis les autres par nom.
pub async fn list(db: &SqlitePool, user: i64) -> sqlx::Result<Vec<Modele>> {
    let mut own = sqlx::query!(
        "SELECT name, body_md FROM note_templates WHERE user_id = ? ORDER BY name",
        user
    )
    .fetch_all(db)
    .await?;
    let mut out = Vec::with_capacity(BUILTIN.len() + own.len());
    for (name, body) in BUILTIN {
        let mine = own
            .iter()
            .position(|t| t.name.to_lowercase() == name.to_lowercase())
            .map(|i| own.remove(i));
        out.push(match mine {
            Some(t) => Modele {
                name: t.name,
                body_md: t.body_md,
                custom: true,
                restores: true,
            },
            None => Modele {
                name: name.into(),
                body_md: body.into(),
                custom: false,
                restores: true,
            },
        });
    }
    out.extend(own.into_iter().map(|t| Modele {
        name: t.name,
        body_md: t.body_md,
        custom: true,
        restores: false,
    }));
    Ok(out)
}

/// Le nom sous lequel le compte garde déjà ce modèle (majuscules et accents
/// de casse ignorés, ce que SQLite ne fait pas hors ASCII), sinon `name`.
async fn stored_name(db: &SqlitePool, user: i64, name: &str) -> sqlx::Result<String> {
    // Sans macro : la requête reste en dehors de `.sqlx`.
    let names: Vec<String> =
        sqlx::query_scalar("SELECT name FROM note_templates WHERE user_id = ?")
            .bind(user)
            .fetch_all(db)
            .await?;
    let wanted = name.to_lowercase();
    Ok(names
        .into_iter()
        .find(|n| n.to_lowercase() == wanted)
        .unwrap_or_else(|| name.to_string()))
}

/// Sépare la première ligne `# Titre` du reste.
fn split_heading(text: &str) -> (&str, &str) {
    match text.strip_prefix("# ") {
        Some(rest) => match rest.split_once('\n') {
            Some((title, body)) => (title.trim(), body.trim_start_matches('\n')),
            None => (rest.trim(), ""),
        },
        None => ("", text),
    }
}

/// Crée une note depuis un modèle. `typed_title` (celui de la barre de
/// commandes), s'il y en a un, remplace le titre du modèle. `Err` : le
/// message à montrer (`#cours` hors d'un cours), rien n'est créé.
pub(crate) async fn create_from(
    db: &SqlitePool,
    user: i64,
    space: i64,
    typed_title: &str,
    template: &Modele,
    vars: &Vars,
) -> AppResult<Result<i64, String>> {
    let text = match expand(&template.body_md, vars) {
        Ok(text) => text,
        Err(message) => return Ok(Err(message)),
    };
    let (heading, body) = split_heading(&text);
    let title: String = Some(typed_title.trim())
        .filter(|t| !t.is_empty())
        .unwrap_or(heading)
        .chars()
        .take(TITLE_MAX_CHARS)
        .collect();
    let now = time::now();
    // Titre et texte chiffrés, comme toute note (`notes::cle`).
    let mut tx = db.begin().await?;
    let id = sqlx::query!(
        "INSERT INTO notes (user_id, space_id, created_at, updated_at) VALUES (?, ?, ?, ?)",
        user,
        space,
        now,
        now
    )
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    super::cle::ecrire(&mut tx, id, &title, body).await?;
    tx.commit().await?;
    Ok(Ok(id))
}

// ------------------------------------------------------------------ Pages

#[derive(Template)]
#[template(path = "notes/modeles.html")]
struct Page {
    shell: Shell,
    templates: Vec<Modele>,
    name_max: usize,
    body_max: usize,
}

/// `GET /notes/modeles`
pub async fn page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    if let Some(back) = crate::registry::guard(&ctx, "notes").await? {
        return Ok(back);
    }
    Ok(web::html(Page {
        templates: list(&state.db, ctx.user.id).await?,
        shell: ctx.shell("notes").await?,
        name_max: NAME_MAX_CHARS,
        body_max: BODY_MAX_BYTES,
    }))
}

#[derive(Deserialize)]
pub struct SaveForm {
    name: String,
    body_md: String,
}

/// `POST /notes/modeles` : crée le modèle, ou remplace celui du même nom.
pub async fn save(
    ctx: Ctx,
    State(state): State<AppState>,
    Form(form): Form<SaveForm>,
) -> AppResult<Response> {
    let name = form.name.trim();
    let body = super::normalize_newlines(&form.body_md);
    if name.is_empty() || name.chars().count() > NAME_MAX_CHARS {
        return Err(AppError::BadRequest(format!(
            "Le nom d'un modèle fait de 1 à {NAME_MAX_CHARS} caractères."
        )));
    }
    if body.len() > BODY_MAX_BYTES {
        return Err(AppError::BadRequest(format!(
            "Un modèle fait {BODY_MAX_BYTES} octets au plus."
        )));
    }
    let user = ctx.user.id;
    let name = stored_name(&state.db, user, name).await?;
    let name = name.as_str();
    let count = sqlx::query_scalar!(
        r#"SELECT COUNT(*) AS "n!: i64" FROM note_templates WHERE user_id = ? AND name <> ?"#,
        user,
        name
    )
    .fetch_one(&state.db)
    .await?;
    if count >= MAX_PER_USER {
        ctx.flash_error(format!("{MAX_PER_USER} modèles au plus."))
            .await?;
        return Ok(see_other(BACK));
    }
    let now = time::now();
    sqlx::query!(
        "INSERT INTO note_templates (user_id, name, body_md, created_at) VALUES (?, ?, ?, ?)
         ON CONFLICT (user_id, name) DO UPDATE SET body_md = excluded.body_md",
        user,
        name,
        body,
        now
    )
    .execute(&state.db)
    .await?;
    ctx.flash_ok("Modèle enregistré").await?;
    Ok(see_other(BACK))
}

#[derive(Deserialize)]
pub struct NameForm {
    name: String,
}

/// `POST /notes/modeles/supprimer` : supprime le modèle du compte (celui
/// d'origine de ce nom revient, s'il y en a un). Un nom inconnu : rien.
pub async fn delete(
    ctx: Ctx,
    State(state): State<AppState>,
    Form(form): Form<NameForm>,
) -> AppResult<Response> {
    let name = stored_name(&state.db, ctx.user.id, form.name.trim()).await?;
    sqlx::query!(
        "DELETE FROM note_templates WHERE user_id = ? AND name = ?",
        ctx.user.id,
        name
    )
    .execute(&state.db)
    .await?;
    ctx.flash_ok("Modèle supprimé").await?;
    Ok(see_other(BACK))
}

/// `POST /notes/modeles/utiliser` : « Nouvelle note » depuis un modèle,
/// dans l'espace actif.
pub async fn create(
    ctx: Ctx,
    State(state): State<AppState>,
    Form(form): Form<NameForm>,
) -> AppResult<Response> {
    let template = list(&state.db, ctx.user.id)
        .await?
        .into_iter()
        .find(|t| t.name.to_lowercase() == form.name.trim().to_lowercase())
        .ok_or(AppError::NotFound)?;
    let vars = Vars::now(&ctx, &state).await?;
    match create_from(&state.db, ctx.user.id, ctx.active.id, "", &template, &vars).await? {
        Ok(id) => Ok(see_other(&format!("/notes/{id}"))),
        Err(message) => {
            ctx.flash_error(message).await?;
            Ok(see_other("/notes"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_titre_est_la_premiere_ligne() {
        assert_eq!(split_heading("# A du 1\n\n## B\n"), ("A du 1", "## B\n"));
        assert_eq!(split_heading("# Seul"), ("Seul", ""));
        assert_eq!(
            split_heading("## Pas un titre\n"),
            ("", "## Pas un titre\n")
        );
        assert_eq!(
            split_heading("Texte\n# Plus bas"),
            ("", "Texte\n# Plus bas")
        );
    }

    #[test]
    fn les_modeles_d_origine_commencent_par_un_titre() {
        for (name, body) in BUILTIN {
            assert!(body.starts_with("# "), "{name}");
            assert!(body.len() < BODY_MAX_BYTES, "{name}");
        }
    }
}
