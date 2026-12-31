//! La corbeille, dossier « Corbeille » de l'onglet Fichiers (SPEC, « Parcours
//! et espaces ») : ce qui a été supprimé, du plus récent au plus ancien, avec
//! d'où il vient, qui l'a supprimé, quand et par où. Dans un espace, ce qui
//! vient de cet espace ; depuis Perso, tout. Restaurer, supprimer
//! définitivement (avec confirmation), vider : sur le site seulement.
//! L'ancienne adresse, `/settings/trash`, y mène.

use std::collections::{HashMap, HashSet};

use askama::Template;
use axum::extract::{Path, State};
use axum::response::Response;
use serde::Deserialize;
use sqlx::SqlitePool;

use super::Kind;
use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::spaces::nom_du_compte;
use crate::time;
use crate::web::{self, AppError, AppResult, local_path, see_other};

/// Le dossier Corbeille, dans l'espace de l'onglet.
pub const PLACE: &str = "/files?dossier=corbeille";

/// Une ligne de la page.
pub struct Entry {
    pub kind: Kind,
    pub id: i64,
    pub name: String,
    /// Espace d'origine (l'espace lui-même pour un espace supprimé).
    pub space_id: i64,
    pub origin: String,
    pub origin_color: String,
    /// Dossier d'origine, s'il en avait un.
    pub folder_id: Option<i64>,
    /// Compte qui l'a supprimé.
    pub by: Option<i64>,
    /// « Alice », ou « toi ».
    pub who: String,
    pub via: String,
    pub deleted_at: i64,
    /// Ce qui est parti avec un dossier : « 3 notes, 2 fichiers ».
    pub contents: String,
    /// En lecture seule pour ce compte (ou un dossier qui en a emporté un) :
    /// ni restauré, ni effacé par lui.
    pub ferme: bool,
    /// Supprimé, dans un espace de ce compte, par quelqu'un qui n'y a plus accès.
    pub ancien: bool,
    /// À un autre (ou un dossier qui a emporté son travail) : ce compte ne
    /// l'efface pas.
    pub garde: bool,
}

impl Entry {
    /// « Vider » n'efface que ce qu'on a supprimé soi-même, ou qu'un ancien
    /// membre a jeté dans un espace à soi (il compte dans la place du
    /// propriétaire), et qu'on a le droit d'effacer. Jamais ce qu'un membre
    /// encore là a supprimé.
    fn a_vider(&self, user: i64) -> bool {
        (self.by == Some(user) || self.ancien) && !self.garde
    }

    pub fn kind_key(&self) -> &'static str {
        self.kind.key()
    }

    pub fn icon(&self) -> &'static str {
        match self.kind {
            Kind::Note => "notes",
            Kind::File => "file",
            Kind::Folder => "folder",
            Kind::Space => "archive",
            Kind::Tableau => "whiteboard",
        }
    }

    pub fn label(&self) -> &'static str {
        match self.kind {
            Kind::Note => "Note",
            Kind::File => "Fichier",
            Kind::Folder => "Dossier",
            Kind::Space => "Espace",
            Kind::Tableau => "Tableau",
        }
    }
}

