//! Les runs : le travail complet d'un sous-agent (tâche, transcription,
//! captures, rapport final), déposé par un hook de Claude Code.
//!
//! **Format du dépôt** (`POST /api/runs`, `RUN_TAILLE_MAX` au plus) : le
//! corps est du JSONL (un objet JSON par ligne). La première ligne porte les
//! métadonnées, `{"memoire_run": {"compte": "perso", "agent_type": "Explore",
//! "modele": "…", "effort": "high", "titre": "…", "statut": "ok",
//! "debut": 1765190100, "fin": 1765190400, "outils": 12, "tokens": 34567}}` ;
//! les lignes suivantes sont la transcription de l'agent, telle quelle. Pas
//! de multipart : axum n'a pas cette fonction ici, et un seul flux se lit au
//! fil de l'eau, sans tout garder en mémoire (le service est limité à
//! 128 Mo).
//!
//! **Rangement** : `<runs>/<AAAA-MM-JJ>/<HHMMSS>-<agent>/` (heure UTC du
//! début), avec `run.md` (en-tête, puis le rapport final : le dernier texte
//! de l'agent), `transcript.jsonl` (brut, non compressé : aucune bibliothèque
//! gzip n'est une dépendance de dashu) et `captures/001.png`… (les images
//! base64 de la transcription). Le dossier est préparé sous
//! `<runs>/.reception/`, puis renommé : même point de montage.
//!
//! **Rétention** : au démarrage puis toutes les 24 h, les runs de plus de
//! `RUNS_RETENTION_JOURS` jours partent, puis les plus anciens jusqu'à
//! repasser sous `RUNS_QUOTA_OCTETS`.
//!
//! Aucun outil MCP ne renvoie un run : ils ne servent qu'à Rémi.

use std::path::{Path, PathBuf};

use axum::body::Body;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use http_body_util::BodyExt;
use serde::Deserialize;
use serde_json::Value;
use sqlx::SqlitePool;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, BufWriter};

use super::modele::{RUN_TAILLE_MAX, Run, RunResume, slugify};
use super::quota::compte_valide;

/// Dossier de préparation des dépôts, sous la racine des runs.
const RECEPTION: &str = ".reception";
/// Captures gardées par run, au plus.
const CAPTURES_MAX: usize = 500;
/// Runs par page de `GET /api/runs`.
pub const PAGE: i64 = 50;

/// Les métadonnées d'un run (première ligne du dépôt).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct MetaRun {
    pub compte: String,
    pub agent_type: String,
    pub modele: String,
    pub effort: String,
    pub titre: String,
    pub statut: String,
    pub debut: i64,
    pub fin: Option<i64>,
    pub outils: i64,
    pub tokens: i64,
}

