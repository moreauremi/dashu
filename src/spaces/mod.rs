//! Espaces. Tout contenu (notes, tâches, agendas, fichiers) appartient à un
//! espace ; l'espace actif est gardé en session et filtre toutes les pages.
//!
//! Un compte naît avec Perso, École et Entreprise ; un compte d'école, avec Perso
//! et École (Entreprise lui est proposée). On peut ensuite en créer, en
//! modifier (nom, couleur, icône) et en supprimer depuis les réglages. Le
//! slug, identifiant court utilisé par l'API et la session, ne change pas
//! quand on renomme un espace.

use std::collections::HashMap;

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Response};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

pub mod url;

use crate::AppState;
use crate::auth::session::{ACTIVE_SPACE, Ctx, Shell};
use crate::calendar::groupe;
use crate::files;
use crate::noms;
use crate::organisations::{self, INVITATION_NEUTRE};
use crate::web::{self, AppError, AppResult, local_path, see_other};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Space {
    pub id: i64,
    /// Identifiant court : `perso`, `ecole`, `entreprise`, ou tiré du nom à la
    /// création (`sport`). Gardé quand l'espace est renommé.
    pub slug: String,
    pub name: String,
    /// Nom d'un accent du design system (voir [`COLORS`]), appliqué par
    /// l'attribut `data-accent` du conteneur de la page.
    pub color: String,
    /// Nom d'une icône du sprite (voir [`ICONS`]).
    pub icon: String,
    /// Archivé : caché du sélecteur et des listes, restaurable.
    pub archived: bool,
    /// Règle : une vidéo qui arrive est convertie en MP4.
    pub auto_mp4: bool,
    /// Règle : une photo HEIC qui arrive est doublée d'un JPEG.
    pub auto_heic_jpeg: bool,
    /// Compte propriétaire de l'espace (`spaces.user_id`).
    pub owner_id: i64,
    /// Vrai si le compte connecté en est le propriétaire ; faux pour un
    /// espace partagé qu'il a rejoint (voir SPEC, « Espaces partagés »).
    pub mine: bool,
    /// Son propriétaire (« @nom », sinon son prénom), seulement pour un
    /// espace rejoint. Jamais une adresse.
    pub proprietaire: Option<String>,
    /// Les personnes qui y ont accès, propriétaire compris.
    pub personnes: i64,
}

/// Slug de Perso, l'espace « vue d'ensemble » : son agenda (page Agenda,
/// widget « Prochain événement », API), ses tâches, notes et fichiers réunissent
/// ceux de tous les espaces (sauf filtre « Seulement Perso »). Il ne se
/// supprime pas ; renommé, il garde ce rôle (le slug ne change pas).
pub const OVERVIEW: &str = "perso";

/// Pastille d'un élément d'un autre espace, dans la vue d'ensemble de Perso :
/// le point de couleur et le nom de son espace.
#[derive(Debug, Clone)]
pub struct SpaceTag {
    pub name: String,
    pub color: String,
}

impl Space {
    /// Icône du sprite associée à l'espace.
    pub fn icon(&self) -> &str {
        if ICONS.iter().any(|(key, _)| *key == self.icon) {
            &self.icon
        } else {
            "home"
        }
    }

    /// Le nom là où l'on choisit un espace : « École · @prof.garnier » pour un
    /// espace rejoint, qui porte souvent le même nom qu'un des siens.
    pub fn nom_complet(&self) -> String {
        match &self.proprietaire {
            Some(qui) => format!("{} · {qui}", self.name),
            None => self.name.clone(),
        }
    }

    /// D'autres que soi y ont accès.
    pub fn partage(&self) -> bool {
        self.personnes > 1
    }

    /// Qui voit l'espace, sous son nom là où l'on change d'espace.
    pub fn sous_titre(&self) -> String {
        if self.is_overview() {
            "Tout, réuni ici".into()
        } else if self.partage() {
            format!("Partagé\u{a0}: {} personnes", self.personnes)
        } else {
            "Rien qu'à toi".into()
        }
    }

    /// Qui verra ce qu'on y ajoute.
    pub fn vu_par(&self) -> String {
        if self.partage() {
            format!("Vu par les {} personnes de {}.", self.personnes, self.name)
        } else {
            "Visible par toi seul.".into()
        }
    }

    /// Vrai pour Perso (voir [`OVERVIEW`]).
    pub fn is_overview(&self) -> bool {
        self.slug == OVERVIEW
    }
}

/// Accents proposés pour un espace : (clé, nom affiché). Chacun a sa couleur
/// dans app.css (`--orange`…), qui passe 4,5:1 sur les surfaces des deux thèmes.
pub const COLORS: [(&str, &str); 6] = [
    ("orange", "Orange"),
    ("blue", "Bleu"),
    ("green", "Vert"),
    ("violet", "Violet"),
    ("rose", "Rose"),
    ("teal", "Bleu-vert"),
];

/// Icônes proposées pour un espace : (clé dans le sprite, nom affiché).
pub const ICONS: [(&str, &str); 12] = [
    ("home", "Maison"),
    ("building", "Entreprise"),
    ("work", "Travail"),
    ("school", "École"),
    ("book", "Livre"),
    ("code", "Code"),
    ("users", "Groupe"),
    ("heart", "Cœur"),
    ("dumbbell", "Sport"),
    ("music", "Musique"),
    ("plane", "Voyage"),
    ("folder", "Dossier"),
];

/// Au-delà, l'île du haut de l'écran ne tient plus sur un téléphone.
pub const MAX_SPACES: usize = 8;

/// Le nom s'affiche dans l'île : il reste court.
pub const NAME_MAX_CHARS: usize = 24;

/// Retour aux réglages, sur la carte des espaces.
const BACK: &str = "/settings/espaces";

/// Retour aux réglages après une action qui fait quitter l'espace actif
/// (archivé, supprimé, quitté) : l'onglet passe sur `next`, ou sur le premier
/// autre espace en service. Sans cela, l'en-tête de l'onglet garderait
/// l'espace parti.
fn back_leaving(
    ctx: &Ctx,
    headers: &HeaderMap,
    gone: i64,
    next: Option<&str>,
) -> AppResult<Response> {
    if ctx.active.id != gone {
        return Ok(see_other(BACK));
    }
    let slug = next.or_else(|| {
        ctx.spaces
            .iter()
            .find(|s| s.id != gone)
            .map(|s| s.slug.as_str())
    });
    match slug {
        Some(slug) => url::go_to(headers, BACK, slug),
        None => Ok(see_other(BACK)),
    }
}

/// (slug, nom, couleur, icône) des espaces d'un nouveau compte, dans l'ordre.
/// Entreprise reste la dernière : un compte d'école naît sans elle.
const DEFAULTS: [(&str, &str, &str, &str); 3] = [
    ("perso", "Perso", "orange", "home"),
    ("ecole", "École", "blue", "school"),
    ("entreprise", "Entreprise", "green", "work"),
];

/// Crée les espaces d'un compte qui n'en a aucun (première connexion). Un
/// compte qui en a déjà garde les siens : un espace supprimé ne revient pas.
pub async fn ensure_defaults(db: &SqlitePool, user_id: i64) -> AppResult<()> {
    let count = sqlx::query_scalar!("SELECT count(*) FROM spaces WHERE user_id = ?", user_id)
        .fetch_one(db)
        .await?;
    if count > 0 {
        return Ok(());
    }
    let ecole: bool =
        sqlx::query_scalar("SELECT organisation_id IS NOT NULL FROM users WHERE id = ?")
            .bind(user_id)
            .fetch_one(db)
            .await?;
    let nombre = if ecole { 2 } else { DEFAULTS.len() };
    for (position, (slug, name, color, icon)) in (0_i64..).zip(DEFAULTS).take(nombre) {
        // OR IGNORE : deux premières connexions simultanées ne se gênent pas.
        sqlx::query!(
            "INSERT OR IGNORE INTO spaces (user_id, slug, name, color, icon, position) VALUES (?, ?, ?, ?, ?, ?)",
            user_id,
            slug,
            name,
            color,
            icon,
            position
        )
        .execute(db)
        .await?;
        crate::dashboard::layout::poser_la_neuve(db, user_id, slug).await?;
    }
    Ok(())
}

/// Proposer l'espace Entreprise (alternance) : compte d'école qui ne l'a pas,
/// archivé compris, et qui a encore de la place.
pub(crate) fn proposer_entreprise(ctx: &Ctx) -> bool {
    ctx.user.organisation_id.is_some()
        && ctx.spaces.len() < MAX_SPACES
        && !ctx
            .all_spaces()
            .iter()
            .any(|s| s.slug == "entreprise" || s.name.to_lowercase() == "entreprise")
}

/// Page d'où vient une action aussi proposée sur l'Accueil (`?next=/`).
#[derive(Default, Deserialize)]
pub struct Retour {
    next: Option<String>,
    /// « Ajoute l'espace Entreprise et le journal » : allumer aussi Alternance.
    journal: Option<String>,
}

impl Retour {
    /// La page où revenir ; Réglages › Espaces sans précision.
    fn page(&self) -> &str {
        match self.next.as_deref() {
            Some(next) => local_path(Some(next)),
            None => BACK,
        }
    }
}

/// Espaces auxquels un compte a accès, dans l'ordre de son île : les siens,
/// puis les espaces partagés qu'il a rejoints, sous le slug et à la place
/// qu'ils ont chez lui (`space_members`).
pub async fn list(db: &SqlitePool, user_id: i64) -> AppResult<Vec<Space>> {
    let spaces = sqlx::query_as(
        "SELECT id, slug, name, color, icon, archived, auto_mp4, auto_heic_jpeg,
                owner_id, mine, proprietaire,
                1 + (SELECT count(*) FROM space_members p WHERE p.space_id = e.id) AS personnes
           FROM (
               SELECT s.id, s.slug, s.name, s.color, s.icon,
                      s.archived_at IS NOT NULL AS archived, s.auto_mp4, s.auto_heic_jpeg,
                      s.user_id AS owner_id, 1 AS mine, NULL AS proprietaire,
                      s.position AS place
               FROM spaces s
               WHERE s.user_id = ?1 AND s.trash_of IS NULL AND s.deleted_at IS NULL
               UNION ALL
               SELECT s.id, m.slug, s.name, s.color, s.icon,
                      s.archived_at IS NOT NULL, s.auto_mp4, s.auto_heic_jpeg,
                      s.user_id, 0,
                      coalesce('@' || o.username, nullif(o.first_name, '')),
                      m.position
               FROM space_members m JOIN spaces s ON s.id = m.space_id
                                    JOIN users o ON o.id = s.user_id
               WHERE m.user_id = ?1 AND s.deleted_at IS NULL
           ) e
           ORDER BY place, id",
    )
    .bind(user_id)
    .fetch_all(db)
    .await?;
    Ok(spaces)
}

#[derive(Deserialize)]
pub struct SwitchForm {
    pub(crate) slug: String,
    /// Page d'où vient la demande, pour y revenir.
    pub(crate) next: Option<String>,
}