/// Tout ce que le compte voit dans la corbeille : les corbeilles de ses
/// espaces (et des espaces partagés qu'il a rejoints), et ses espaces
/// supprimés.
pub async fn entries(db: &SqlitePool, user: i64) -> AppResult<Vec<Entry>> {
    let rows = sqlx::query!(
        r#"SELECT t.kind AS "kind!: String", t.id AS "id!: i64", t.name AS "name!: String",
                  t.space_id AS "space_id!: i64", t.folder_id AS "folder_id: i64",
                  t.origin AS "origin!: String", t.color AS "color!: String",
                  t.deleted_by AS "by: i64", u.email AS "email?: String",
                  u.first_name AS "first_name?: String", u.last_name AS "last_name?: String",
                  t.deleted_via AS "via: String", t.deleted_at AS "deleted_at!: i64",
                  t.op AS "op: i64"
           FROM (
               SELECT 'note' AS kind, n.id, n.title AS name, s.id AS space_id,
                      n.trash_folder_id AS folder_id, s.name AS origin, s.color,
                      n.deleted_by, n.deleted_via, n.deleted_at, n.trash_op AS op
                 FROM notes n JOIN trash_access a ON a.trash_id = n.space_id
                 JOIN spaces s ON s.id = a.space_id
                WHERE a.user_id = ?1 AND n.trash_root = 1
               UNION ALL
               SELECT 'fichier', f.id, f.name, s.id, f.trash_folder_id, s.name, s.color,
                      f.deleted_by, f.deleted_via, f.deleted_at, f.trash_op
                 FROM files f JOIN trash_access a ON a.trash_id = f.space_id
                 JOIN spaces s ON s.id = a.space_id
                WHERE a.user_id = ?1 AND f.trash_root = 1
               UNION ALL
               SELECT 'dossier', d.id, coalesce(d.trash_name, d.name), s.id, d.trash_folder_id,
                      s.name, s.color, d.deleted_by, d.deleted_via, d.deleted_at, d.trash_op
                 FROM folders d JOIN trash_access a ON a.trash_id = d.space_id
                 JOIN spaces s ON s.id = a.space_id
                WHERE a.user_id = ?1 AND d.trash_root = 1
               UNION ALL
               SELECT 'espace', s.id, s.name, s.id, NULL, s.name, s.color,
                      s.deleted_by, s.deleted_via, s.deleted_at, NULL
                 FROM spaces s WHERE s.user_id = ?1 AND s.deleted_at IS NOT NULL
           ) t
           LEFT JOIN users u ON u.id = t.deleted_by
           ORDER BY t.deleted_at DESC, t.id DESC"#,
        user
    )
    .fetch_all(db)
    .await?;

    let cut = crate::registry::cut(db, user).await?;
    let gardes = crate::verrou::corbeille(db, user).await?;
    // Les espaces du compte, et leurs membres.
    let mut a_moi: HashMap<i64, Vec<i64>> = HashMap::new();
    let lignes: Vec<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT s.id, m.user_id FROM spaces s LEFT JOIN space_members m ON m.space_id = s.id
          WHERE s.user_id = ?",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    for (space, membre) in lignes {
        a_moi.entry(space).or_default().extend(membre);
    }
    // Les opérations qui ont emporté, dans ces espaces, un élément d'un membre
    // encore là : « Vider » les laisse, même jetées par un ancien membre.
    let mixtes: HashSet<i64> = sqlx::query_scalar(
        "SELECT n.trash_op FROM spaces c JOIN notes n ON n.space_id = c.id
           JOIN space_members m ON m.space_id = c.trash_of AND m.user_id = n.user_id
          WHERE c.user_id = ?1 AND n.trash_op IS NOT NULL
         UNION
         SELECT f.trash_op FROM spaces c JOIN files f ON f.space_id = c.id
           JOIN space_members m ON m.space_id = c.trash_of AND m.user_id = f.user_id
          WHERE c.user_id = ?1 AND f.trash_op IS NOT NULL
         UNION
         SELECT d.trash_op FROM spaces c JOIN folders d ON d.space_id = c.id
           JOIN space_members m ON m.space_id = c.trash_of AND m.user_id = d.user_id
          WHERE c.user_id = ?1 AND d.trash_op IS NOT NULL",
    )
    .bind(user)
    .fetch_all(db)
    .await?
    .into_iter()
    .collect();
    let present = |space: i64, qui: Option<i64>| {
        qui.is_some_and(|qui| a_moi.get(&space).is_some_and(|m| m.contains(&qui)))
    };
    let ancien = |space: i64, by: Option<i64>| {
        by != Some(user) && a_moi.contains_key(&space) && !present(space, by)
    };
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(kind) = Kind::from_key(&row.kind) else {
            continue;
        };
        // Un module coupé (Réglages › Modules) ne montre plus ses éléments.
        if kind.module().is_some_and(|m| cut.contains(&m)) {
            continue;
        }
        let contents = match (kind, row.op) {
            (Kind::Folder, Some(op)) => folder_contents(db, op).await?,
            _ => String::new(),
        };
        let who = match (row.by, row.email) {
            (Some(by), _) if by == user => "toi".to_string(),
            (Some(by), Some(_)) => {
                nom_du_compte(
                    db,
                    by,
                    row.first_name.as_deref().unwrap_or(""),
                    row.last_name.as_deref().unwrap_or(""),
                )
                .await?
            }
            _ => "un compte supprimé".to_string(),
        };
        out.push(Entry {
            kind,
            id: row.id,
            // Texte brut : le gabarit échappe lui-même.
            name: match kind {
                Kind::Note => {
                    let titre = crate::notes::cle::cle().titre(row.id, &row.name)?;
                    crate::notes::nom_de(db, row.id, titre).await?
                }
                _ => row.name,
            },
            space_id: row.space_id,
            origin: row.origin,
            origin_color: row.color,
            folder_id: row.folder_id,
            by: row.by,
            who,
            via: row.via.unwrap_or_else(|| super::VIA_SITE.to_string()),
            deleted_at: row.deleted_at,
            contents,
            ancien: ancien(row.space_id, row.by) && row.op.is_some_and(|op| !mixtes.contains(&op)),
            ferme: row.op.is_some_and(|op| gardes.get(&op) == Some(&true)),
            garde: row.op.is_some_and(|op| gardes.contains_key(&op)),
        });
    }
    if !cut.contains(&"tableaux") {
        for t in crate::tableaux::jetes(db, user).await? {
            let who = match (t.deleted_by, t.first_name) {
                (Some(by), _) if by == user => "toi".to_string(),
                (Some(by), Some(first)) => {
                    nom_du_compte(db, by, &first, t.last_name.as_deref().unwrap_or("")).await?
                }
                _ => "un compte supprimé".to_string(),
            };
            out.push(Entry {
                kind: Kind::Tableau,
                id: t.id,
                name: t.titre,
                space_id: t.space_id,
                origin: t.origin,
                origin_color: t.color,
                folder_id: None,
                by: t.deleted_by,
                who,
                via: t.deleted_via.unwrap_or_else(|| super::VIA_SITE.to_string()),
                deleted_at: t.deleted_at,
                contents: String::new(),
                ancien: ancien(t.space_id, t.deleted_by) && !present(t.space_id, t.created_by),
                ferme: false,
                garde: t.garde,
            });
        }
        // Le tri est stable : à la même seconde, l'ordre de la requête reste.
        out.sort_by_key(|e| std::cmp::Reverse(e.deleted_at));
    }
    Ok(out)
}