#[derive(Debug)]
pub enum ErreurRun {
    /// Plus de `RUN_TAILLE_MAX` octets : 413.
    TropGros,
    /// Dépôt mal formé : 400, avec un message.
    Invalide(String),
    Interne(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for ErreurRun {
    fn from(e: E) -> Self {
        ErreurRun::Interne(e.into())
    }
}

fn couper(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// Un nom de fichier de run : minuscules, chiffres, `.`, `-`, `_`, sans
/// `..` ni point au début.
pub fn nom_valide(nom: &str) -> bool {
    !nom.is_empty()
        && nom.len() <= 64
        && !nom.starts_with('.')
        && !nom.contains("..")
        && nom.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-' || b == b'_'
        })
}

/// Ce que la lecture de la transcription a trouvé.
#[derive(Default)]
struct Extraction {
    rapport: String,
    captures: Vec<(Vec<u8>, &'static str)>,
}

/// Le texte d'un message de l'assistant, s'il en est un.
fn texte_assistant(v: &Value) -> Option<String> {
    let message = v.get("message").unwrap_or(v);
    let est_assistant = v.get("type").and_then(Value::as_str) == Some("assistant")
        || message.get("role").and_then(Value::as_str) == Some("assistant");
    if !est_assistant {
        return None;
    }
    let texte = match message.get("content")? {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .filter(|i| i.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|i| i.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n\n"),
        _ => return None,
    };
    let texte = texte.trim();
    (!texte.is_empty()).then(|| texte.to_string())
}

/// Les images base64 d'une valeur, à toute profondeur.
fn images(v: &Value, out: &mut Vec<(Vec<u8>, &'static str)>) {
    match v {
        Value::Object(map) => {
            if map.get("type").and_then(Value::as_str) == Some("image")
                && let Some(source) = map.get("source")
                && source.get("type").and_then(Value::as_str) == Some("base64")
                && let Some(data) = source.get("data").and_then(Value::as_str)
            {
                let ext = match source.get("media_type").and_then(Value::as_str) {
                    Some("image/png") => Some("png"),
                    Some("image/jpeg") | Some("image/jpg") => Some("jpg"),
                    Some("image/webp") => Some("webp"),
                    Some("image/gif") => Some("gif"),
                    _ => None,
                };
                if let Some(ext) = ext
                    && out.len() < CAPTURES_MAX
                    && let Ok(bytes) = STANDARD.decode(data.trim())
                {
                    out.push((bytes, ext));
                }
                return;
            }
            for value in map.values() {
                images(value, out);
            }
        }
        Value::Array(items) => {
            for item in items {
                images(item, out);
            }
        }
        _ => {}
    }
}

fn champ(cle: &str, valeur: &str) -> String {
    format!(
        "{cle}: {}\n",
        serde_json::to_string(valeur).unwrap_or_default()
    )
}

/// `run.md` : un en-tête (textes en JSON, lisibles comme du YAML), puis le
/// rapport final.
fn run_md(meta: &MetaRun, rapport: &str) -> String {
    let mut out = String::from("---\n");
    out.push_str(&champ("compte", &meta.compte));
    out.push_str(&champ("agent", &meta.agent_type));
    out.push_str(&champ("modele", &meta.modele));
    out.push_str(&champ("effort", &meta.effort));
    out.push_str(&champ("tache", &meta.titre));
    out.push_str(&champ("statut", &meta.statut));
    out.push_str(&format!("debut: {}\n", meta.debut));
    if let Some(fin) = meta.fin {
        out.push_str(&format!("fin: {fin}\n"));
        out.push_str(&format!("duree: {}\n", (fin - meta.debut).max(0)));
    }
    out.push_str(&format!("outils: {}\n", meta.outils));
    out.push_str(&format!("tokens: {}\n", meta.tokens));
    out.push_str("---\n");
    out.push_str(rapport);
    if !rapport.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// Relit `run.md` : métadonnées et rapport.
pub fn lire_run_md(text: &str) -> Option<(MetaRun, String)> {
    let rest = text.strip_prefix("---\n")?;
    let fin = rest.find("\n---\n")?;
    let (header, body) = (&rest[..fin], &rest[fin + 5..]);
    let mut meta = MetaRun::default();
    for line in header.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let v = v.trim();
        let texte = || serde_json::from_str::<String>(v).unwrap_or_else(|_| v.to_string());
        let nombre = || v.parse::<i64>().unwrap_or(0);
        match k.trim() {
            "compte" => meta.compte = texte(),
            "agent" => meta.agent_type = texte(),
            "modele" => meta.modele = texte(),
            "effort" => meta.effort = texte(),
            "tache" => meta.titre = texte(),
            "statut" => meta.statut = texte(),
            "debut" => meta.debut = nombre(),
            "fin" => meta.fin = v.parse().ok(),
            "outils" => meta.outils = nombre(),
            "tokens" => meta.tokens = nombre(),
            _ => {}
        }
    }
    Some((meta, body.to_string()))
}

fn verifier(meta: &mut MetaRun, now: i64) -> Result<(), ErreurRun> {
    if !compte_valide(&meta.compte) {
        return Err(ErreurRun::Invalide(
            "compte invalide : une étiquette (minuscules, chiffres, - et _), jamais une adresse"
                .into(),
        ));
    }
    meta.agent_type = couper(&meta.agent_type, 64);
    meta.modele = couper(&meta.modele, 64);
    meta.effort = couper(&meta.effort, 32);
    meta.statut = couper(&meta.statut, 32);
    meta.titre = couper(&meta.titre, 2000);
    if meta.debut <= 0 {
        meta.debut = meta.fin.unwrap_or(now);
    }
    Ok(())
}

/// Reçoit un dépôt de run, le range et l'indexe.
pub async fn recevoir(
    pool: &SqlitePool,
    racine: &Path,
    body: Body,
    now: i64,
) -> Result<RunResume, ErreurRun> {
    let nonce: u64 = rand::random();
    let tmp = racine.join(RECEPTION).join(format!("{nonce:016x}"));
    tokio::fs::create_dir_all(tmp.join("captures")).await?;
    let result = preparer(pool, racine, &tmp, body, now).await;
    if tokio::fs::try_exists(&tmp).await.unwrap_or(false) {
        let _ = tokio::fs::remove_dir_all(&tmp).await;
    }
    result
}

async fn preparer(
    pool: &SqlitePool,
    racine: &Path,
    tmp: &Path,
    mut body: Body,
    now: i64,
) -> Result<RunResume, ErreurRun> {
    // 1. Le flux, sur le disque, compté.
    let brut = tmp.join("depot.jsonl");
    {
        let mut out = BufWriter::new(tokio::fs::File::create(&brut).await?);
        let mut total: u64 = 0;
        while let Some(frame) = body.frame().await {
            let frame =
                frame.map_err(|e| ErreurRun::Invalide(format!("envoi interrompu : {e}")))?;
            if let Ok(data) = frame.into_data() {
                total += data.len() as u64;
                if total > RUN_TAILLE_MAX {
                    return Err(ErreurRun::TropGros);
                }
                out.write_all(&data).await?;
            }
        }
        out.flush().await?;
    }

    // 2. Métadonnées, transcription, rapport et captures.
    let mut lines = BufReader::new(tokio::fs::File::open(&brut).await?).lines();
    let mut meta: Option<MetaRun> = None;
    let mut transcript =
        BufWriter::new(tokio::fs::File::create(tmp.join("transcript.jsonl")).await?);
    let mut extraction = Extraction::default();
    while let Some(line) = lines.next_line().await? {
        if meta.is_none() {
            if line.trim().is_empty() {
                continue;
            }
            let v: Value = serde_json::from_str(&line).map_err(|_| {
                ErreurRun::Invalide("première ligne : {\"memoire_run\": {…}} attendu".into())
            })?;
            let m = v.get("memoire_run").cloned().ok_or_else(|| {
                ErreurRun::Invalide("première ligne : {\"memoire_run\": {…}} attendu".into())
            })?;
            meta = Some(
                serde_json::from_value(m)
                    .map_err(|e| ErreurRun::Invalide(format!("métadonnées illisibles : {e}")))?,
            );
            continue;
        }
        transcript.write_all(line.as_bytes()).await?;
        transcript.write_all(b"\n").await?;
        if let Ok(v) = serde_json::from_str::<Value>(&line) {
            if let Some(texte) = texte_assistant(&v) {
                extraction.rapport = texte;
            }
            images(&v, &mut extraction.captures);
        }
    }
    transcript.flush().await?;
    drop(transcript);
    tokio::fs::remove_file(&brut).await?;
    let mut meta = meta.ok_or_else(|| ErreurRun::Invalide("dépôt vide".into()))?;
    verifier(&mut meta, now)?;

    let mut fichiers: Vec<(String, i64, &'static str)> = Vec::new();
    for (i, (bytes, ext)) in extraction.captures.iter().enumerate() {
        let nom = format!("{:03}.{ext}", i + 1);
        tokio::fs::write(tmp.join("captures").join(&nom), bytes).await?;
        fichiers.push((nom, bytes.len() as i64, "capture"));
    }
    let md = run_md(&meta, &extraction.rapport);
    tokio::fs::write(tmp.join("run.md"), &md).await?;
    let taille_transcript = tokio::fs::metadata(tmp.join("transcript.jsonl"))
        .await?
        .len();
    fichiers.insert(0, ("run.md".into(), md.len() as i64, "rapport"));
    fichiers.insert(
        1,
        (
            "transcript.jsonl".into(),
            taille_transcript as i64,
            "transcription",
        ),
    );

    // 3. Le dossier final : `<AAAA-MM-JJ>/<HHMMSS>-<agent>`.
    let debut = chrono::DateTime::from_timestamp(meta.debut, 0).unwrap_or_default();
    let jour = debut.format("%Y-%m-%d").to_string();
    let mut agent = slugify(&meta.agent_type);
    agent.truncate(40);
    let agent = agent.trim_end_matches('-');
    let agent = if agent.is_empty() { "agent" } else { agent };
    let base = format!("{}-{agent}", debut.format("%H%M%S"));
    tokio::fs::create_dir_all(racine.join(&jour)).await?;
    let mut nom = base.clone();
    let mut n = 2;
    while tokio::fs::try_exists(racine.join(&jour).join(&nom)).await? {
        nom = format!("{base}-{n}");
        n += 1;
    }
    let chemin = format!("{jour}/{nom}");
    tokio::fs::rename(tmp, racine.join(&jour).join(&nom)).await?;

    indexer(pool, &chemin, &meta, &fichiers, now).await?;
    Ok(resume(&chemin, &meta))
}

fn resume(chemin: &str, meta: &MetaRun) -> RunResume {
    RunResume {
        id: chemin.to_string(),
        compte: meta.compte.clone(),
        agent_type: meta.agent_type.clone(),
        modele: meta.modele.clone(),
        effort: meta.effort.clone(),
        titre: meta.titre.clone(),
        statut: meta.statut.clone(),
        debut: meta.debut,
        fin: meta.fin,
        outils: meta.outils,
        tokens: meta.tokens,
    }
}

async fn indexer(
    pool: &SqlitePool,
    chemin: &str,
    meta: &MetaRun,
    fichiers: &[(String, i64, &str)],
    _now: i64,
) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    indexer_dans(&mut tx, chemin, meta, fichiers).await?;
    tx.commit().await
}

async fn indexer_dans(
    conn: &mut sqlx::SqliteConnection,
    chemin: &str,
    meta: &MetaRun,
    fichiers: &[(String, i64, &str)],
) -> sqlx::Result<()> {
    let taille: i64 = fichiers.iter().map(|f| f.1).sum();
    let (id,): (i64,) = sqlx::query_as(
        "INSERT INTO runs (chemin, compte, agent, modele, effort, tache, statut, debut, fin, duree,
                           outils, tokens, taille, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(chemin)
    .bind(&meta.compte)
    .bind(&meta.agent_type)
    .bind(&meta.modele)
    .bind(&meta.effort)
    .bind(&meta.titre)
    .bind(&meta.statut)
    .bind(meta.debut)
    .bind(meta.fin)
    .bind(meta.fin.map(|f| (f - meta.debut).max(0)))
    .bind(meta.outils)
    .bind(meta.tokens)
    .bind(taille)
    .bind(meta.debut)
    .fetch_one(&mut *conn)
    .await?;
    for (nom, taille, kind) in fichiers {
        sqlx::query("INSERT INTO run_fichiers (run_id, nom, taille, type) VALUES (?, ?, ?, ?)")
            .bind(id)
            .bind(nom)
            .bind(taille)
            .bind(kind)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct RunBrut {
    chemin: String,
    compte: String,
    agent: String,
    modele: String,
    effort: String,
    tache: String,
    statut: String,
    debut: i64,
    fin: Option<i64>,
    outils: i64,
    tokens: i64,
}

impl From<RunBrut> for RunResume {
    fn from(r: RunBrut) -> Self {
        RunResume {
            id: r.chemin,
            compte: r.compte,
            agent_type: r.agent,
            modele: r.modele,
            effort: r.effort,
            titre: r.tache,
            statut: r.statut,
            debut: r.debut,
            fin: r.fin,
            outils: r.outils,
            tokens: r.tokens,
        }
    }
}

const RUN_COLONNES: &str =
    "chemin, compte, agent, modele, effort, tache, statut, debut, fin, outils, tokens";

/// Les runs, du plus récent au plus ancien, 50 par page : `avant` (secondes
/// Unix) donne la page suivante.
pub async fn lister(
    pool: &SqlitePool,
    compte: Option<&str>,
    statut: Option<&str>,
    avant: Option<i64>,
) -> sqlx::Result<Vec<RunResume>> {
    let rows: Vec<RunBrut> = sqlx::query_as(&format!(
        "SELECT {RUN_COLONNES} FROM runs
         WHERE (?1 IS NULL OR compte = ?1) AND (?2 IS NULL OR statut = ?2) AND (?3 IS NULL OR created_at < ?3)
         ORDER BY created_at DESC, id DESC LIMIT ?4"
    ))
    .bind(compte)
    .bind(statut)
    .bind(avant)
    .bind(PAGE)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

/// Un run complet : en-tête, rapport final, fichiers.
pub async fn detail(pool: &SqlitePool, racine: &Path, id: &str) -> anyhow::Result<Option<Run>> {
    let row: Option<RunBrut> =
        sqlx::query_as(&format!("SELECT {RUN_COLONNES} FROM runs WHERE chemin = ?"))
            .bind(id)
            .fetch_optional(pool)
            .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let noms: Vec<(String,)> = sqlx::query_as(
        "SELECT f.nom FROM run_fichiers f JOIN runs r ON r.id = f.run_id WHERE r.chemin = ?
         ORDER BY CASE f.type WHEN 'rapport' THEN 0 WHEN 'transcription' THEN 1 ELSE 2 END, f.nom",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;
    let rapport = match tokio::fs::read_to_string(dossier(racine, &row.chemin).join("run.md")).await
    {
        Ok(text) => lire_run_md(&text).map(|(_, r)| r).unwrap_or_default(),
        Err(_) => String::new(),
    };
    Ok(Some(Run {
        resume: row.into(),
        rapport_md: rapport,
        fichiers: noms.into_iter().map(|(n,)| n).collect(),
    }))
}

fn dossier(racine: &Path, chemin: &str) -> PathBuf {
    let mut path = racine.to_path_buf();
    for part in chemin.split('/') {
        path.push(part);
    }
    path
}

/// Le chemin d'un fichier d'un run, `None` si le run ou le fichier n'existe
/// pas, ou si le nom n'est pas valable. Le nom doit figurer dans l'index du
/// run : rien d'autre n'est servi.
pub async fn fichier(
    pool: &SqlitePool,
    racine: &Path,
    id: &str,
    nom: &str,
) -> sqlx::Result<Option<PathBuf>> {
    if !nom_valide(nom) {
        return Ok(None);
    }
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT r.chemin, f.type FROM run_fichiers f JOIN runs r ON r.id = f.run_id
         WHERE r.chemin = ? AND f.nom = ?",
    )
    .bind(id)
    .bind(nom)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|(chemin, kind)| {
        let dir = dossier(racine, &chemin);
        if kind == "capture" {
            dir.join("captures").join(nom)
        } else {
            dir.join(nom)
        }
    }))
}

async fn effacer(pool: &SqlitePool, racine: &Path, id: i64, chemin: &str) -> anyhow::Result<()> {
    let dir = dossier(racine, chemin);
    match tokio::fs::remove_dir_all(&dir).await {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    // Le dossier du jour, s'il est vide.
    if let Some(parent) = dir.parent() {
        let _ = tokio::fs::remove_dir(parent).await;
    }
    sqlx::query("DELETE FROM runs WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Rétention : efface les runs de plus de `jours` jours, puis les plus
/// anciens jusqu'à repasser sous `plafond` octets. Rend le nombre de runs
/// effacés.
pub async fn retention(
    pool: &SqlitePool,
    racine: &Path,
    now: i64,
    jours: i64,
    plafond: u64,
) -> anyhow::Result<usize> {
    let mut effaces = 0;
    let vieux: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, chemin FROM runs WHERE created_at < ? ORDER BY created_at")
            .bind(now - jours * 86_400)
            .fetch_all(pool)
            .await?;
    for (id, chemin) in vieux {
        effacer(pool, racine, id, &chemin).await?;
        effaces += 1;
    }
    let tous: Vec<(i64, String, i64)> =
        sqlx::query_as("SELECT id, chemin, taille FROM runs ORDER BY created_at, id")
            .fetch_all(pool)
            .await?;
    let mut total: u64 = tous.iter().map(|r| r.2.max(0) as u64).sum();
    for (id, chemin, taille) in tous {
        if total <= plafond {
            break;
        }
        effacer(pool, racine, id, &chemin).await?;
        total = total.saturating_sub(taille.max(0) as u64);
        effaces += 1;
    }
    if effaces > 0 {
        tracing::info!(effaces, "rétention des runs");
    }
    Ok(effaces)
}

/// Reconstruit l'index des runs à partir des dossiers.
pub async fn reindexer(pool: &SqlitePool, racine: &Path) -> anyhow::Result<usize> {
    let mut trouves = Vec::new();
    if let Ok(mut jours) = tokio::fs::read_dir(racine).await {
        while let Some(jour) = jours.next_entry().await? {
            let Some(nom_jour) = jour.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if nom_jour.starts_with('.') || !jour.file_type().await?.is_dir() {
                continue;
            }
            let mut runs = tokio::fs::read_dir(jour.path()).await?;
            while let Some(run) = runs.next_entry().await? {
                let Some(nom) = run.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                if !run.file_type().await?.is_dir() {
                    continue;
                }
                let Ok(text) = tokio::fs::read_to_string(run.path().join("run.md")).await else {
                    continue;
                };
                let Some((meta, _)) = lire_run_md(&text) else {
                    continue;
                };
                let mut fichiers = vec![("run.md".to_string(), text.len() as i64, "rapport")];
                if let Ok(m) = tokio::fs::metadata(run.path().join("transcript.jsonl")).await {
                    fichiers.push(("transcript.jsonl".into(), m.len() as i64, "transcription"));
                }
                if let Ok(mut captures) = tokio::fs::read_dir(run.path().join("captures")).await {
                    let mut noms = Vec::new();
                    while let Some(c) = captures.next_entry().await? {
                        let Some(n) = c.file_name().to_str().map(str::to_string) else {
                            continue;
                        };
                        let meta = tokio::fs::symlink_metadata(c.path()).await?;
                        if nom_valide(&n) && meta.is_file() {
                            noms.push((n, meta.len() as i64, "capture"));
                        }
                    }
                    noms.sort();
                    fichiers.extend(noms);
                }
                trouves.push((format!("{nom_jour}/{nom}"), meta, fichiers));
            }
        }
    }
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM runs").execute(&mut *tx).await?;
    for (chemin, meta, fichiers) in &trouves {
        indexer_dans(&mut tx, chemin, meta, fichiers).await?;
    }
    tx.commit().await?;
    Ok(trouves.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noms_de_fichier() {
        assert!(nom_valide("001.png"));
        assert!(nom_valide("run.md"));
        assert!(!nom_valide("../run.md"));
        assert!(!nom_valide("a..b"));
        assert!(!nom_valide(".cache"));
        assert!(!nom_valide("A.png"));
        assert!(!nom_valide("a/b"));
    }

    #[test]
    fn run_md_aller_retour() {
        let meta = MetaRun {
            compte: "perso".into(),
            agent_type: "Explore".into(),
            titre: "Tâche « x »\nsur deux lignes".into(),
            debut: 100,
            fin: Some(160),
            outils: 3,
            tokens: 42,
            ..Default::default()
        };
        let text = run_md(&meta, "Rapport\n");
        let (back, rapport) = lire_run_md(&text).unwrap();
        assert_eq!(back.titre, meta.titre);
        assert_eq!(back.fin, Some(160));
        assert_eq!(back.tokens, 42);
        assert_eq!(rapport, "Rapport\n");
    }

    #[test]
    fn extraction() {
        let v: Value = serde_json::json!({"type":"assistant","message":{"role":"assistant","content":[
            {"type":"text","text":"Fini."},
            {"type":"image","source":{"type":"base64","media_type":"image/png","data":"iVBORw0KGgo="}}
        ]}});
        assert_eq!(texte_assistant(&v).unwrap(), "Fini.");
        let mut out = Vec::new();
        images(&v, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].1, "png");
    }
}