/// `POST /space` : change l'espace actif puis revient sur la page courante,
/// dans le nouvel espace. Depuis htmx (l'île, le balayage), la réponse est un
/// `HX-Location` qui porte le nouvel espace : une redirection garderait
/// l'en-tête de l'onglet, resté sur l'ancien, et la page ne changerait pas.
pub async fn switch(
    ctx: Ctx,
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Form(form): axum::Form<SwitchForm>,
) -> AppResult<Response> {
    let target = ctx
        .spaces
        .iter()
        .find(|s| s.slug == form.slug)
        .ok_or(AppError::NotFound)?;
    ctx.session.insert(ACTIVE_SPACE, &form.slug).await?;
    let next = switch_target(&state, &ctx, target, local_path(form.next.as_deref())).await?;
    url::go_to(&headers, &next, &form.slug)
}

/// La page où arriver en changeant d'espace : la même, dans le nouvel espace,
/// quand elle y a un sens.
async fn switch_target(
    state: &AppState,
    ctx: &Ctx,
    target: &Space,
    next: &str,
) -> AppResult<String> {
    let (path, query) = next.split_once('?').unwrap_or((next, ""));
    // Une note ou un fichier ouvert appartient à l'ancien espace : on revient
    // à la liste ; un fichier de Temporaire, à l'onglet Outils où il attend.
    if path.starts_with("/notes/") {
        return Ok(crate::notes::LISTE.into());
    }
    if let Some(id) = path.strip_prefix("/files/") {
        let temporary = match id.parse::<i64>() {
            // Même requête que `files::keep_in` (cache de sqlx).
            Ok(id) => sqlx::query_scalar!(
                "SELECT size FROM files WHERE id = ? AND user_id = ? AND expires_at IS NOT NULL",
                id,
                ctx.user.id
            )
            .fetch_optional(&state.db)
            .await?
            .is_some(),
            Err(_) => false,
        };
        return Ok(if temporary { "/tools" } else { "/files" }.into());
    }
    // Un outil masqué dans le nouvel espace : son accueil, sans message
    // d'erreur (changer d'espace n'est pas une faute).
    if let Some(tool) = crate::registry::at(path) {
        let tools = crate::registry::load(state, ctx.user.id, target.id).await?;
        if !tools.is_shown(tool.id) && !(tool.id == "files" && tools.notes_seules()) {
            return Ok("/".into());
        }
    }
    // Un dossier appartient à l'ancien espace : on garde « racine » ou
    // « temporaire », un numéro de dossier mène à la racine du nouvel espace
    // (sinon `files::list` renverrait dans l'ancien).
    let kept: Vec<(String, String)> = form_urlencoded::parse(query.as_bytes())
        .filter(|(key, value)| !(key == "dossier" && value.parse::<i64>().is_ok()))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    Ok(if kept.is_empty() {
        path.to_string()
    } else {
        format!(
            "{path}?{}",
            form_urlencoded::Serializer::new(String::new())
                .extend_pairs(kept)
                .finish()
        )
    })
}

// ---------------------------------------------------------------------
// Gestion des espaces (réglages)
// ---------------------------------------------------------------------

/// Couleurs à proposer dans un formulaire : (clé, nom, cochée).
pub fn color_choices(selected: &str) -> Vec<(&'static str, &'static str, bool)> {
    COLORS
        .iter()
        .map(|&(key, label)| (key, label, key == selected))
        .collect()
}

/// Une couleur de [`COLORS`], ou le message du refus.
pub(crate) fn parse_color(raw: &str) -> Result<&'static str, String> {
    COLORS
        .iter()
        .find(|(key, _)| *key == raw)
        .map(|(key, _)| *key)
        .ok_or_else(|| "Couleur inconnue.".into())
}

/// Icônes à proposer dans un formulaire : (clé, nom, cochée).
pub fn icon_choices(selected: &str) -> Vec<(&'static str, &'static str, bool)> {
    ICONS
        .iter()
        .map(|&(key, label)| (key, label, key == selected))
        .collect()
}

/// Couleur et icône proposées pour un nouvel espace : les premières qu'aucun
/// espace n'utilise encore, pour qu'il se distingue dans l'île.
pub fn suggestion(spaces: &[Space]) -> (&'static str, &'static str) {
    let unused = |list: &[(&'static str, &'static str)], used: Vec<&str>| {
        list.iter()
            .map(|(key, _)| *key)
            .find(|key| !used.contains(key))
            .unwrap_or(list[0].0)
    };
    (
        unused(&COLORS, spaces.iter().map(|s| s.color.as_str()).collect()),
        unused(&ICONS, spaces.iter().map(|s| s.icon()).collect()),
    )
}

#[derive(Deserialize)]
pub struct SpaceForm {
    pub(crate) name: String,
    pub(crate) color: String,
    pub(crate) icon: String,
    /// Présent quand le formulaire montre les règles (modification d'un espace).
    pub(crate) rules: Option<String>,
    pub(crate) auto_mp4: Option<String>,
    pub(crate) auto_heic_jpeg: Option<String>,
}

/// Nom, couleur et icône vérifiés.
struct Valid {
    name: String,
    color: &'static str,
    icon: &'static str,
}

/// Vérifie le formulaire. `except` : l'espace modifié, qui peut garder son nom.
fn validate(form: &SpaceForm, spaces: &[Space], except: Option<i64>) -> Result<Valid, String> {
    let name = form.name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err("Donne un nom à l'espace.".into());
    }
    if name.chars().count() > NAME_MAX_CHARS || name.chars().any(char::is_control) {
        return Err(format!(
            "Le nom d'un espace tient en {NAME_MAX_CHARS} caractères."
        ));
    }
    let lower = name.to_lowercase();
    if spaces
        .iter()
        .any(|s| Some(s.id) != except && s.name.to_lowercase() == lower)
    {
        return Err(format!("Un espace s'appelle déjà « {name} »."));
    }
    let color = parse_color(&form.color)?;
    let icon = ICONS
        .iter()
        .find(|(key, _)| *key == form.icon)
        .ok_or("Icône inconnue.")?
        .0;
    Ok(Valid { name, color, icon })
}

/// Identifiant court tiré du nom : minuscules sans accents, chiffres et
/// tirets (« Vie de famille » → `vie-de-famille`). Unique parmi `taken`.
pub(crate) fn new_slug(name: &str, taken: &[&str]) -> String {
    let mut folded = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        let part = match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => "a",
            'ç' => "c",
            'é' | 'è' | 'ê' | 'ë' => "e",
            'î' | 'ï' | 'í' | 'ì' => "i",
            'ô' | 'ö' | 'ó' | 'ò' | 'õ' => "o",
            'ù' | 'û' | 'ü' | 'ú' => "u",
            'ÿ' | 'ý' => "y",
            'ñ' => "n",
            'œ' => "oe",
            'æ' => "ae",
            c if c.is_ascii_alphanumeric() => {
                folded.push(c);
                continue;
            }
            _ => "-",
        };
        folded.push_str(part);
    }
    let words: Vec<&str> = folded.split('-').filter(|w| !w.is_empty()).collect();
    let base: String = words.join("-").chars().take(NAME_MAX_CHARS).collect();
    let base = match base.trim_end_matches('-') {
        "" => "espace".to_string(),
        base => base.to_string(),
    };
    let mut slug = base.clone();
    let mut n = 2;
    while taken.contains(&slug.as_str()) {
        slug = format!("{base}-{n}");
        n += 1;
    }
    slug
}

/// Seul le propriétaire gère un espace (nom, couleur, archivage, suppression,
/// membres) : le serveur le vérifie, le masquage des boutons ne suffit pas.
pub(crate) fn owner_only(space: &Space) -> AppResult<()> {
    if space.mine {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

/// Espaces en service : les archivés ne comptent pas dans la limite.
fn in_service(spaces: &[Space]) -> usize {
    spaces.iter().filter(|s| !s.archived).count()
}

/// Crée un espace. Rend son slug et son nom, ou le refus à montrer. Aussi
/// pour l'API. `spaces` : tous ceux du compte, archivés compris.
pub(crate) async fn create_space(
    db: &SqlitePool,
    user_id: i64,
    spaces: &[Space],
    form: &SpaceForm,
) -> AppResult<Result<(String, String), String>> {
    if in_service(spaces) >= MAX_SPACES {
        return Ok(Err(format!(
            "{MAX_SPACES} espaces au plus : supprimes-en un pour en créer un autre."
        )));
    }
    let valid = match validate(form, spaces, None) {
        Ok(valid) => valid,
        Err(message) => return Ok(Err(message)),
    };
    // Les slugs des espaces archivés restent pris (leurs adresses aussi).
    let taken: Vec<&str> = spaces.iter().map(|s| s.slug.as_str()).collect();
    let slug = new_slug(&valid.name, &taken);
    sqlx::query!(
        "INSERT INTO spaces (user_id, slug, name, color, icon, position)
         VALUES (?, ?, ?, ?, ?, (SELECT coalesce(max(position), -1) + 1 FROM spaces WHERE user_id = ?))",
        user_id,
        slug,
        valid.name,
        valid.color,
        valid.icon,
        user_id
    )
    .execute(db)
    .await?;
    crate::dashboard::layout::poser_la_neuve(db, user_id, &slug).await?;
    Ok(Ok((slug, valid.name)))
}

/// `POST /settings/spaces` : crée un espace et en fait l'espace actif.
pub async fn create(
    ctx: Ctx,
    State(state): State<AppState>,
    Query(retour): Query<Retour>,
    headers: HeaderMap,
    axum::Form(form): axum::Form<SpaceForm>,
) -> AppResult<Response> {
    match create_space(&state.db, ctx.user.id, &ctx.all_spaces(), &form).await? {
        Ok((slug, name)) => {
            ctx.session.insert(ACTIVE_SPACE, &slug).await?;
            let journal = retour.journal.is_some();
            if journal {
                crate::settings::modules::regler_alternance(&state.db, ctx.user.id, true).await?;
            }
            let suite = if journal { ", journal allumé" } else { "" };
            ctx.flash_ok(format!("Espace « {name} » créé{suite}"))
                .await?;
            // L'onglet passe sur le nouvel espace (pas seulement la session).
            url::go_to(&headers, retour.page(), &slug)
        }
        Err(message) => {
            ctx.flash_error(message).await?;
            Ok(see_other(retour.page()))
        }
    }
}

/// L'espace a un autre membre, ou une invitation en attente.
pub(crate) async fn vu_par_d_autres(db: &SqlitePool, id: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM space_members WHERE space_id = ?1)
             OR EXISTS (SELECT 1 FROM space_invitations WHERE space_id = ?1)",
    )
    .bind(id)
    .fetch_one(db)
    .await
}