/// « 3 notes, 2 fichiers, 1 sous-dossier » : ce qu'un dossier a emporté.
async fn folder_contents(db: &SqlitePool, op: i64) -> AppResult<String> {
    let counts = sqlx::query!(
        r#"SELECT (SELECT count(*) FROM notes WHERE trash_op = ?1 AND deleted_at IS NOT NULL) AS "notes!: i64",
                  (SELECT count(*) FROM files WHERE trash_op = ?1 AND deleted_at IS NOT NULL) AS "files!: i64",
                  (SELECT count(*) FROM folders WHERE trash_op = ?1 AND trash_root = 0
                     AND deleted_at IS NOT NULL) AS "subs!: i64""#,
        op
    )
    .fetch_one(db)
    .await?;
    let plural = |n: i64, one: &str, many: &str| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {many}")),
    };
    let parts: Vec<String> = [
        plural(counts.notes, "note", "notes"),
        plural(counts.files, "fichier", "fichiers"),
        plural(counts.subs, "sous-dossier", "sous-dossiers"),
    ]
    .into_iter()
    .flatten()
    .collect();
    Ok(if parts.is_empty() {
        "vide".to_string()
    } else {
        parts.join(", ")
    })
}

/// Ce que la corbeille montre dans l'espace ouvert : tout depuis Perso (la
/// vue d'ensemble), sinon ce qui vient de cet espace.
pub async fn visible(ctx: &Ctx, db: &SqlitePool) -> AppResult<Vec<Entry>> {
    let all = entries(db, ctx.user.id).await?;
    Ok(if ctx.active.is_overview() {
        all
    } else {
        all.into_iter()
            .filter(|e| e.space_id == ctx.active.id)
            .collect()
    })
}

pub struct Row {
    pub entry: Entry,
    /// « École / Math » : d'où vient l'élément.
    pub origin: String,
    /// « il y a 5 min »
    pub when: String,
    /// « effacé dans 29 jours »
    pub left: String,
}

/// Un filtre par sorte d'élément : (clé, libellé, adresse, choisi).
pub struct Filter {
    pub label: &'static str,
    pub href: String,
    pub active: bool,
}

#[derive(Template)]
#[template(path = "files/trash.html")]
struct TrashPage {
    shell: Shell,
    rows: Vec<Row>,
    filters: Vec<Filter>,
    /// Cette page, filtre compris : on y revient après une action.
    here: String,
    /// Éléments que « Vider » effacerait ([`Entry::a_vider`]), ceux d'entre eux
    /// qu'un ancien membre a supprimés, et les autres, qui restent.
    mine: usize,
    anciens: usize,
    others: usize,
    annonce: String,
    keep_days: i64,
}

