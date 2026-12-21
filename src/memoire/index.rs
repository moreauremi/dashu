//! L'index SQLite de la mémoire, reconstructible depuis le vault.
//!
//! Tables de `migrations_memoire/` : notes, liens, révisions, recherche plein
//! texte (FTS5), jetons, runs, quota, morceaux de texte et leurs vecteurs. Requêtes à l'exécution
//! (`sqlx::query_as`) : le cache hors ligne `.sqlx/` ne connaît que la base
//! de dashu. Elles sont couvertes par `tests/integration/memoire_vault.rs` et
//! `tests/integration/memoire_serveur.rs`.
//!
//! Ici : ouverture de la base, indexation d'un fichier, balayage du vault
//! (`synchroniser`) et reconstruction (`reindexer`), recherche, liens,
//! graphe, compteurs de lecture et jetons.

use std::collections::{HashMap, HashSet};
use std::str::FromStr;
use std::time::Duration;

use sha2::{Digest, Sha256};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{SqliteConnection, SqlitePool};

use super::liens;
use super::locataire::Locataire;
use super::modele::{
    Frontmatter, Graphe, JETON_PREFIXE, Lien, Noeud, NoteResume, NoteType, REVISIONS_GARDEES,
    Retrolien, Scope,
};
use super::vault::{Fichier, Vault, revision};
use super::vecteurs::stockage;