/// Change le nom, la couleur, l'icône et, si le formulaire les porte, les
/// règles d'un espace (propriétaire seulement). Rend le message à montrer,
/// ou le refus. Aussi pour l'API.
pub(crate) async fn update_space(
    db: &SqlitePool,
    user_id: i64,
    spaces: &[Space],
    space: &Space,
    form: &SpaceForm,
) -> AppResult<Result<String, String>> {
    owner_only(space)?;
    let id = space.id;
    let valid = match validate(form, spaces, Some(id)) {
        Ok(valid) => valid,
        Err(message) => return Ok(Err(message)),
    };
    // Un nom que d'autres voient (membres, invités) ; un espace à soi s'appelle
    // comme on veut, jusqu'à la première invitation (`invite_to`).
    if crate::mots::interdit(&valid.name) && vu_par_d_autres(db, id).await? {
        return Ok(Err(crate::mots::REFUS.into()));
    }
    sqlx::query!(
        "UPDATE spaces SET name = ?, color = ?, icon = ? WHERE id = ? AND user_id = ?",
        valid.name,
        valid.color,
        valid.icon,
        id,
        user_id
    )
    .execute(db)
    .await?;
    if form.rules.is_some() {
        let (mp4, heic) = (form.auto_mp4.is_some(), form.auto_heic_jpeg.is_some());
        sqlx::query!(
            "UPDATE spaces SET auto_mp4 = ?, auto_heic_jpeg = ? WHERE id = ? AND user_id = ?",
            mp4,
            heic,
            id,
            user_id
        )
        .execute(db)
        .await?;
    }
    Ok(Ok(if valid.name == space.name {
        format!("Espace « {} » modifié", valid.name)
    } else {
        format!("« {} » s'appelle maintenant « {} »", space.name, valid.name)
    }))
}

/// `POST /settings/spaces/{id}` : renomme un espace, change sa couleur ou son icône.
pub async fn update(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<SpaceForm>,
) -> AppResult<Response> {
    let space = ctx.space_by_id(id).ok_or(AppError::NotFound)?;
    match update_space(&state.db, ctx.user.id, &ctx.all_spaces(), space, &form).await? {
        Ok(message) => ctx.flash_ok(message).await?,
        Err(message) => ctx.flash_error(message).await?,
    }
    Ok(see_other(BACK))
}

/// `POST /settings/spaces/{id}/couleur` : la couleur seule, en un geste depuis
/// Personnaliser. Le nom, l'icône et les règles ne sont ni envoyés ni écrits.
pub async fn update_color(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<crate::settings::profile::CouleurForm>,
) -> AppResult<Response> {
    let space = ctx.space_by_id(id).ok_or(AppError::NotFound)?;
    owner_only(space)?;
    let color = parse_color(&form.color).map_err(AppError::BadRequest)?;
    sqlx::query("UPDATE spaces SET color = ? WHERE id = ? AND user_id = ?")
        .bind(color)
        .bind(id)
        .bind(ctx.user.id)
        .execute(&state.db)
        .await?;
    ctx.flash_ok(format!("Couleur de « {} » enregistrée", space.name))
        .await?;
    Ok(see_other(crate::settings::display::PERSONNALISER))
}

/// Archive un espace (pas Perso, propriétaire seulement). Il quitte le
/// sélecteur, les listes et la vue d'ensemble ; son contenu reste cherchable
/// par la palette. Rend le message à montrer, ou le refus. Aussi pour l'API.
pub(crate) async fn archive_space(
    db: &SqlitePool,
    user_id: i64,
    spaces: &[Space],
    space: &Space,
) -> AppResult<Result<String, String>> {
    owner_only(space)?;
    if space.archived {
        return Ok(Err(format!("{} est déjà archivé.", space.name)));
    }
    if space.is_overview() || in_service(spaces) <= 1 {
        return Ok(Err(format!("{} ne s'archive pas.", space.name)));
    }
    let now = crate::time::now();
    sqlx::query!(
        "UPDATE spaces SET archived_at = ? WHERE id = ? AND user_id = ?",
        now,
        space.id,
        user_id
    )
    .execute(db)
    .await?;
    Ok(Ok(format!(
        "{} archivé : il n'est plus dans le sélecteur, ses notes restent cherchables",
        space.name
    )))
}

/// `POST /settings/spaces/{id}/archive` : archive un espace, qui se rouvre ou
/// se restaure depuis Réglages.
pub async fn archive(
    ctx: Ctx,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let space = ctx
        .spaces
        .iter()
        .find(|s| s.id == id)
        .ok_or(AppError::NotFound)?;
    match archive_space(&state.db, ctx.user.id, &ctx.all_spaces(), space).await? {
        Ok(message) => {
            // L'espace actif part : on revient au premier espace en service.
            if ctx.active.id == id {
                ctx.session.remove::<String>(ACTIVE_SPACE).await?;
            }
            ctx.flash_ok(message).await?;
            back_leaving(&ctx, &headers, id, None)
        }
        Err(message) => {
            ctx.flash_error(message).await?;
            Ok(see_other(BACK))
        }
    }
}

/// Remet un espace archivé en service (propriétaire seulement). Rend le
/// message à montrer, ou le refus. Aussi pour l'API.
pub(crate) async fn unarchive_space(
    db: &SqlitePool,
    user_id: i64,
    spaces: &[Space],
    space: &Space,
) -> AppResult<Result<String, String>> {
    owner_only(space)?;
    if !space.archived {
        return Ok(Err(format!("{} n'est pas archivé.", space.name)));
    }
    if in_service(spaces) >= MAX_SPACES {
        return Ok(Err(format!(
            "{MAX_SPACES} espaces au plus : archive ou supprime-en un pour restaurer {}.",
            space.name
        )));
    }
    sqlx::query!(
        "UPDATE spaces SET archived_at = NULL WHERE id = ? AND user_id = ?",
        space.id,
        user_id
    )
    .execute(db)
    .await?;
    Ok(Ok(format!(
        "{} est de retour dans le sélecteur",
        space.name
    )))
}

#[derive(Deserialize)]
pub struct RestoreForm {
    /// Page d'où vient la demande (le bandeau d'un espace archivé), pour y
    /// revenir ; Réglages sans précision.
    next: Option<String>,
}

/// `POST /settings/spaces/{id}/restore` : remet un espace archivé en service.
pub async fn restore(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<RestoreForm>,
) -> AppResult<Response> {
    let space = ctx
        .archived
        .iter()
        .find(|s| s.id == id)
        .ok_or(AppError::NotFound)?;
    match unarchive_space(&state.db, ctx.user.id, &ctx.all_spaces(), space).await? {
        Ok(message) => ctx.flash_ok(message).await?,
        Err(message) => ctx.flash_error(message).await?,
    }
    Ok(see_other(match form.next.as_deref() {
        Some(next) => local_path(Some(next)),
        None => BACK,
    }))
}

/// Ce que contient un espace, pour prévenir avant de le supprimer.
pub struct Content {
    pub files: i64,
    /// Taille totale des fichiers, en octets.
    pub bytes: i64,
    pub notes: i64,
    pub tasks: i64,
    pub calendars: i64,
}