/// `GET /files?dossier=corbeille[&type=…]` (appelée par `files::list`).
pub async fn show(ctx: Ctx, state: &AppState, kind: Option<&str>) -> AppResult<Response> {
    let now = time::now();
    let kind = kind.and_then(Kind::from_key);
    let all_folders = crate::folders::all(&state.db, ctx.user.id).await?;
    let visible = visible(&ctx, &state.db).await?;
    let mine = visible.iter().filter(|e| e.a_vider(ctx.user.id)).count();
    let others = visible.len() - mine;
    let annonce = empreinte(&visible, ctx.user.id);
    let anciens = visible
        .iter()
        .filter(|e| e.ancien && e.a_vider(ctx.user.id))
        .count();
    // Chaque espace garde sa corbeille selon le réglage de son propriétaire.
    let mut keep = HashMap::new();
    for entry in &visible {
        if let std::collections::hash_map::Entry::Vacant(slot) = keep.entry(entry.space_id) {
            slot.insert(super::days_of_space(&state.db, entry.space_id).await?);
        }
    }
    let rows = visible
        .into_iter()
        .filter(|e| kind.is_none_or(|k| e.kind == k))
        .map(|entry| {
            let days = keep
                .get(&entry.space_id)
                .copied()
                .unwrap_or(super::KEEP_DAYS);
            let end = entry.deleted_at + days * 24 * 3600;
            let days = ((end - now) / (24 * 3600)).max(0);
            // Le dossier d'origine, s'il existe encore (sinon l'espace).
            let origin = match entry.kind {
                Kind::Space => "Espace".to_string(),
                _ => crate::folders::label(
                    &entry.origin,
                    &all_folders,
                    entry
                        .folder_id
                        .filter(|id| all_folders.iter().any(|f| f.id == *id)),
                ),
            };
            Row {
                origin,
                when: time::ago(entry.deleted_at, now),
                left: match days {
                    0 => "s'efface dans moins d'un jour".to_string(),
                    1 => "s'efface dans 1 jour".to_string(),
                    n => format!("s'efface dans {n} jours"),
                },
                entry,
            }
        })
        .collect();
    let filter = |key: Option<Kind>, label| Filter {
        label,
        href: match key {
            Some(k) => format!("{PLACE}&type={}", k.key()),
            None => PLACE.to_string(),
        },
        active: key == kind,
    };
    let mut filters = vec![
        filter(None, "Tout"),
        filter(Some(Kind::Note), "Notes"),
        filter(Some(Kind::File), "Fichiers"),
        filter(Some(Kind::Folder), "Dossiers"),
        filter(Some(Kind::Space), "Espaces"),
    ];
    if !ctx.tools.is_cut("tableaux") {
        filters.push(filter(Some(Kind::Tableau), "Tableaux"));
    }
    let page = TrashPage {
        rows,
        filters,
        here: match kind {
            Some(k) => format!("{PLACE}&type={}", k.key()),
            None => PLACE.to_string(),
        },
        mine,
        anciens,
        others,
        annonce,
        keep_days: ctx.user.trash_days,
        shell: ctx.shell("files").await?,
    };
    Ok(web::html(page))
}

/// `GET /settings/trash` : l'ancienne adresse, vers le dossier Corbeille de
/// Perso (tout ce qui a été supprimé).
pub async fn old_address(ctx: Ctx) -> AppResult<Response> {
    let slug = ctx
        .spaces
        .iter()
        .find(|s| s.is_overview())
        .unwrap_or(&ctx.active)
        .slug
        .clone();
    Ok(see_other(&crate::spaces::url::prefixed(&slug, PLACE)))
}

fn kind_of(key: &str) -> AppResult<Kind> {
    Kind::from_key(key).ok_or(AppError::NotFound)
}

#[derive(Deserialize, Default)]
pub struct BackForm {
    /// Page où revenir (la corbeille, filtre compris).
    next: Option<String>,
    /// « Vider » : l'empreinte ([`empreinte`]) de ce que la confirmation annonçait.
    annonce: Option<String>,
}

/// Ce que « Vider » effacerait, sorte, numéro et date de suppression de chaque
/// élément, en une empreinte : d'autres éléments en donnent une autre, et le même
/// aussi, s'il a été restauré, modifié puis supprimé de nouveau.
fn empreinte(entries: &[Entry], user: i64) -> String {
    let mut cles: Vec<String> = entries
        .iter()
        .filter(|e| e.a_vider(user))
        .map(|e| format!("{}:{}:{}", e.kind_key(), e.id, e.deleted_at))
        .collect();
    cles.sort();
    crate::auth::tokens::hash(&cles.join(" "))
}

fn back(form: &BackForm) -> &str {
    match form.next.as_deref() {
        Some(next) => local_path(Some(next)),
        None => PLACE,
    }
}