/// Ouvre (et crée au besoin) l'index, puis joue les migrations de
/// `migrations_memoire/`.
pub async fn ouvrir(database_url: &str) -> anyhow::Result<SqlitePool> {
    // Le dossier de la base, s'il manque (SQLite ne crée que le fichier).
    let chemin = database_url
        .strip_prefix("sqlite://")
        .or_else(|| database_url.strip_prefix("sqlite:"))
        .unwrap_or("")
        .split('?')
        .next()
        .unwrap_or("");
    if !chemin.is_empty()
        && chemin != ":memory:"
        && let Some(parent) = std::path::Path::new(chemin).parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    // Une ouverture à la fois dans ce processus : le service, sa tâche des
    // vecteurs (qui voit le dossier d'un locataire dès `create_dir`) et la
    // création du locataire ouvrent le même index neuf. En parallèle, le
    // passage en WAL refuse d'attendre (« database is locked ») et deux
    // migrations sqlx se marchent dessus (« table … already exists ») ; la
    // seconde ouverture trouve tout fait. raccourci : un autre processus (la
    // commande `dashu memoire`) peut encore ouvrir en même temps ; à verrouiller
    // par fichier si ça arrive.
    static MIGRATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _une_a_la_fois = MIGRATION.lock().await;
    let options = SqliteConnectOptions::from_str(database_url)?
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .pragma("temp_store", "memory")
        .busy_timeout(Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await?;
    sqlx::migrate!("./migrations_memoire").run(&pool).await?;
    Ok(pool)
}

// ---------------------------------------------------------------------
// Notes
// ---------------------------------------------------------------------

/// Une note telle que l'index la connaît.
#[derive(Clone, Debug)]
pub struct NoteLigne {
    pub id: i64,
    pub slug: String,
    pub chemin: String,
    pub title: String,
    pub note_type: NoteType,
    pub description: String,
    pub tags: Vec<String>,
    pub pinned: bool,
    pub hash: String,
    pub created: String,
    pub updated: String,
    pub updated_at: i64,
    pub archived_at: Option<i64>,
    pub read_count: i64,
    /// Extrait autour des mots trouvés (recherche avec `snippet`).
    pub snippet: Option<String>,
}

#[derive(sqlx::FromRow)]
struct LigneBrute {
    id: i64,
    slug: String,
    chemin: String,
    title: String,
    #[sqlx(rename = "type")]
    note_type: String,
    description: String,
    tags: String,
    pinned: bool,
    hash: String,
    created: String,
    updated: String,
    updated_at: i64,
    archived_at: Option<i64>,
    read_count: i64,
    snippet: Option<String>,
}

impl From<LigneBrute> for NoteLigne {
    fn from(r: LigneBrute) -> Self {
        NoteLigne {
            id: r.id,
            slug: r.slug,
            chemin: r.chemin,
            title: r.title,
            note_type: r.note_type.parse().unwrap_or(NoteType::Reference),
            description: r.description,
            tags: serde_json::from_str(&r.tags).unwrap_or_default(),
            pinned: r.pinned,
            hash: r.hash,
            created: r.created,
            updated: r.updated,
            updated_at: r.updated_at,
            archived_at: r.archived_at,
            read_count: r.read_count,
            snippet: r.snippet,
        }
    }
}

impl NoteLigne {
    /// La note dans une liste (DTO de l'API).
    pub fn resume(&self) -> NoteResume {
        NoteResume {
            slug: self.slug.clone(),
            title: self.title.clone(),
            note_type: self.note_type,
            description: self.description.clone(),
            tags: self.tags.clone(),
            pinned: self.pinned,
            updated: if self.updated.is_empty() {
                crate::time::paris_date(self.updated_at).to_string()
            } else {
                self.updated.clone()
            },
            snippet: self.snippet.clone(),
        }
    }

    /// La ligne d'index, compacte : `- [type] slug : description`.
    pub fn ligne(&self) -> String {
        format!(
            "- [{}] {} : {}",
            self.note_type.as_str(),
            self.slug,
            self.description
        )
    }
}

const COLONNES: &str = "n.id, n.slug, n.chemin, n.title, n.type, n.description, n.tags, \
    n.pinned, n.hash, n.created, n.updated, n.updated_at, n.archived_at, n.read_count";

/// Une note du vault, lue et analysée, prête à indexer.
#[derive(Clone, Debug)]
pub struct NoteDisque {
    pub fichier: Fichier,
    pub fm: Frontmatter,
    pub body: String,
    pub hash: String,
}

impl NoteDisque {
    /// Analyse le contenu d'un fichier. Un en-tête illisible ou sans
    /// description n'empêche pas l'indexation : un avertissement dans les
    /// journaux, et le type vient du dossier.
    pub fn analyser(fichier: Fichier, contenu: &str) -> NoteDisque {
        let hash = revision(contenu.as_bytes());
        let (fm, body) = match Frontmatter::parse(contenu) {
            Ok((mut fm, body)) => {
                if fm.note_type != fichier.note_type {
                    tracing::warn!(
                        fichier = fichier.chemin,
                        "le type de l'en-tête diffère de son dossier : le dossier l'emporte"
                    );
                    fm.note_type = fichier.note_type;
                }
                (fm, body.to_string())
            }
            Err(error) => {
                tracing::warn!(fichier = fichier.chemin, "en-tête illisible : {error}");
                (
                    Frontmatter {
                        note_type: fichier.note_type,
                        description: String::new(),
                        tags: Vec::new(),
                        pinned: false,
                        created: String::new(),
                        updated: String::new(),
                    },
                    contenu.to_string(),
                )
            }
        };
        if fm.description.trim().is_empty() {
            tracing::warn!(fichier = fichier.chemin, "note sans description");
        }
        NoteDisque {
            fichier,
            fm,
            body,
            hash,
        }
    }
}

/// Indexe une note (création ou mise à jour, par slug) : métadonnées,
/// liens, recherche, et un instantané si le contenu a changé. Rend son id.
pub async fn indexer(
    conn: &mut SqliteConnection,
    note: &NoteDisque,
    contenu: &str,
    now: i64,
) -> sqlx::Result<i64> {
    let f = &note.fichier;
    let title = liens::titre(&note.body, &f.slug);
    let tags = serde_json::to_string(&note.fm.tags).unwrap_or_else(|_| "[]".into());
    let archived_at = f.archived.then_some(now);
    let (id,): (i64,) = sqlx::query_as(
        "INSERT INTO notes (slug, chemin, title, type, description, tags, pinned, hash, mtime, taille,
                            created, updated, created_at, updated_at, archived_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (slug) DO UPDATE SET
            chemin = excluded.chemin, title = excluded.title, type = excluded.type,
            description = excluded.description, tags = excluded.tags, pinned = excluded.pinned,
            updated_at = CASE WHEN notes.hash = excluded.hash THEN notes.updated_at ELSE excluded.updated_at END,
            hash = excluded.hash, mtime = excluded.mtime, taille = excluded.taille,
            created = excluded.created, updated = excluded.updated,
            archived_at = CASE WHEN excluded.archived_at IS NULL THEN NULL
                               ELSE COALESCE(notes.archived_at, excluded.archived_at) END
         RETURNING id",
    )
    .bind(&f.slug)
    .bind(&f.chemin)
    .bind(&title)
    .bind(f.note_type.as_str())
    .bind(note.fm.description.trim())
    .bind(&tags)
    .bind(note.fm.pinned)
    .bind(&note.hash)
    .bind(f.mtime)
    .bind(f.taille)
    .bind(&note.fm.created)
    .bind(&note.fm.updated)
    .bind(now)
    .bind(now)
    .bind(archived_at)
    .fetch_one(&mut *conn)
    .await?;

    sqlx::query("DELETE FROM links WHERE source_id = ?")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    for cible in liens::extraire(&note.body) {
        sqlx::query("INSERT OR IGNORE INTO links (source_id, target_slug) VALUES (?, ?)")
            .bind(id)
            .bind(cible)
            .execute(&mut *conn)
            .await?;
    }

    sqlx::query("DELETE FROM notes_fts WHERE rowid = ?")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "INSERT INTO notes_fts (rowid, slug, title, description, body, tags) VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(f.slug.replace('-', " "))
    .bind(&title)
    .bind(&note.fm.description)
    .bind(&note.body)
    .bind(note.fm.tags.join(" "))
    .execute(&mut *conn)
    .await?;
    stockage::mettre_a_jour_note(conn, id, &title, &note.body, f.archived).await?;

    let derniere: Option<(String,)> =
        sqlx::query_as("SELECT hash FROM revisions WHERE note_id = ? ORDER BY id DESC LIMIT 1")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?;
    if derniere.map(|(h,)| h) != Some(note.hash.clone()) {
        sqlx::query(
            "INSERT INTO revisions (note_id, hash, contenu, created_at) VALUES (?, ?, ?, ?)",
        )
        .bind(id)
        .bind(&note.hash)
        .bind(contenu)
        .bind(now)
        .execute(&mut *conn)
        .await?;
        sqlx::query(
            "DELETE FROM revisions WHERE note_id = ?1 AND id NOT IN
               (SELECT id FROM revisions WHERE note_id = ?1 ORDER BY id DESC LIMIT ?2)",
        )
        .bind(id)
        .bind(REVISIONS_GARDEES as i64)
        .execute(&mut *conn)
        .await?;
    }
    Ok(id)
}

/// Retire une note de l'index (son fichier a disparu).
pub async fn retirer(conn: &mut SqliteConnection, id: i64) -> sqlx::Result<()> {
    stockage::retirer_note(conn, id).await?;
    sqlx::query("DELETE FROM notes_fts WHERE rowid = ?")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("DELETE FROM notes WHERE id = ?")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Change le slug d'une note dans l'index (son id, donc ses révisions et
/// ses compteurs, restent).
pub async fn renommer(conn: &mut SqliteConnection, id: i64, slug: &str) -> sqlx::Result<()> {
    sqlx::query("UPDATE notes SET slug = ? WHERE id = ?")
        .bind(slug)
        .bind(id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Ce qu'un balayage a changé.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bilan {
    pub indexees: usize,
    pub retirees: usize,
}

/// Met l'index à jour d'après le vault : un fichier dont la date ou la
/// taille a changé est relu, puis réindexé si son empreinte a changé ; une
/// note dont le fichier a disparu sort de l'index. `complet` relit et
/// réindexe tout (reconstruction).
pub async fn synchroniser(
    pool: &SqlitePool,
    vault: &Vault,
    complet: bool,
    now: i64,
) -> anyhow::Result<Bilan> {
    let fichiers = vault.lister().await?;
    let connues: Vec<(i64, String, String, i64, i64, String)> =
        sqlx::query_as("SELECT id, slug, chemin, mtime, taille, hash FROM notes")
            .fetch_all(pool)
            .await?;
    let par_slug: HashMap<&str, &(i64, String, String, i64, i64, String)> =
        connues.iter().map(|r| (r.1.as_str(), r)).collect();

    // Lecture des fichiers hors transaction.
    let mut a_indexer = Vec::new();
    let mut a_dater = Vec::new();
    let mut vus: HashSet<String> = HashSet::new();
    for fichier in fichiers {
        if !vus.insert(fichier.slug.clone()) {
            tracing::warn!(
                fichier = fichier.chemin,
                "slug déjà pris par une autre note du vault : fichier ignoré"
            );
            continue;
        }
        let connue = par_slug.get(fichier.slug.as_str());
        if !complet
            && let Some(c) = connue
            && c.2 == fichier.chemin
            && c.3 == fichier.mtime
            && c.4 == fichier.taille
        {
            continue;
        }
        let contenu = match vault.lire(&fichier.chemin).await {
            Ok(contenu) => contenu,
            Err(error) => {
                tracing::warn!(fichier = fichier.chemin, "fichier illisible : {error}");
                continue;
            }
        };
        if !complet
            && let Some(c) = connue
            && c.2 == fichier.chemin
            && c.5 == revision(contenu.as_bytes())
        {
            a_dater.push((c.0, fichier.mtime, fichier.taille));
            continue;
        }
        a_indexer.push((NoteDisque::analyser(fichier, &contenu), contenu));
    }

    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    if complet {
        sqlx::query("DELETE FROM links").execute(&mut *tx).await?;
        sqlx::query("DELETE FROM notes_fts")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE notes SET read_count = 0, last_read_at = NULL")
            .execute(&mut *tx)
            .await?;
    }
    let mut bilan = Bilan::default();
    for (id, mtime, taille) in a_dater {
        sqlx::query("UPDATE notes SET mtime = ?, taille = ? WHERE id = ?")
            .bind(mtime)
            .bind(taille)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    for (note, contenu) in &a_indexer {
        indexer(&mut tx, note, contenu, now).await?;
        bilan.indexees += 1;
    }
    for (id, slug, ..) in &connues {
        if !vus.contains(slug) {
            retirer(&mut tx, *id).await?;
            bilan.retirees += 1;
        }
    }
    tx.commit().await?;
    Ok(bilan)
}

/// Une note par slug, archivée ou non.
pub async fn note(pool: &SqlitePool, slug: &str) -> sqlx::Result<Option<NoteLigne>> {
    let row: Option<LigneBrute> = sqlx::query_as(&format!(
        "SELECT {COLONNES}, NULL AS snippet FROM notes n WHERE n.slug = ?"
    ))
    .bind(slug)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(NoteLigne::from))
}

/// Une recherche dans l'index.
#[derive(Clone, Debug, Default)]
pub struct Recherche {
    pub query: Option<String>,
    pub note_type: Option<NoteType>,
    pub tags: Vec<String>,
    /// Inclure les notes archivées.
    pub archived: bool,
    /// Restreindre à ces slugs (voisinage).
    pub parmi: Option<Vec<String>>,
    /// Exclure les notes épinglées.
    pub sans_epinglees: bool,
    pub limit: usize,
    pub snippet: bool,
}

/// Les mots de la saisie, entre guillemets et en préfixe : aucun caractère
/// de la syntaxe FTS5 ne vient de la saisie (comme `notes::fts_query`).
fn mots(input: &str) -> Vec<String> {
    input
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(12)
        .map(|w| format!("\"{w}\"*"))
        .collect()
}

/// Requête FTS5 sûre : tous les mots (`tous`), ou n'importe lequel.
pub fn fts_query(input: &str, tous: bool) -> Option<String> {
    let mots = mots(input);
    if mots.is_empty() {
        None
    } else {
        Some(mots.join(if tous { " " } else { " OR " }))
    }
}

async fn chercher_une_fois(
    pool: &SqlitePool,
    r: &Recherche,
    fts: Option<&str>,
) -> sqlx::Result<Vec<NoteLigne>> {
    let mut sql = String::new();
    let snippet = if fts.is_some() && r.snippet {
        "snippet(notes_fts, 3, '', '', '…', 12)"
    } else {
        "NULL"
    };
    if fts.is_some() {
        sql.push_str(&format!(
            "SELECT {COLONNES}, {snippet} AS snippet FROM notes_fts JOIN notes n ON n.id = notes_fts.rowid \
             WHERE notes_fts MATCH ?"
        ));
    } else {
        sql.push_str(&format!(
            "SELECT {COLONNES}, NULL AS snippet FROM notes n WHERE 1 = 1"
        ));
    }
    if !r.archived {
        sql.push_str(" AND n.archived_at IS NULL");
    }
    if r.sans_epinglees {
        sql.push_str(" AND n.pinned = 0");
    }
    if r.note_type.is_some() {
        sql.push_str(" AND n.type = ?");
    }
    for _ in &r.tags {
        sql.push_str(" AND EXISTS (SELECT 1 FROM json_each(n.tags) WHERE json_each.value = ?)");
    }
    if let Some(parmi) = &r.parmi {
        let marks = vec!["?"; parmi.len()].join(", ");
        sql.push_str(&format!(" AND n.slug IN ({marks})"));
    }
    if fts.is_some() {
        sql.push_str(" ORDER BY bm25(notes_fts, 10.0, 8.0, 5.0, 1.0, 5.0), n.slug");
    } else {
        sql.push_str(" ORDER BY n.read_count DESC, n.updated_at DESC, n.slug");
    }
    sql.push_str(" LIMIT ?");

    let mut q = sqlx::query_as::<_, LigneBrute>(&sql);
    if let Some(fts) = fts {
        q = q.bind(fts);
    }
    if let Some(t) = r.note_type {
        q = q.bind(t.as_str());
    }
    for tag in &r.tags {
        q = q.bind(tag);
    }
    if let Some(parmi) = &r.parmi {
        for slug in parmi {
            q = q.bind(slug);
        }
    }
    q = q.bind(r.limit as i64);
    Ok(q.fetch_all(pool)
        .await?
        .into_iter()
        .map(Into::into)
        .collect())
}

/// Recherche : tous les mots d'abord, puis n'importe lequel ; sans mots, les
/// notes les plus lues. Classement bm25 (slug 10, titre 8, description 5,
/// tags 5, corps 1).
pub async fn chercher(pool: &SqlitePool, r: &Recherche) -> sqlx::Result<Vec<NoteLigne>> {
    if let Some(parmi) = &r.parmi
        && parmi.is_empty()
    {
        return Ok(Vec::new());
    }
    let query = r.query.as_deref().unwrap_or("");
    let Some(tous) = fts_query(query, true) else {
        return chercher_une_fois(pool, r, None).await;
    };
    let found = chercher_une_fois(pool, r, Some(&tous)).await?;
    if !found.is_empty() {
        return Ok(found);
    }
    match fts_query(query, false) {
        Some(un) if un != tous => chercher_une_fois(pool, r, Some(&un)).await,
        _ => Ok(found),
    }
}

/// Nombre de notes non archivées.
pub async fn compter(pool: &SqlitePool) -> sqlx::Result<i64> {
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM notes WHERE archived_at IS NULL")
        .fetch_one(pool)
        .await?;
    Ok(n)
}

/// Les liens sortants d'une note, avec le titre de la cible si elle existe.
pub async fn liens_de(pool: &SqlitePool, id: i64) -> sqlx::Result<Vec<Lien>> {
    let rows: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT l.target_slug, n.title FROM links l LEFT JOIN notes n ON n.slug = l.target_slug
         WHERE l.source_id = ? ORDER BY l.target_slug",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(slug, title)| Lien {
            slug,
            existe: title.is_some(),
            title,
        })
        .collect())
}

/// Les notes qui pointent vers ce slug.
pub async fn retroliens(pool: &SqlitePool, slug: &str) -> sqlx::Result<Vec<Retrolien>> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT n.slug, n.title FROM links l JOIN notes n ON n.id = l.source_id
         WHERE l.target_slug = ? ORDER BY n.slug",
    )
    .bind(slug)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(slug, title)| Retrolien { slug, title })
        .collect())
}