impl Content {
    /// Tout le contenu de l'espace, quel qu'en soit l'auteur ; seuls les
    /// agendas sont comptés pour `user_id`, qui les a ajoutés.
    pub async fn of(db: &SqlitePool, user_id: i64, space_id: i64) -> AppResult<Self> {
        let files = sqlx::query!(
            r#"SELECT count(*) AS "n!: i64", coalesce(sum(size), 0) AS "bytes!: i64"
               FROM files WHERE space_id = ?"#,
            space_id
        )
        .fetch_one(db)
        .await?;
        let notes = sqlx::query_scalar!("SELECT count(*) FROM notes WHERE space_id = ?", space_id)
            .fetch_one(db)
            .await?;
        let tasks = sqlx::query_scalar!("SELECT count(*) FROM tasks WHERE space_id = ?", space_id)
            .fetch_one(db)
            .await?;
        let calendars = sqlx::query_scalar!(
            "SELECT count(*) FROM calendar_sources WHERE user_id = ? AND space_id = ?",
            user_id,
            space_id
        )
        .fetch_one(db)
        .await?;
        Ok(Self {
            files: files.n,
            bytes: files.bytes,
            notes,
            tasks,
            calendars,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.files + self.notes + self.tasks + self.calendars == 0
    }

    /// « 3 fichiers (1,2 Go), 12 notes et 1 agenda »
    pub fn summary(&self) -> String {
        let count = |n: i64, one: &str, many: &str| match n {
            0 => None,
            1 => Some(format!("1 {one}")),
            n => Some(format!("{n} {many}")),
        };
        let parts: Vec<String> = [
            count(self.files, "fichier", "fichiers")
                .map(|f| format!("{f} ({})", files::human_size(self.bytes))),
            count(self.notes, "note", "notes"),
            count(self.tasks, "tâche", "tâches"),
            count(self.calendars, "agenda", "agendas"),
        ]
        .into_iter()
        .flatten()
        .collect();
        match parts.as_slice() {
            [] => String::new(),
            [one] => one.clone(),
            [rest @ .., last] => format!("{} et {last}", rest.join(", ")),
        }
    }
}

#[derive(Template)]
#[template(path = "settings/space_delete.html")]
struct DeletePage {
    shell: Shell,
    space: Space,
    /// Espaces qui peuvent recevoir le contenu.
    others: Vec<Space>,
    content: Content,
    /// Jours de garde de la corbeille : le réglage du propriétaire, qui seul
    /// supprime un espace.
    keep_days: i64,
}

/// `GET /settings/spaces/{id}/delete` : confirmation, avec ce que contient
/// l'espace et la proposition de transférer ce contenu dans un autre. Pour
/// Perso, la page explique pourquoi il ne se supprime pas.
pub async fn delete_page(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let space = ctx.space_by_id(id).cloned().ok_or(AppError::NotFound)?;
    owner_only(&space)?;
    // Seuls les espaces du propriétaire peuvent recevoir le contenu.
    let others = ctx
        .spaces
        .iter()
        .filter(|s| s.id != id && s.mine)
        .cloned()
        .collect();
    let content = Content::of(&state.db, ctx.user.id, id).await?;
    let page = DeletePage {
        space,
        others,
        content,
        keep_days: ctx.user.trash_days,
        shell: ctx.shell("settings").await?,
    };
    Ok(web::html(page))
}

#[derive(Deserialize)]
pub struct DeleteForm {
    /// `move` : le contenu passe dans l'espace `target` ; `delete` : il est
    /// supprimé avec l'espace.
    #[serde(default)]
    content: String,
    target: Option<i64>,
}

/// Ce que dit une suppression d'espace réussie.
pub(crate) struct Removed {
    pub(crate) message: String,
    /// Espace qui a reçu le contenu : l'espace actif y passe.
    pub(crate) next_active: Option<String>,
}

/// Fait passer tout le contenu d'un espace dans `target`, y compris les
/// envois en cours et les conversions de `user_id`, le propriétaire.
async fn transfer_content(db: &SqlitePool, user_id: i64, id: i64, target: i64) -> AppResult<()> {
    let folders: Vec<crate::folders::Folder> = sqlx::query!(
        r#"SELECT id AS "id!", space_id, parent_id, name FROM folders
                   WHERE space_id = ? OR space_id = ?"#,
        id,
        target
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|row| crate::folders::Folder {
        id: row.id,
        space_id: row.space_id,
        parent_id: row.parent_id,
        name: row.name,
    })
    .collect();
    let mut tx = db.begin().await?;
    // Ses dossiers suivent leur contenu. Un nom déjà pris dans l'espace
    // qui les reçoit devient « Math (2) » ; les sous-dossiers gardent
    // leur dossier parent, donc leur nom.
    let mut taken = crate::folders::neighbours(&folders, target, None, None);
    for folder in folders.iter().filter(|f| f.space_id == id && f.is_top()) {
        let name = crate::folders::free_name(&taken, &folder.name);
        sqlx::query!(
            "UPDATE folders SET space_id = ?, name = ? WHERE id = ?",
            target,
            name,
            folder.id
        )
        .execute(&mut *tx)
        .await?;
        taken.push(name);
    }
    sqlx::query!(
        "UPDATE folders SET space_id = ? WHERE space_id = ?",
        target,
        id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE notes SET space_id = ? WHERE space_id = ?",
        target,
        id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE tasks SET space_id = ? WHERE space_id = ?",
        target,
        id
    )
    .execute(&mut *tx)
    .await?;
    groupe::effacer_confies(&mut tx, id).await?;
    // Un agenda du groupe redevient privé : l'espace d'arrivée a ses propres
    // membres. Ceux des autres sont déjà revenus chez eux (`vider`).
    sqlx::query!(
        "UPDATE calendar_sources SET space_id = ?, partagee = 0 WHERE space_id = ? AND user_id = ?",
        target,
        id,
        user_id
    )
    .execute(&mut *tx)
    .await?;
    // Événements de dashu : ceux des membres sont déjà revenus dans
    // leur Perso (remove_member) ; ceux du propriétaire suivent.
    sqlx::query!(
        "UPDATE events SET space_id = ? WHERE space_id = ?",
        target,
        id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE files SET space_id = ? WHERE space_id = ?",
        target,
        id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE uploads SET space_id = ? WHERE space_id = ? AND user_id = ?",
        target,
        id,
        user_id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE jobs SET space_id = ? WHERE space_id = ? AND user_id = ?",
        target,
        id,
        user_id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE tableaux SET space_id = ? WHERE space_id = ?")
        .bind(target)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    // Deux paquets de fiches d'un espace n'ont jamais le même nom (0065).
    let mut taken: Vec<String> =
        sqlx::query_scalar("SELECT nom FROM rev_paquets WHERE space_id = ?")
            .bind(target)
            .fetch_all(&mut *tx)
            .await?;
    let decks: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, nom FROM rev_paquets WHERE space_id = ? ORDER BY id")
            .bind(id)
            .fetch_all(&mut *tx)
            .await?;
    for (deck, name) in decks {
        let name = crate::folders::free_name(&taken, &name);
        sqlx::query("UPDATE rev_paquets SET space_id = ?, nom = ? WHERE id = ?")
            .bind(target)
            .bind(&name)
            .bind(deck)
            .execute(&mut *tx)
            .await?;
        taken.push(name);
    }
    tx.commit().await?;
    Ok(())
}

/// Supprime un espace (propriétaire seulement, jamais Perso) : `content` vaut
/// `move`, et tout passe dans l'espace `target`, ou `delete`, et tout part
/// avec lui dans la corbeille. Rend ce qu'il faut dire, ou le refus. Aussi
/// pour l'API.
pub(crate) async fn delete_space(
    state: &AppState,
    who: crate::trash::Who<'_>,
    spaces: &[Space],
    space: &Space,
    content: &str,
    target: Option<i64>,
) -> AppResult<Result<Removed, String>> {
    let db = &state.db;
    owner_only(space)?;
    if space.is_overview() {
        return Ok(Err(format!(
            "«\u{a0}{}\u{a0}» ne se supprime pas\u{a0}: son agenda réunit ceux de tous les espaces.",
            space.name
        )));
    }
    // Supprimer un espace archivé ne retire rien au sélecteur.
    if !space.archived && in_service(spaces) <= 1 {
        return Ok(Err("Il faut garder au moins un espace.".into()));
    }
    let id = space.id;

    // Les choix sont vérifiés avant de toucher à quoi que ce soit.
    let target = match content {
        "move" => Some(
            target
                .filter(|&target| target != id)
                .and_then(|target| spaces.iter().find(|s| s.id == target))
                .filter(|s| s.mine)
                .ok_or_else(|| AppError::BadRequest("Espace de destination inconnu.".into()))?,
        ),
        "delete" => None,
        _ => {
            return Err(AppError::BadRequest(
                "Choisis quoi faire du contenu de l'espace.".into(),
            ));
        }
    };

    // Les membres s'en vont d'abord : leurs agendas rentrent dans leur Perso
    // et leurs liens de partage vers l'espace sont révoqués.
    vider(db, id).await?;
    state.live.acces_revus(db).await;

    Ok(Ok(match target {
        Some(target) => {
            transfer_content(db, who.user, id, target.id).await?;
            // L'espace, vide, part dans la corbeille.
            crate::trash::space(db, who, id).await?;
            Removed {
                message: format!(
                    "Espace « {} » mis dans la corbeille : son contenu est maintenant dans « {} »",
                    space.name, target.name
                ),
                next_active: Some(target.slug.clone()),
            }
        }
        None => {
            // L'espace et tout son contenu partent dans la corbeille : 30 jours
            // pour le restaurer (voir src/trash).
            crate::trash::space(db, who, id).await?;
            Removed {
                message: format!(
                    "Espace « {} » mis dans la corbeille avec son contenu (Fichiers › Corbeille)",
                    space.name
                ),
                next_active: None,
            }
        }
    }))
}

/// `POST /settings/spaces/{id}/delete`
pub async fn delete(
    ctx: Ctx,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<DeleteForm>,
) -> AppResult<Response> {
    let space = ctx.space_by_id(id).cloned().ok_or(AppError::NotFound)?;
    let who = crate::trash::Who::site(ctx.user.id);
    let all = ctx.all_spaces();
    let removed = match delete_space(&state, who, &all, &space, &form.content, form.target).await? {
        Ok(removed) => removed,
        Err(message) => {
            ctx.flash_error(message).await?;
            return Ok(see_other(BACK));
        }
    };

    // L'espace actif vient de disparaître : on passe à celui qui a reçu le
    // contenu, ou au premier.
    if ctx.active.id == id {
        match &removed.next_active {
            Some(slug) => ctx.session.insert(ACTIVE_SPACE, slug).await?,
            None => {
                ctx.session.remove::<String>(ACTIVE_SPACE).await?;
            }
        }
    }
    ctx.flash_ok(removed.message.clone()).await?;
    back_leaving(&ctx, &headers, id, removed.next_active.as_deref())
}

// ---------------------------------------------------------------------
// Membres et invitations (SPEC, « Espaces partagés »)
// ---------------------------------------------------------------------

/// « Prénom Nom », ou l'adresse tant que le profil est vide. Aussi utilisée
/// par les réglages (invitations reçues, « Partagé par … »).
pub(crate) fn person_name(first_name: &str, last_name: &str, email: &str) -> String {
    let name = format!("{first_name} {last_name}");
    match name.trim() {
        "" => email.to_string(),
        name => name.to_string(),
    }
}

/// Le nom d'un autre compte : « Prénom Nom », sinon `@nom`, sinon un texte
/// neutre. Jamais son adresse. Pour soi-même, voir [`personne`].
pub(crate) fn nom_vu_par_un_autre(first: &str, last: &str, username: Option<&str>) -> String {
    match person_name(first, last, "").as_str() {
        "" => username.map_or_else(|| "Un compte".to_string(), |nom| format!("@{nom}")),
        name => name.to_string(),
    }
}

/// Comme [`nom_vu_par_un_autre`], pour un compte dont on n'a lu que le
/// prénom et le nom : le nom d'utilisateur n'est lu que si les deux sont vides.
pub(crate) async fn nom_du_compte(
    db: &SqlitePool,
    id: i64,
    first: &str,
    last: &str,
) -> sqlx::Result<String> {
    let username = if person_name(first, last, "").is_empty() {
        crate::noms::reglages(db, id).await?.0
    } else {
        None
    };
    Ok(nom_vu_par_un_autre(first, last, username.as_deref()))
}

/// Un compte affiché sur la page Membres, ou renvoyé par l'API. L'adresse
/// n'est donnée qu'à la personne elle-même : jamais aux autres membres.
#[derive(Serialize)]
pub struct Person {
    pub id: i64,
    pub name: String,
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

impl Person {
    /// `@nom`, sauf s'il fait déjà le nom affiché.
    pub fn arobase(&self) -> Option<String> {
        let nom = format!("@{}", self.username.as_deref()?);
        (nom != self.name).then_some(nom)
    }

    /// L'adresse, pour la personne elle-même et si elle ne fait pas déjà
    /// le nom affiché.
    pub fn adresse(&self) -> Option<&str> {
        self.email.as_deref().filter(|e| *e != self.name)
    }
}

/// Un membre s'en va, de lui-même ou retiré, et l'espace perd sa trace chez
/// lui, en une seule transaction :
///
/// * sa ligne `space_members` disparaît (l'accès se coupe à la requête
///   suivante) ;
/// * ses agendas et ses événements rattachés à l'espace rentrent dans son Perso ;
///   un agenda partagé avec le groupe y reste, confié au propriétaire
///   (voir `calendar::groupe`) ;
/// * les liens de partage qu'il a créés vers des fichiers de l'espace sont
///   révoqués ;
/// * si l'espace était son espace « moment », ce réglage revient au défaut.
///
/// Ce qu'il a créé reste dans l'espace ; ses fichiers y comptent désormais dans
/// la place du propriétaire (`files::quota::fichiers_comptes`), rien à écrire.
pub(crate) async fn remove_member(db: &SqlitePool, space_id: i64, user_id: i64) -> AppResult<()> {
    let now = crate::time::now();
    let mut tx = db.begin().await?;
    sqlx::query!(
        "DELETE FROM space_members WHERE space_id = ? AND user_id = ?",
        space_id,
        user_id
    )
    .execute(&mut *tx)
    .await?;
    groupe::confier(&mut tx, user_id, Some(space_id)).await?;
    sqlx::query!(
        "UPDATE calendar_sources
         SET space_id = (SELECT id FROM spaces WHERE user_id = ?1 AND slug = 'perso')
         WHERE user_id = ?1 AND space_id = ?2
           AND EXISTS (SELECT 1 FROM spaces WHERE user_id = ?1 AND slug = 'perso')",
        user_id,
        space_id
    )
    .execute(&mut *tx)
    .await?;
    // Ses événements de dashu aussi : ils sont à lui, comme ses agendas.
    sqlx::query!(
        "UPDATE events
         SET space_id = (SELECT id FROM spaces WHERE user_id = ?1 AND slug = 'perso')
         WHERE user_id = ?1 AND space_id = ?2
           AND EXISTS (SELECT 1 FROM spaces WHERE user_id = ?1 AND slug = 'perso')",
        user_id,
        space_id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE share_links SET revoked_at = ?
         WHERE user_id = ? AND revoked_at IS NULL
           AND file_id IN (SELECT id FROM files WHERE space_id = ?)",
        now,
        user_id,
        space_id
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE users SET moment_space = NULL WHERE id = ? AND moment_space = ?",
        user_id,
        space_id
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Le groupe s'arrête (espace supprimé, ou rendu à son seul propriétaire) : tous
/// les membres s'en vont, chacun avec ses agendas, même partagés.
pub(crate) async fn vider(db: &SqlitePool, space_id: i64) -> AppResult<()> {
    let mut conn = db.begin().await?;
    groupe::rendre(&mut conn, space_id).await?;
    conn.commit().await?;
    let members = sqlx::query_scalar!(
        r#"SELECT user_id AS "user_id!: i64" FROM space_members WHERE space_id = ?"#,
        space_id
    )
    .fetch_all(db)
    .await?;
    for member in members {
        remove_member(db, space_id, member).await?;
    }
    Ok(())
}

/// Adresse de la page Membres d'un espace.
fn members_url(space_id: i64) -> String {
    format!("/settings/spaces/{space_id}/members")
}

#[derive(Template)]
#[template(path = "settings/space_members.html")]
struct MembersPage {
    shell: Shell,
    space: Space,
    owner: Person,
    members: Vec<Person>,
    /// Invitations en attente : (identifiant de l'invitation, invité).
    pending: Vec<(i64, Person)>,
    /// Encore nommé comme à sa création : le formulaire demande un nom.
    a_nommer: bool,
    essai: Essai,
    /// Les agendas partagés avec le groupe (`calendar::groupe`) ; `None` :
    /// l'Agenda est coupé, ou l'espace archivé.
    agendas: Option<Vec<groupe::Partage>>,
    /// Ce que devient ce que le compte a envoyé dans ce groupe s'il le quitte
    /// (`phrase_depart`) ; `None` : il est propriétaire, ou n'y a rien envoyé.
    depart: Option<String>,
    /// Pour le propriétaire : ce que coûte à sa place le retrait d'un membre
    /// (`phrase_retrait`), par numéro de compte ; absent : rien envoyé.
    retraits: HashMap<i64, String>,
}

/// Les fichiers d'un membre dans un groupe : nombre, octets, et combien sont
/// dans la corbeille du groupe.
type Laisses = (i64, i64, i64);

/// Ce que chacun a envoyé dans le groupe, corbeille du groupe comprise, par
/// numéro de compte : ce qui y restera, et comptera dans la place du
/// propriétaire (`files::quota`), s'il n'en est plus membre.
async fn fichiers_par_membre(db: &SqlitePool, space: i64) -> AppResult<HashMap<i64, Laisses>> {
    // raccourci : requête sans macro (pas de vérification à la compilation,
    // `.sqlx/` inchangé) ; à passer en `query!` à la prochaine régénération.
    let lignes: Vec<(i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT user_id, count(*), coalesce(sum(size), 0), count(deleted_at) FROM files
         WHERE expires_at IS NULL
           AND space_id IN (SELECT id FROM spaces WHERE id = ?1 OR trash_of = ?1)
         GROUP BY user_id",
    )
    .bind(space)
    .fetch_all(db)
    .await?;
    Ok(lignes
        .into_iter()
        .map(|(user, n, octets, corbeille)| (user, (n, octets, corbeille)))
        .collect())
}

/// La phrase ajoutée à la confirmation de départ.
fn phrase_depart((n, octets, corbeille): Laisses) -> String {
    let taille = files::quota::size_label(octets);
    // Tout est déjà dans la corbeille du groupe, ou une partie.
    let (ou, dont) = match corbeille {
        0 => ("le groupe", String::new()),
        c if c == n => ("la corbeille du groupe", String::new()),
        c => (
            "le groupe",
            format!(", dont {c} dans la corbeille du groupe"),
        ),
    };
    if n == 1 {
        format!(
            "Ton fichier ({taille}) reste dans {ou}, ne comptera plus dans ta place, et tu ne pourras plus l'ouvrir ni le supprimer."
        )
    } else {
        format!(
            "Tes {n} fichiers ({taille}{dont}) restent dans {ou}, ne compteront plus dans ta place, et tu ne pourras plus les ouvrir ni les supprimer."
        )
    }
}

/// La phrase ajoutée à la confirmation du créateur qui retire un membre.
fn phrase_retrait((n, octets, _): Laisses) -> String {
    let taille = files::quota::size_label(octets);
    if n == 1 {
        format!("Son fichier ({taille}) comptera dans ta place.")
    } else {
        format!("Ses {n} fichiers ({taille}) compteront dans ta place.")
    }
}

impl MembersPage {
    /// Titre de la page, avant le nom de l'espace.
    fn titre(&self) -> &'static str {
        if self.agendas.is_some() {
            "Membres et agenda"
        } else {
            "Membres"
        }
    }
}

/// Ce que le formulaire « Inviter » remontre quand tout n'est pas passé ; vide
/// à la première ouverture.
#[derive(Default)]
struct Essai {
    /// Le nom proposé pour l'espace.
    nom: String,
    /// Le contenu du champ : seulement ce qui reste à inviter.
    membre: String,
    message: String,
    /// (saisie, ce qui ne va pas).
    a_corriger: Vec<(String, String)>,
    /// Adresses sans compte à qui offrir un coupon (`parrainage`).
    a_offrir: Vec<String>,
}

/// Qui a accès à un espace.
pub(crate) struct Roster {
    pub(crate) owner: Person,
    pub(crate) members: Vec<Person>,
    /// Invitations en attente : (identifiant de l'invitation, invité). Vide
    /// pour un membre : elles ne regardent que le propriétaire.
    pub(crate) pending: Vec<(i64, Person)>,
}

impl Roster {
    /// « Inès, Sami et 2 autres » : les personnes de l'espace, sans `moi`.
    /// Vide si `moi` y est sans personne d'autre.
    pub(crate) fn avec(&self, moi: i64) -> String {
        let noms: Vec<&str> = std::iter::once(&self.owner)
            .chain(&self.members)
            .filter(|p| p.id != moi)
            .map(|p| p.name.as_str())
            .collect();
        match noms.as_slice() {
            [] => String::new(),
            [a] => (*a).to_string(),
            [a, b] => format!("{a} et {b}"),
            [a, b, c] => format!("{a}, {b} et {c}"),
            [a, b, reste @ ..] => format!("{a}, {b} et {} autres", reste.len()),
        }
    }
}

/// Un compte tel que `roster` le lit : numéro, adresse, prénom, nom, nom
/// d'utilisateur.
type Ligne = (i64, String, String, String, Option<String>);

/// Le compte vu par `viewer` : son nom (prénom et nom, sinon `@nom`, sinon
/// « Compte sans nom ») et son adresse seulement si c'est lui.
fn personne(viewer: i64, (id, email, first, last, username): Ligne) -> Person {
    let name = match person_name(&first, &last, "").as_str() {
        "" => match (&username, id == viewer) {
            (Some(nom), _) => format!("@{nom}"),
            (None, true) => email.clone(),
            (None, false) => "Compte sans nom".to_string(),
        },
        name => name.to_string(),
    };
    Person {
        id,
        name,
        username,
        email: (id == viewer).then_some(email),
    }
}

/// Le propriétaire, les membres et les invitations en attente d'un espace,
/// vus par `viewer`. Perso n'a pas de membres (404). Aussi pour l'API.
pub(crate) async fn roster(db: &SqlitePool, space: &Space, viewer: i64) -> AppResult<Roster> {
    if space.is_overview() {
        return Err(AppError::NotFound);
    }
    let id = space.id;
    let owner: Ligne =
        sqlx::query_as("SELECT id, email, first_name, last_name, username FROM users WHERE id = ?")
            .bind(space.owner_id)
            .fetch_one(db)
            .await?;
    let members: Vec<Ligne> = sqlx::query_as(
        "SELECT u.id, u.email, u.first_name, u.last_name, u.username
           FROM space_members m JOIN users u ON u.id = m.user_id
           WHERE m.space_id = ? ORDER BY m.joined_at, u.id",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    // Les invitations ne regardent que le propriétaire.
    let pending: Vec<(i64, i64, String, Option<String>)> = if space.mine {
        sqlx::query_as(
            "SELECT i.id, u.id, u.email, u.username
               FROM space_invitations i JOIN users u ON u.id = i.user_id
               WHERE i.space_id = ? ORDER BY i.id",
        )
        .bind(id)
        .fetch_all(db)
        .await?
    } else {
        Vec::new()
    };
    Ok(Roster {
        owner: personne(viewer, owner),
        members: members.into_iter().map(|m| personne(viewer, m)).collect(),
        pending: pending
            .into_iter()
            // Seulement le `@nom` tant que la personne n'a pas accepté. Sans
            // `@nom`, c'est par son adresse que `viewer` l'a invitée : un `@nom`
            // se change mais ne s'efface jamais (`noms::choisir`), et l'adresse
            // d'un compte ne change pas. Lui rendre ce qu'il a tapé ne révèle rien.
            .map(|(inv, id, email, nom)| {
                let tapee = nom.is_none().then(|| email.clone());
                let sans_nom = (id, email, String::new(), String::new(), nom);
                let mut invite = personne(viewer, sans_nom);
                if let Some(adresse) = tapee {
                    invite.name = adresse;
                }
                (inv, invite)
            })
            .collect(),
    })
}

/// Avec qui l'espace ouvert est partagé, sur son Accueil.
pub(crate) struct Personnes {
    /// « Inès et Sami », sans le compte connecté ; vide s'il n'y a personne.
    pub(crate) avec: String,
    /// Invitations en attente (vues du propriétaire seulement).
    pub(crate) attente: usize,
}

/// `None` dans Perso et dans un espace archivé, où l'on n'invite personne.
pub(crate) async fn personnes(db: &SqlitePool, ctx: &Ctx) -> AppResult<Option<Personnes>> {
    if ctx.active.is_overview() || ctx.active.archived {
        return Ok(None);
    }
    let roster = roster(db, &ctx.active, ctx.user.id).await?;
    Ok(Some(Personnes {
        avec: roster.avec(ctx.user.id),
        attente: roster.pending.len(),
    }))
}

/// `GET /settings/spaces/{id}/members` : le propriétaire, les membres et les
/// invitations en attente. Perso n'a pas de page Membres.
pub async fn members_page(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let space = ctx.space_by_id(id).cloned().ok_or(AppError::NotFound)?;
    page_membres(&ctx, &state.db, space, Essai::default()).await
}

async fn page_membres(
    ctx: &Ctx,
    db: &SqlitePool,
    space: Space,
    essai: Essai,
) -> AppResult<Response> {
    let Roster {
        owner,
        members,
        pending,
    } = roster(db, &space, ctx.user.id).await?;
    let agendas = if space.archived || ctx.tools.is_cut("calendar") {
        None
    } else {
        Some(groupe::partages(db, &space, ctx.user.id).await?)
    };
    let mut laisses = fichiers_par_membre(db, space.id).await?;
    let page = MembersPage {
        agendas,
        a_nommer: a_nommer(db, &space).await?,
        depart: if space.mine {
            None
        } else {
            laisses.remove(&ctx.user.id).map(phrase_depart)
        },
        retraits: if space.mine {
            laisses
                .into_iter()
                .map(|(user, l)| (user, phrase_retrait(l)))
                .collect()
        } else {
            HashMap::new()
        },
        essai,
        owner,
        members,
        pending,
        space,
        shell: ctx.shell("settings").await?,
    };
    Ok(web::html(page))
}

#[derive(Template)]
#[template(path = "settings/_recherche.html")]
struct SearchFragment {
    /// (nom d'utilisateur, nom civil ou vide) ; `None` : la limite de recherches
    /// est atteinte.
    noms: Option<Vec<(String, String)>>,
}

#[derive(Deserialize)]
pub struct SearchQuery {
    #[serde(default)]
    membre: String,
}

/// `GET /settings/spaces/{id}/chercher?membre=` : les comptes que le
/// propriétaire peut inviter, par leur nom d'utilisateur (voir
/// [`noms::chercher`]). Rien en dessous de 3 signes ; au plus 60 recherches
/// par heure.
pub async fn search(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<SearchQuery>,
) -> AppResult<Response> {
    let space = ctx.space_by_id(id).ok_or(AppError::NotFound)?;
    owner_only(space)?;
    if space.is_overview() || space.archived {
        return Err(AppError::NotFound);
    }
    if noms::normaliser(&query.membre).is_none() {
        return Ok(Html("").into_response());
    }
    let found = if noms::recherche_permise(&state.db, ctx.user.id).await? {
        Some(
            noms::chercher(
                &state.db,
                ctx.user.id,
                ctx.user.organisation_id,
                id,
                &query.membre,
            )
            .await?,
        )
    } else {
        None
    };
    Ok(web::html(SearchFragment { noms: found }))
}

#[derive(Default, Deserialize)]
pub struct InviteForm {
    /// Une adresse ou un `@nom` (le champ s'appelait `email`), ou une liste
    /// (voir [`decouper`]).
    #[serde(alias = "email")]
    pub membre: String,
    /// Le `@nom` choisi dans les résultats de la recherche : lui seul est
    /// invité.
    #[serde(default)]
    pub choisi: Option<String>,
    /// Le nom à donner à l'espace, s'il porte encore celui de sa création.
    #[serde(default)]
    pub nom: Option<String>,
    /// La page ouverte derrière la fenêtre « Inviter », pour y revenir ; la
    /// page Membres sans précision.
    #[serde(default)]
    pub page: Option<String>,
}

/// Une invitation refusée ; `Display` donne le texte à montrer.
#[derive(Debug)]
pub(crate) enum Refus {
    /// Ne dit pas si la personne a un compte.
    Neutre(&'static str),
    /// Plafond d'invitations ou de recherches atteint.
    Epuise(&'static str),
    /// Déjà propriétaire, membre ou invitée.
    Deja(String),
    /// Aucun compte à cette adresse, dit seulement hors d'une école.
    SansCompte(String),
    Autre(String),
}

impl std::fmt::Display for Refus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Neutre(texte) | Self::Epuise(texte) => texte,
            Self::Deja(texte) | Self::SansCompte(texte) | Self::Autre(texte) => texte,
        })
    }
}

/// Pourquoi personne ne peut être invité dans cet espace, s'il y a une raison.
fn ferme_aux_invitations(space: &Space) -> Option<String> {
    if space.is_overview() {
        return Some(format!(
            "{} reste privé : il ne se partage pas.",
            space.name
        ));
    }
    if space.archived {
        return Some(format!(
            "{} est archivé : restaure-le avant d'inviter quelqu'un.",
            space.name
        ));
    }
    crate::mots::interdit(&space.name).then(|| {
        "Le nom de cet espace contient un mot interdit : renomme-le avant d'inviter quelqu'un."
            .into()
    })
}

/// Les espaces où ce compte peut inviter depuis le site, numéro et nom : les
/// siens, ouverts aux invitations, et déjà nommés (voir [`a_nommer`]).
pub(crate) async fn ou_inviter(db: &SqlitePool, user_id: i64) -> AppResult<Vec<(i64, String)>> {
    let mut ouverts = Vec::new();
    for space in list(db, user_id).await? {
        if space.mine && ferme_aux_invitations(&space).is_none() && !a_nommer(db, &space).await? {
            ouverts.push((space.id, space.name));
        }
    }
    Ok(ouverts)
}

/// Le propriétaire invite un compte existant, par son adresse ou par son
/// `@nom` d'utilisateur. Rend le numéro de l'invitation et ce qui a été
/// saisi, ou le refus (rien n'est créé). Aussi pour l'API.
///
/// Seul un compte de la même organisation que le propriétaire peut être
/// invité (deux comptes sans organisation, comme avant). Pour un compte
/// d'organisation, toute réponse qui dépend de l'existence de l'invité est
/// [`INVITATION_NEUTRE`], réussite comprise, et les essais sont limités
/// (`organisations::invitation_permise`) : pas de moyen de sonder l'école.
/// Une invitation par `@nom` répond toujours [`noms::INVITATION_PAR_NOM`].
/// Elle compte comme une recherche (60 par heure), et une adresse hors d'une
/// école aussi.
pub(crate) async fn invite_to(
    state: &AppState,
    user_id: i64,
    space: &Space,
    saisie: &str,
) -> AppResult<Result<(i64, String), Refus>> {
    owner_only(space)?;
    let id = space.id;
    if let Some(raison) = ferme_aux_invitations(space) {
        return Ok(Err(Refus::Autre(raison)));
    }
    let mut saisie = saisie.trim().to_lowercase();
    // Sans « @ », ce n'est pas une adresse : c'est un nom d'utilisateur tapé sans l'arobase.
    if !saisie.is_empty() && !saisie.contains('@') {
        saisie.insert(0, '@');
    }
    let par_nom = saisie.starts_with('@');
    if saisie.is_empty() || saisie == "@" {
        return Ok(Err(Refus::Autre(
            "Saisis l'adresse e-mail ou le nom d'utilisateur de la personne à inviter.".into(),
        )));
    }
    let organisation = organisations::du_compte(&state.db, user_id).await?;
    if organisation.is_some() && !organisations::invitation_permise(&state.db, user_id).await? {
        return Ok(Err(Refus::Epuise(organisations::INVITATIONS_EPUISEES)));
    }
    if (par_nom || organisation.is_none()) && !noms::recherche_permise(&state.db, user_id).await? {
        return Ok(Err(Refus::Epuise(noms::RECHERCHES_EPUISEES)));
    }
    // Refus qui dirait si la personne a un compte : neutre dans une école et
    // pour une invitation par nom ; sinon le refus dit ce qui manque.
    let reponse = |precis: Refus| match (par_nom, organisation) {
        (true, _) => Refus::Neutre(noms::INVITATION_PAR_NOM),
        (false, Some(_)) => Refus::Neutre(INVITATION_NEUTRE),
        (false, None) => precis,
    };
    // Paiement ouvert, un compte en essai n'invite pas sur Survol (`parrainage`).
    let fin = crate::essai::fin(&state.db, user_id).await?;
    let conseil = if crate::essai::peut_inviter(state.config.stripe.is_some(), fin) {
        "Invite-la depuis Réglages › Inviter sur Survol, ou dis-lui"
    } else {
        "Dis-lui"
    };
    let unknown = || {
        reponse(Refus::SansCompte(format!(
            "Aucun compte ne porte l'adresse {saisie} : la personne doit d'abord créer le sien. {conseil} de demander une invitation à support@survol.dev."
        )))
    };
    // Un compte, c'est quelqu'un qui s'est déjà connecté une fois ; son
    // adresse doit aussi être encore autorisée. Et il est de la même
    // organisation que le propriétaire (NULL = NULL).
    let invited = if par_nom {
        noms::par_nom(&state.db, organisation, &saisie).await?
    } else {
        sqlx::query_scalar!(
            r#"SELECT id AS "id!" FROM users WHERE email = ? AND organisation_id IS ?"#,
            saisie,
            organisation
        )
        .fetch_optional(&state.db)
        .await?
        .map(|id| (id, saisie.clone()))
    };
    let invited = match invited {
        Some((id, email)) => state.is_allowed(&email).await?.then_some(id),
        None => None,
    };
    let Some(invited) = invited else {
        return Ok(Err(unknown()));
    };
    if invited == user_id {
        return Ok(Err(if par_nom {
            Refus::Neutre(noms::INVITATION_PAR_NOM)
        } else {
            Refus::Deja("Tu es déjà le propriétaire de cet espace.".into())
        }));
    }
    let member = sqlx::query_scalar!(
        r#"SELECT user_id AS "user_id!: i64" FROM space_members WHERE space_id = ? AND user_id = ?"#,
        id,
        invited
    )
    .fetch_optional(&state.db)
    .await?;
    if member.is_some() {
        return Ok(Err(reponse(Refus::Deja(format!(
            "{saisie} est déjà membre de ce groupe."
        )))));
    }
    let pending = sqlx::query_scalar!(
        r#"SELECT id AS "id!: i64" FROM space_invitations WHERE space_id = ? AND user_id = ?"#,
        id,
        invited
    )
    .fetch_optional(&state.db)
    .await?;
    if pending.is_some() {
        return Ok(Err(reponse(Refus::Deja(format!(
            "{saisie} a déjà une invitation en attente."
        )))));
    }

    let now = crate::time::now();
    let invitation = sqlx::query!(
        "INSERT INTO space_invitations (space_id, user_id, invited_by, created_at) VALUES (?, ?, ?, ?)",
        id,
        invited,
        user_id,
        now
    )
    .execute(&state.db)
    .await;
    match invitation {
        Ok(done) => Ok(Ok((done.last_insert_rowid(), saisie))),
        // La base refuse un croisement d'organisations (0052) : refus ordinaire.
        Err(error) if organisations::refus_de_la_base(&error) => Ok(Err(unknown())),
        Err(error) => Err(error.into()),
    }
}

/// Personnes au plus dans une liste d'invitations.
const LISTE_MAX: usize = 60;

/// Vrai si l'espace porte encore un nom de [`DEFAULTS`] et que personne
/// d'autre ne le voit : tout le monde a une « École », l'invité ne saurait pas
/// laquelle est la bonne.
async fn a_nommer(db: &SqlitePool, space: &Space) -> sqlx::Result<bool> {
    Ok(space.mine
        && !space.is_overview()
        && !space.archived
        && nom_d_office(&space.name)
        && !vu_par_d_autres(db, space.id).await?)
}

fn nom_d_office(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    DEFAULTS
        .iter()
        .any(|(_, nom, ..)| nom.to_lowercase() == name)
}

/// Les personnes d'une saisie, sans doublon : une par ligne, ou séparées par
/// une virgule, un point-virgule ou un espace. De « Nom <adresse> », copié d'un
/// courriel, seule l'adresse est gardée. S'arrête après [`LISTE_MAX`] + 1.
fn decouper(saisie: &str) -> Vec<String> {
    let mut personnes: Vec<String> = Vec::new();
    for morceau in saisie.split(['\n', '\r', ',', ';']) {
        let adresse = morceau
            .split_once('<')
            .and_then(|(_, suite)| suite.split_once('>'))
            .map(|(adresse, _)| adresse);
        for mot in adresse.unwrap_or(morceau).split_whitespace() {
            let mot = mot.to_lowercase();
            if !personnes.contains(&mot) {
                personnes.push(mot);
            }
            if personnes.len() > LISTE_MAX {
                return personnes;
            }
        }
    }
    personnes
}

/// Prévient la personne invitée, si elle veut l'être.
async fn prevenir(state: &AppState, ctx: &Ctx, space: &Space, invitation: i64) -> AppResult<()> {
    let invited = sqlx::query_scalar!(
        "SELECT user_id FROM space_invitations WHERE id = ?",
        invitation
    )
    .fetch_optional(&state.db)
    .await?;
    if let Some(invited) = invited {
        let inviter = nom_du_compte(
            &state.db,
            ctx.user.id,
            &ctx.user.first_name,
            &ctx.user.last_name,
        )
        .await?;
        crate::push::send_later(
            state,
            invited,
            crate::push::Kind::Invitations,
            crate::push::Payload {
                title: format!("Invitation dans « {} »", space.name),
                body: format!("{inviter} t'invite à rejoindre ce groupe."),
                url: "/settings/espaces#invitations".into(),
                tag: format!("invitation-{invitation}"),
            },
        );
    }
    Ok(())
}

/// Invite chaque personne de la liste par [`invite_to`], avec ses droits et
/// ses plafonds : chacune compte. Rend le bilan et ce qui reste à inviter.
///
/// Rien ne dit qui a un compte au-delà de l'invitation d'une seule personne :
/// ses réponses neutres sont comptées ensemble, invitation faite ou non.
async fn inviter_liste(
    state: &AppState,
    ctx: &Ctx,
    space: &Space,
    liste: &[String],
) -> AppResult<Essai> {
    let (mut envoyees, mut neutres, mut deja) = (0, 0, 0);
    let mut a_corriger: Vec<(String, String)> = Vec::new();
    let mut a_offrir = Vec::new();
    let coupon = crate::essai::peut_inviter(state.config.stripe.is_some(), ctx.essai);
    let mut arret = None;
    for (rang, qui) in liste.iter().enumerate() {
        let par_nom = qui.starts_with('@');
        let bien_ecrit = if par_nom {
            noms::normaliser(qui).is_some()
        } else {
            crate::instance::valid_email(qui)
        };
        if !bien_ecrit {
            a_corriger.push((qui.clone(), "ni une adresse, ni un @nom".into()));
            continue;
        }
        let ecole = ctx.user.organisation_id.is_some();
        match invite_to(state, ctx.user.id, space, qui).await? {
            Ok((invitation, _)) => {
                prevenir(state, ctx, space, invitation).await?;
                if par_nom || ecole {
                    neutres += 1;
                } else {
                    envoyees += 1;
                }
            }
            Err(Refus::Neutre(_)) => neutres += 1,
            Err(Refus::Deja(_)) => deja += 1,
            Err(Refus::SansCompte(_)) => {
                let conseil = if coupon {
                    if a_offrir.len() < crate::parrainage::COUPONS as usize {
                        a_offrir.push(qui.clone());
                    }
                    "aucun compte à cette adresse : invite d'abord la personne (Réglages › Inviter sur Survol)"
                } else {
                    "aucun compte à cette adresse : la personne peut demander une invitation à support@survol.dev"
                };
                a_corriger.push((qui.clone(), conseil.into()));
            }
            Err(Refus::Autre(raison)) => a_corriger.push((qui.clone(), raison)),
            Err(Refus::Epuise(raison)) => {
                arret = Some((raison, &liste[rang..]));
                break;
            }
        }
    }
    let s = |n: usize| if n > 1 { "s" } else { "" };
    let mut bilan = Vec::new();
    if envoyees > 0 {
        bilan.push(format!("{envoyees} invitation{0} envoyée{0}.", s(envoyees)));
    }
    if neutres > 0 {
        bilan.push(format!(
            "{neutres} demande{0} prise{0} en compte : chaque personne qui peut être invitée reçoit une invitation.",
            s(neutres)
        ));
    }
    if deja > 0 {
        bilan.push(format!(
            "{deja} personne{0} déjà membre{0} ou invitée{0}.",
            s(deja)
        ));
    }
    if !a_corriger.is_empty() {
        bilan.push(format!(
            "{} ligne{} à corriger.",
            a_corriger.len(),
            s(a_corriger.len())
        ));
    }
    let mut reste: Vec<&str> = a_corriger.iter().map(|(qui, _)| qui.as_str()).collect();
    if let Some((raison, suite)) = arret {
        bilan.push(format!(
            "{raison} Pas encore invitée{0} : {1} personne{0}, gardée{0} dans le champ.",
            s(suite.len()),
            suite.len()
        ));
        reste.extend(suite.iter().map(String::as_str));
    }
    Ok(Essai {
        nom: String::new(),
        membre: reste.join("\n"),
        message: bilan.join(" "),
        a_corriger,
        a_offrir,
    })
}

/// `POST /settings/spaces/{id}/invitations` : le propriétaire invite un
/// compte existant, par son adresse ou son `@nom`, ou toute une liste. Un
/// espace encore nommé comme à sa création reçoit d'abord un vrai nom. Un
/// refus le dit et ne crée rien.
pub async fn invite(
    mut ctx: Ctx,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    axum::Form(form): axum::Form<InviteForm>,
) -> AppResult<Response> {
    let mut space = ctx.space_by_id(id).cloned().ok_or(AppError::NotFound)?;
    owner_only(&space)?;
    let retour = match form.page.as_deref() {
        Some(page) => local_path(Some(page)).to_string(),
        None => members_url(id),
    };
    let saisie = form.choisi.unwrap_or(form.membre);
    let nom = form.nom.unwrap_or_default();
    let liste = decouper(&saisie);
    let refaire = |message: String| Essai {
        nom: nom.clone(),
        membre: saisie.clone(),
        message,
        ..Default::default()
    };

    if liste.len() > LISTE_MAX {
        let essai = refaire(format!(
            "{LISTE_MAX} personnes au plus à la fois : personne n'a été invité. Coupe ta liste en deux."
        ));
        return a_refaire(&ctx, &state.db, space, essai).await;
    }
    if a_nommer(&state.db, &space).await? {
        let renomme = if nom.trim().is_empty() || nom_d_office(&nom) {
            Err(format!(
                "Tout le monde a un espace « {} » : donne d'abord un vrai nom au tien, par exemple « BTS SIO 2 ».",
                space.name
            ))
        } else if crate::mots::interdit(&nom) {
            Err(crate::mots::REFUS.to_string())
        } else {
            let form = SpaceForm {
                name: nom.clone(),
                color: space.color.clone(),
                icon: space.icon.clone(),
                rules: None,
                auto_mp4: None,
                auto_heic_jpeg: None,
            };
            update_space(&state.db, ctx.user.id, &ctx.all_spaces(), &space, &form).await?
        };
        if let Err(message) = renomme {
            return a_refaire(&ctx, &state.db, space, refaire(message)).await;
        }
        // La suite, page comprise, avec le nouveau nom.
        space.name = nom.split_whitespace().collect::<Vec<_>>().join(" ");
        for s in ctx.spaces.iter_mut().chain([&mut ctx.active]) {
            if s.id == id {
                s.name.clone_from(&space.name);
            }
        }
    }

    if liste.len() > 1 && ferme_aux_invitations(&space).is_none() {
        let essai = inviter_liste(&state, &ctx, &space, &liste).await?;
        if !essai.membre.is_empty() {
            return a_refaire(&ctx, &state.db, space, essai).await;
        }
        ctx.flash_ok(essai.message).await?;
        return Ok(see_other(&retour));
    }
    let qui = liste.first().map_or("", String::as_str);
    match invite_to(&state, ctx.user.id, &space, qui).await? {
        // Compte d'organisation, ou invitation par nom : la même réponse,
        // invitation faite ou non.
        Err(Refus::Neutre(message)) => {
            ctx.flash_ok(message).await?;
            Ok(see_other(&retour))
        }
        Ok((invitation, email)) => {
            prevenir(&state, &ctx, &space, invitation).await?;
            if email.starts_with('@') {
                ctx.flash_ok(noms::INVITATION_PAR_NOM).await?;
            } else if ctx.user.organisation_id.is_some() {
                ctx.flash_ok(INVITATION_NEUTRE).await?;
            } else {
                ctx.flash_ok(format!("Invitation envoyée à {email}"))
                    .await?;
            }
            Ok(see_other(&retour))
        }
        Err(Refus::SansCompte(message))
            if crate::essai::peut_inviter(state.config.stripe.is_some(), ctx.essai) =>
        {
            let mut essai = refaire(message);
            essai.a_offrir = vec![qui.to_string()];
            a_refaire(&ctx, &state.db, space, essai).await
        }
        // Perso n'a pas de page Membres : le message s'affiche dans les réglages.
        Err(refus) => {
            ctx.flash_error(refus.to_string()).await?;
            Ok(see_other(if space.is_overview() { BACK } else { &retour }))
        }
    }
}

/// La page Membres, avec ce qui reste à inviter ou à corriger dans le champ.
/// Son adresse remplace celle du formulaire dans l'historique (htmx).
async fn a_refaire(ctx: &Ctx, db: &SqlitePool, space: Space, essai: Essai) -> AppResult<Response> {
    let url = members_url(space.id);
    let page = page_membres(ctx, db, space, essai).await?;
    Ok(([("hx-push-url", url)], page).into_response())
}

/// Annule une invitation en attente (propriétaire seulement). Aussi pour l'API.
pub(crate) async fn cancel_invite(db: &SqlitePool, space: &Space, inv: i64) -> AppResult<()> {
    owner_only(space)?;
    let deleted = sqlx::query!(
        "DELETE FROM space_invitations WHERE id = ? AND space_id = ?",
        inv,
        space.id
    )
    .execute(db)
    .await?
    .rows_affected();
    if deleted == 0 {
        return Err(AppError::NotFound);
    }
    Ok(())
}

/// `POST /settings/spaces/{id}/invitations/{inv}/cancel`
pub async fn cancel_invitation(
    ctx: Ctx,
    State(state): State<AppState>,
    Path((id, inv)): Path<(i64, i64)>,
) -> AppResult<Response> {
    let space = ctx.space_by_id(id).ok_or(AppError::NotFound)?;
    cancel_invite(&state.db, space, inv).await?;
    ctx.flash_ok("Invitation annulée").await?;
    Ok(see_other(&members_url(id)))
}

/// Retire un membre (propriétaire seulement). Aussi pour l'API.
pub(crate) async fn remove_from(state: &AppState, space: &Space, user: i64) -> AppResult<()> {
    owner_only(space)?;
    let member = sqlx::query_scalar!(
        r#"SELECT user_id AS "user_id!: i64" FROM space_members WHERE space_id = ? AND user_id = ?"#,
        space.id,
        user
    )
    .fetch_optional(&state.db)
    .await?;
    if member.is_none() {
        return Err(AppError::NotFound);
    }
    remove_member(&state.db, space.id, user).await?;
    state.live.acces_perdu(&state.db, user).await;
    Ok(())
}

/// `POST /settings/spaces/{id}/members/{user}/remove`
pub async fn remove(
    ctx: Ctx,
    State(state): State<AppState>,
    Path((id, user)): Path<(i64, i64)>,
) -> AppResult<Response> {
    let space = ctx.space_by_id(id).ok_or(AppError::NotFound)?;
    remove_from(&state, space, user).await?;
    ctx.flash_ok("Membre retiré\u{a0}: plus d'accès au groupe")
        .await?;
    Ok(see_other(&members_url(id)))
}

/// Un membre quitte l'espace. Le propriétaire, lui, le supprime ou
/// l'archive ; il est prévenu si des fichiers restent, qui comptent désormais
/// dans sa place. Aussi pour l'API.
pub(crate) async fn leave_space(state: &AppState, user_id: i64, space: &Space) -> AppResult<()> {
    if space.mine {
        return Err(AppError::Forbidden);
    }
    let laisses = fichiers_par_membre(&state.db, space.id)
        .await?
        .remove(&user_id);
    remove_member(&state.db, space.id, user_id).await?;
    state.live.acces_perdu(&state.db, user_id).await;
    if let Some((n, octets, _)) = laisses {
        let (first, last): (String, String) =
            sqlx::query_as("SELECT first_name, last_name FROM users WHERE id = ?")
                .bind(user_id)
                .fetch_one(&state.db)
                .await?;
        let nom = nom_du_compte(&state.db, user_id, &first, &last).await?;
        let taille = files::quota::size_label(octets);
        crate::push::send_later(
            state,
            space.owner_id,
            crate::push::Kind::Invitations,
            crate::push::Payload {
                title: format!("{nom} a quitté « {} »", space.name),
                body: if n == 1 {
                    format!("Son fichier ({taille}) reste et compte dans ta place.")
                } else {
                    format!("Ses {n} fichiers ({taille}) restent et comptent dans ta place.")
                },
                url: members_url(space.id),
                tag: format!("membre-{}-{user_id}", space.id),
            },
        );
    }
    Ok(())
}

/// `POST /settings/spaces/{id}/leave`
pub async fn leave(
    ctx: Ctx,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let space = ctx.space_by_id(id).ok_or(AppError::NotFound)?;
    leave_space(&state, ctx.user.id, space).await?;
    if ctx.active.id == id {
        ctx.session.remove::<String>(ACTIVE_SPACE).await?;
    }
    ctx.flash_ok(format!("Tu as quitté « {} »", space.name))
        .await?;
    back_leaving(&ctx, &headers, id, None)
}

/// Identifiant d'adresse d'un espace rejoint : celui de l'espace, suffixé
/// (`-2`, `-3`…) s'il est déjà pris parmi `taken`.
fn joined_slug(base: &str, taken: &[String]) -> String {
    let mut slug = base.to_string();
    let mut n = 2;
    while taken.contains(&slug) {
        slug = format!("{base}-{n}");
        n += 1;
    }
    slug
}

/// L'invité accepte : l'espace rejoint prend une place dans son île. Rend
/// l'identifiant de l'espace, son slug chez l'invité et son nom, ou le refus.
/// Aussi pour l'API.
pub(crate) async fn accept_for(
    db: &SqlitePool,
    user_id: i64,
    spaces: &[Space],
    inv: i64,
) -> AppResult<Result<(i64, String, String), String>> {
    let invitation = sqlx::query!(
        r#"SELECT i.space_id, s.slug, s.name FROM space_invitations i
           JOIN spaces s ON s.id = i.space_id
           WHERE i.id = ? AND i.user_id = ?"#,
        inv,
        user_id
    )
    .fetch_optional(db)
    .await?
    .ok_or(AppError::NotFound)?;
    if in_service(spaces) >= MAX_SPACES {
        return Ok(Err(format!(
            "{MAX_SPACES} espaces au plus : archive ou supprime-en un pour rejoindre « {} ».",
            invitation.name
        )));
    }

    // Verrou d'écriture dès l'ouverture : la transaction lit avant d'écrire, une
    // écriture arrivée entre-temps la ferait échouer (« database is locked »).
    let mut tx = crate::files::quota::begin(db).await?;
    // Les slugs de ses espaces, archivés compris, et de ceux déjà rejoints.
    let taken: Vec<String> = sqlx::query_scalar!(
        r#"SELECT slug AS "slug!" FROM spaces WHERE user_id = ?1
           UNION SELECT slug FROM space_members WHERE user_id = ?1"#,
        user_id
    )
    .fetch_all(&mut *tx)
    .await?;
    let slug = joined_slug(&invitation.slug, &taken);
    let now = crate::time::now();
    let joined = sqlx::query!(
        "INSERT INTO space_members (space_id, user_id, slug, position, joined_at)
         VALUES (?1, ?2, ?3,
                 (SELECT coalesce(max(p), -1) + 1 FROM (
                      SELECT position AS p FROM spaces WHERE user_id = ?2
                      UNION ALL SELECT position FROM space_members WHERE user_id = ?2)),
                 ?4)",
        invitation.space_id,
        user_id,
        slug,
        now
    )
    .execute(&mut *tx)
    .await;
    if let Err(error) = joined {
        if !organisations::refus_de_la_base(&error) {
            return Err(error.into());
        }
        // Invitation d'avant un changement d'organisation : la base refuse
        // (0052) ; elle ne vaut plus rien, on la retire.
        tx.rollback().await?;
        sqlx::query!("DELETE FROM space_invitations WHERE id = ?", inv)
            .execute(db)
            .await?;
        return Ok(Err("Cette invitation n'est plus valable.".into()));
    }
    sqlx::query!("DELETE FROM space_invitations WHERE id = ?", inv)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Ok((invitation.space_id, slug, invitation.name)))
}

/// `POST /settings/invitations/{inv}/accept` : l'invité seulement. Accepter
/// ouvre l'Accueil de l'espace rejoint ; un refus revient à la page d'avant.
pub async fn accept_invitation(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(inv): Path<i64>,
    Query(retour): Query<Retour>,
    headers: HeaderMap,
) -> AppResult<Response> {
    // Lu avant : accepter efface l'invitation, qui porte le nombre de dates.
    let dates = if ctx.tools.is_cut("calendar") {
        String::new()
    } else {
        crate::settings::received_invitations(&state.db, ctx.user.id)
            .await?
            .into_iter()
            .find(|i| i.id == inv)
            .map(|i| i.agenda)
            .unwrap_or_default()
    };
    match accept_for(&state.db, ctx.user.id, &ctx.all_spaces(), inv).await? {
        Ok((space_id, slug, name)) => {
            let owner = sqlx::query_scalar!("SELECT user_id FROM spaces WHERE id = ?", space_id)
                .fetch_optional(&state.db)
                .await?;
            if let Some(owner) = owner {
                let nom = nom_du_compte(
                    &state.db,
                    ctx.user.id,
                    &ctx.user.first_name,
                    &ctx.user.last_name,
                )
                .await?;
                crate::push::send_later(
                    &state,
                    owner,
                    crate::push::Kind::Invitations,
                    crate::push::Payload {
                        title: format!("{nom} a rejoint « {name} »"),
                        body: "Invitation acceptée.".into(),
                        url: members_url(space_id),
                        tag: format!("membre-{space_id}-{}", ctx.user.id),
                    },
                );
            }
            let agenda = match dates.as_str() {
                "" => String::new(),
                "1 date" => " Sa date est dans ton agenda.".into(),
                dates => format!(" Ses {dates} sont dans ton agenda."),
            };
            ctx.session.insert(ACTIVE_SPACE, &slug).await?;
            ctx.flash_ok(format!("Tu es dans «\u{a0}{name}\u{a0}».{agenda}"))
                .await?;
            url::go_to(&headers, "/", &slug)
        }
        Err(message) => {
            ctx.flash_error(message).await?;
            Ok(see_other(retour.page()))
        }
    }
}

/// L'invité refuse (404 pour l'invitation d'un autre compte). Aussi pour l'API.
pub(crate) async fn decline_for(db: &SqlitePool, user_id: i64, inv: i64) -> AppResult<()> {
    let deleted = sqlx::query!(
        "DELETE FROM space_invitations WHERE id = ? AND user_id = ?",
        inv,
        user_id
    )
    .execute(db)
    .await?
    .rows_affected();
    if deleted == 0 {
        return Err(AppError::NotFound);
    }
    Ok(())
}

/// `POST /settings/invitations/{inv}/decline` : l'invité seulement.
pub async fn decline_invitation(
    ctx: Ctx,
    State(state): State<AppState>,
    Path(inv): Path<i64>,
    Query(retour): Query<Retour>,
) -> AppResult<Response> {
    decline_for(&state.db, ctx.user.id, inv).await?;
    ctx.flash_ok("Invitation refusée").await?;
    Ok(see_other(retour.page()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_personnes_d_un_espace_sans_soi() {
        let p = |id: i64, nom: &str| Person {
            id,
            name: nom.into(),
            username: None,
            email: None,
        };
        let noms = ["Inès", "Sami", "Léo", "Zoé"];
        let avec = |n: usize| {
            Roster {
                owner: p(1, "Moi"),
                members: (2..)
                    .zip(noms.iter().take(n))
                    .map(|(id, nom)| p(id, nom))
                    .collect(),
                pending: Vec::new(),
            }
            .avec(1)
        };
        assert_eq!(avec(0), "");
        assert_eq!(avec(1), "Inès");
        assert_eq!(avec(2), "Inès et Sami");
        assert_eq!(avec(3), "Inès, Sami et Léo");
        assert_eq!(avec(4), "Inès, Sami et 2 autres");
    }

    #[test]
    fn slug_tire_du_nom() {
        assert_eq!(new_slug("Entreprise", &[]), "entreprise");
        assert_eq!(new_slug("  Vie de famille ! ", &[]), "vie-de-famille");
        assert_eq!(new_slug("Éco & Œuvres", &[]), "eco-oeuvres");
        assert_eq!(new_slug("🎵", &[]), "espace");
        assert_eq!(new_slug("Perso", &["perso"]), "perso-2");
        assert_eq!(new_slug("Perso", &["perso", "perso-2"]), "perso-3");
        assert_eq!(
            new_slug("Un nom bien trop long pour un slug", &[]),
            "un-nom-bien-trop-long-po"
        );
    }

    #[test]
    fn resume_du_contenu() {
        let content = |files, notes, tasks, calendars| Content {
            files,
            bytes: 1536,
            notes,
            tasks,
            calendars,
        };
        assert!(content(0, 0, 0, 0).is_empty());
        assert_eq!(content(0, 1, 0, 0).summary(), "1 note");
        assert_eq!(content(0, 2, 1, 0).summary(), "2 notes et 1 tâche");
        assert_eq!(
            content(3, 12, 0, 1).summary(),
            format!(
                "3 fichiers ({}), 12 notes et 1 agenda",
                files::human_size(1536)
            )
        );
    }
}