/// `POST /settings/trash/{kind}/{id}/restore` : remet l'élément à sa place,
/// et dit où : son dossier, la racine de son espace si le dossier n'existe
/// plus, Perso si son espace n'est plus accessible.
pub async fn restore(
    ctx: Ctx,
    State(state): State<AppState>,
    Path((kind, id)): Path<(String, i64)>,
    axum::Form(form): axum::Form<BackForm>,
) -> AppResult<Response> {
    let kind = kind_of(&kind)?;
    match super::restore(&state.db, ctx.user.id, kind, id).await {
        Ok(done) => {
            let all = crate::folders::all(&state.db, ctx.user.id).await?;
            // L'espace vient peut-être d'être restauré : on relit la liste.
            let spaces = crate::spaces::list(&state.db, ctx.user.id).await?;
            let space = spaces.iter().find(|s| s.id == done.space_id);
            let space_name = space.map_or_else(String::new, |s| s.name.clone());
            let slug = space.map_or_else(|| ctx.active.slug.clone(), |s| s.slug.clone());
            let place = crate::folders::label(&space_name, &all, done.folder_id);
            let mut text = match kind {
                Kind::Space => format!("« {} » est de retour", done.name),
                _ if done.at_root => format!(
                    "« {} » est revenu à la racine de {space_name} : son dossier n'existe plus",
                    done.name
                ),
                _ => format!("« {} » est revenu dans {place}", done.name),
            };
            if space.is_some_and(|s| s.archived) {
                text.push_str(" (espace archivé)");
            }
            match done.revoked_links {
                0 => {}
                1 => text.push_str(". Son lien de partage avait été révoqué"),
                _ => text.push_str(". Ses liens de partage avaient été révoqués"),
            }
            let open = match kind {
                Kind::Note => format!("/notes/{id}"),
                Kind::File => format!("/files/{id}"),
                Kind::Folder => crate::folders::view_url(&slug, Some(id)),
                Kind::Space => crate::spaces::url::prefixed(&slug, "/"),
                Kind::Tableau => format!("/tableaux/{id}"),
            };
            ctx.flash_link("ok", &text, &open, "Ouvrir").await?;
        }
        Err(AppError::BadRequest(message)) => ctx.flash_error(message).await?,
        Err(error) => return Err(error),
    }
    Ok(see_other(back(&form)))
}

/// `POST /settings/trash/{kind}/{id}/erase` : supprime définitivement.
pub async fn erase(
    ctx: Ctx,
    State(state): State<AppState>,
    Path((kind, id)): Path<(String, i64)>,
    axum::Form(form): axum::Form<BackForm>,
) -> AppResult<Response> {
    let kind = kind_of(&kind)?;
    super::erase(&state, ctx.user.id, kind, id).await?;
    ctx.flash_ok("Supprimé définitivement").await?;
    Ok(see_other(back(&form)))
}

/// `POST /settings/trash/empty` : vide la corbeille de ce qu'on y a mis
/// soi-même, et de ce que d'anciens membres ont laissé dans ses espaces.
pub async fn empty(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Form(form): axum::Form<BackForm>,
) -> AppResult<Response> {
    // Ce que montre la corbeille ouverte (l'espace de l'onglet, ou tout
    // depuis Perso), et seulement ce que « Vider » efface.
    let mut a_vider = visible(&ctx, &state.db).await?;
    let annonce = empreinte(&a_vider, ctx.user.id);
    a_vider.retain(|entry| entry.a_vider(ctx.user.id));
    let count = a_vider.len();
    // Un départ ou une autre page ouverte a pu changer ce qui a été confirmé.
    if count > 0 && form.annonce.as_deref() != Some(annonce.as_str()) {
        ctx.flash_error("Rien n'a été effacé : la corbeille a changé depuis que tu l'as ouverte. Relis ce qu'elle contient, puis recommence.")
            .await?;
        return Ok(see_other(back(&form)));
    }
    for entry in a_vider {
        super::erase(&state, ctx.user.id, entry.kind, entry.id).await?;
    }
    ctx.flash_ok(match count {
        0 => "Rien à vider : la corbeille ne contient rien que tu aies supprimé".to_string(),
        1 => "Corbeille vidée : 1 élément supprimé définitivement".to_string(),
        n => format!("Corbeille vidée : {n} éléments supprimés définitivement"),
    })
    .await?;
    Ok(see_other(back(&form)))
}

/// Nombre d'éléments dans la corbeille, pour la carte de Réglages.
pub async fn count(db: &SqlitePool, user: i64) -> AppResult<usize> {
    Ok(entries(db, user).await?.len())
}