/// Les notes (id, chemin) qui pointent vers ce slug, sauf elle-même.
pub async fn sources_vers(pool: &SqlitePool, slug: &str) -> sqlx::Result<Vec<(i64, String)>> {
    sqlx::query_as(
        "SELECT n.id, n.chemin FROM links l JOIN notes n ON n.id = l.source_id
         WHERE l.target_slug = ? AND n.slug <> ?",
    )
    .bind(slug)
    .bind(slug)
    .fetch_all(pool)
    .await
}

/// Les slugs des notes à `depth` liens au plus de `slug`, dans les deux
/// sens (la note de départ exclue, notes absentes exclues).
pub async fn voisins(pool: &SqlitePool, slug: &str, depth: usize) -> sqlx::Result<Vec<String>> {
    let aretes: Vec<(String, String)> = sqlx::query_as(
        "SELECT n.slug, l.target_slug FROM links l JOIN notes n ON n.id = l.source_id",
    )
    .fetch_all(pool)
    .await?;
    let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
    for (a, b) in &aretes {
        adj.entry(a).or_default().push(b);
        adj.entry(b).or_default().push(a);
    }
    let mut vus: HashSet<&str> = HashSet::from([slug]);
    let mut front = vec![slug];
    let mut out = Vec::new();
    for _ in 0..depth {
        let mut suivant = Vec::new();
        for s in front {
            for v in adj.get(s).into_iter().flatten() {
                if vus.insert(v) {
                    suivant.push(*v);
                    out.push(v.to_string());
                }
            }
        }
        front = suivant;
    }
    Ok(out)
}

/// Compte une lecture (par l'outil `lire` seulement).
pub async fn compter_lecture(pool: &SqlitePool, id: i64, now: i64) -> sqlx::Result<()> {
    sqlx::query("UPDATE notes SET read_count = read_count + 1, last_read_at = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Distance d'édition (Levenshtein) entre deux textes courts.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != *cb);
            cur[j + 1] = (prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Les `n` slugs les plus proches d'un slug inconnu.
pub async fn proches(pool: &SqlitePool, slug: &str, n: usize) -> sqlx::Result<Vec<String>> {
    let slugs: Vec<(String,)> = sqlx::query_as("SELECT slug FROM notes")
        .fetch_all(pool)
        .await?;
    let mut scored: Vec<(usize, String)> = slugs
        .into_iter()
        .map(|(s,)| {
            let d = if !slug.is_empty() && (s.contains(slug) || slug.contains(s.as_str())) {
                0
            } else {
                distance(slug, &s)
            };
            (d, s)
        })
        .collect();
    scored.sort();
    Ok(scored.into_iter().take(n).map(|(_, s)| s).collect())
}

/// Le graphe des notes non archivées ; les arêtes vers une note absente
/// sont gardées.
pub async fn graphe(pool: &SqlitePool) -> sqlx::Result<Graphe> {
    let noeuds: Vec<(String, String, String, bool)> = sqlx::query_as(
        "SELECT slug, title, type, pinned FROM notes WHERE archived_at IS NULL ORDER BY slug",
    )
    .fetch_all(pool)
    .await?;
    let aretes: Vec<(String, String)> = sqlx::query_as(
        "SELECT n.slug, l.target_slug FROM links l JOIN notes n ON n.id = l.source_id
         WHERE n.archived_at IS NULL ORDER BY n.slug, l.target_slug",
    )
    .fetch_all(pool)
    .await?;
    let mut degre: HashMap<&str, u32> = HashMap::new();
    for (a, b) in &aretes {
        *degre.entry(a).or_default() += 1;
        *degre.entry(b).or_default() += 1;
    }
    Ok(Graphe {
        noeuds: noeuds
            .iter()
            .map(|(slug, title, t, pinned)| Noeud {
                slug: slug.clone(),
                title: title.clone(),
                note_type: t.parse().unwrap_or(NoteType::Reference),
                degre: degre.get(slug.as_str()).copied().unwrap_or(0),
                epinglee: *pinned,
            })
            .collect(),
        aretes: aretes.into_iter().map(|(a, b)| [a, b]).collect(),
    })
}

/// Nombre d'instantanés gardés pour une note.
pub async fn nombre_de_revisions(pool: &SqlitePool, id: i64) -> sqlx::Result<i64> {
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM revisions WHERE note_id = ?")
        .bind(id)
        .fetch_one(pool)
        .await?;
    Ok(n)
}

// ---------------------------------------------------------------------
// Jetons
// ---------------------------------------------------------------------

/// Empreinte SHA-256 (hexadécimal) d'un jeton : la seule chose en base.
pub fn hash_jeton(jeton: &str) -> String {
    format!("{:x}", Sha256::digest(jeton.as_bytes()))
}

/// Vrai si le texte a la forme d'un jeton de la mémoire : `mem_` + 64
/// caractères hexadécimaux.
pub fn forme_de_jeton(text: &str) -> bool {
    text.strip_prefix(JETON_PREFIXE)
        .is_some_and(|rest| rest.len() == 64 && rest.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn nouveau_jeton() -> String {
    use std::fmt::Write as _;
    let bytes: [u8; 32] = rand::random();
    bytes
        .iter()
        .fold(String::from(JETON_PREFIXE), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// Un nom de jeton : 1 à 64 caractères parmi minuscules, chiffres, `-`, `_`.
pub fn nom_de_jeton_valide(nom: &str) -> bool {
    !nom.is_empty()
        && nom.len() <= 64
        && nom
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// Crée un jeton et rend sa valeur, à afficher une seule fois.
pub async fn creer_jeton(
    pool: &SqlitePool,
    nom: &str,
    scope: Scope,
    now: i64,
) -> anyhow::Result<String> {
    if !nom_de_jeton_valide(nom) {
        anyhow::bail!("nom de jeton invalide : minuscules, chiffres, - et _ (64 au plus)");
    }
    let jeton = nouveau_jeton();
    let result =
        sqlx::query("INSERT INTO tokens (name, scope, token_hash, created_at) VALUES (?, ?, ?, ?)")
            .bind(nom)
            .bind(scope.as_str())
            .bind(hash_jeton(&jeton))
            .bind(now)
            .execute(pool)
            .await;
    match result {
        Ok(_) => Ok(jeton),
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            anyhow::bail!("un jeton porte déjà ce nom : « {nom} »")
        }
        Err(e) => Err(e.into()),
    }
}

/// Un jeton, sans sa valeur.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct JetonInfo {
    pub name: String,
    pub scope: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

pub async fn lister_jetons(pool: &SqlitePool) -> sqlx::Result<Vec<JetonInfo>> {
    sqlx::query_as("SELECT name, scope, created_at, last_used_at FROM tokens ORDER BY name")
        .fetch_all(pool)
        .await
}

/// Révoque (efface) un jeton : faux s'il n'existait pas.
pub async fn revoquer_jeton(pool: &SqlitePool, nom: &str) -> sqlx::Result<bool> {
    let done = sqlx::query("DELETE FROM tokens WHERE name = ?")
        .bind(nom)
        .execute(pool)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// Le nom, la portée et le locataire d'un jeton présenté, `None` s'il est
/// inconnu ou révoqué (ou si son locataire stocké est invalide). `last_used_at` est écrit au plus une fois par minute.
pub async fn authentifier(
    pool: &SqlitePool,
    presente: &str,
    now: i64,
) -> sqlx::Result<Option<(String, Scope, Locataire)>> {
    if !forme_de_jeton(presente) {
        return Ok(None);
    }
    let row: Option<(i64, String, String, String)> =
        sqlx::query_as("SELECT id, name, scope, locataire FROM tokens WHERE token_hash = ?")
            .bind(hash_jeton(presente))
            .fetch_optional(pool)
            .await?;
    let Some((id, name, scope, locataire)) = row else {
        return Ok(None);
    };
    let (Ok(scope), Ok(locataire)) = (scope.parse::<Scope>(), Locataire::valider(&locataire))
    else {
        return Ok(None);
    };
    sqlx::query(
        "UPDATE tokens SET last_used_at = ? WHERE id = ? AND (last_used_at IS NULL OR last_used_at <= ?)",
    )
    .bind(now)
    .bind(id)
    .bind(now - 60)
    .execute(pool)
    .await?;
    Ok(Some((name, scope, locataire)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requetes_fts_sures() {
        assert_eq!(
            fts_query("décision quota", true).unwrap(),
            "\"décision\"* \"quota\"*"
        );
        assert_eq!(
            fts_query("a\" OR b", false).unwrap(),
            "\"a\"* OR \"OR\"* OR \"b\"*"
        );
        assert!(fts_query("  ()*\"", true).is_none());
    }

    #[test]
    fn distance_edition() {
        assert_eq!(distance("profil", "profil"), 0);
        assert_eq!(distance("profl", "profil"), 1);
        assert_eq!(distance("", "abc"), 3);
    }

    #[test]
    fn jetons() {
        let j = nouveau_jeton();
        assert!(forme_de_jeton(&j));
        assert!(!forme_de_jeton("mem_abc"));
        assert_eq!(hash_jeton(&j).len(), 64);
        assert!(nom_de_jeton_valide("claude-auto"));
        assert!(!nom_de_jeton_valide("Claude"));
    }

    /// La migration 0007 garde les jetons d'avant (identifiant, portée) et
    /// les met chez `principal` ; elle accepte ensuite la portée `service`.
    #[tokio::test]
    async fn migration_0007_garde_les_jetons_existants() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        let mut avant = sqlx::migrate!("./migrations_memoire");
        let toutes = avant.migrations.to_vec();
        avant.migrations = toutes.iter().filter(|m| m.version < 7).cloned().collect();
        avant.run(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO tokens (id, name, scope, token_hash, created_at) VALUES (42, 'ancien', 'ecriture', 'h', 5)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::migrate!("./migrations_memoire")
            .run(&pool)
            .await
            .unwrap();
        let row: (i64, String, String, i64, String) =
            sqlx::query_as("SELECT id, name, scope, created_at, locataire FROM tokens")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(
            row,
            (
                42,
                "ancien".into(),
                "ecriture".into(),
                5,
                "principal".into()
            )
        );
        creer_jeton(&pool, "svc", Scope::Service, 0).await.unwrap();
    }

    /// La migration 0008 efface le dernier relevé de compte2 et garde celui de
    /// compte1 ainsi que l'historique (`quota_releves`).
    #[tokio::test]
    async fn migration_0008_efface_compte2_du_quota() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        let mut avant = sqlx::migrate!("./migrations_memoire");
        let toutes = avant.migrations.to_vec();
        avant.migrations = toutes.iter().filter(|m| m.version < 8).cloned().collect();
        avant.run(&pool).await.unwrap();
        for compte in ["compte1", "compte2"] {
            sqlx::query(
                "INSERT INTO quota (compte, fenetre, pourcentage, resets_at, releve_at) VALUES (?, 'five_hour', 50.0, 10, 5)",
            )
            .bind(compte)
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO quota_releves (compte, fenetre, tranche, pourcentage, resets_at, releve_at) VALUES (?, 'five_hour', 0, 50.0, 10, 5)",
            )
            .bind(compte)
            .execute(&pool)
            .await
            .unwrap();
        }
        sqlx::migrate!("./migrations_memoire")
            .run(&pool)
            .await
            .unwrap();
        let quota: Vec<(String,)> = sqlx::query_as("SELECT compte FROM quota")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(quota, vec![("compte1".to_string(),)]);
        let (releves,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM quota_releves")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(releves, 2);
    }
}
