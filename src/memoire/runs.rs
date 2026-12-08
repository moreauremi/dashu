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
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader, BufWriter};
use tokio::sync::Semaphore;

use super::modele::{RUN_TAILLE_MAX, Run, RunResume, slugify};
use super::quota::{GardeComptes, compte_valide};

/// Dossier de préparation des dépôts, sous la racine des runs.
const RECEPTION: &str = ".reception";
/// Captures gardées par run, au plus.
const CAPTURES_MAX: usize = 500;
/// Runs par page de `GET /api/runs`.
pub const PAGE: i64 = 50;
/// Longueur maximale d'une ligne dont on extrait le texte et les images
/// (8 Mio). Une ligne plus longue reste dans la transcription, mais n'est
/// jamais gardée en mémoire : son rapport et ses images sont ignorés.
pub const LIGNE_EXTRACTION_MAX: usize = 8 * 1024 * 1024;
/// Octets de captures (décodées) gardés par run, au plus (40 Mio).
pub const CAPTURES_OCTETS_MAX: u64 = 40 * 1024 * 1024;

/// Un seul dépôt est lu à la fois : l'extraction d'une ligne peut prendre
/// quelques dizaines de Mo, et le service n'a que 128 Mo. Les autres
/// dépôts attendent leur tour (le flux est déjà sur le disque).
static DEPOTS: Semaphore = Semaphore::const_new(1);

/// Les plafonds de la lecture d'un dépôt (réglables par les tests).
#[derive(Clone, Copy, Debug)]
struct Limites {
    ligne: usize,
    captures_octets: u64,
}

impl Limites {
    const DEFAUT: Limites = Limites {
        ligne: LIGNE_EXTRACTION_MAX,
        captures_octets: CAPTURES_OCTETS_MAX,
    };
}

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

/// Lit une ligne sans jamais garder plus de `max` octets en mémoire.
///
/// Chaque morceau lu est aussitôt écrit dans `sortie` (la transcription,
/// brute, avec sa fin de ligne). Les `max` premiers octets (sans la fin de
/// ligne) vont dans `tampon` ; au-delà, le tampon est vidé et la ligne est
/// dite « trop longue ». Rend `None` à la fin du flux, sinon `Some(trop
/// longue)`.
async fn lire_ligne<R, W>(
    lecteur: &mut R,
    tampon: &mut Vec<u8>,
    max: usize,
    mut sortie: Option<&mut W>,
) -> std::io::Result<Option<bool>>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    tampon.clear();
    let mut vu = false;
    let mut trop_longue = false;
    loop {
        let morceau = lecteur.fill_buf().await?;
        if morceau.is_empty() {
            if !vu {
                return Ok(None);
            }
            // Dernière ligne sans fin de ligne : on la termine.
            if let Some(sortie) = sortie.as_deref_mut() {
                sortie.write_all(b"\n").await?;
            }
            return Ok(Some(trop_longue));
        }
        vu = true;
        let (pris, fini) = match morceau.iter().position(|&b| b == b'\n') {
            Some(i) => (i + 1, true),
            None => (morceau.len(), false),
        };
        let donnees = &morceau[..pris];
        if let Some(sortie) = sortie.as_deref_mut() {
            sortie.write_all(donnees).await?;
        }
        if !trop_longue {
            let contenu = donnees.strip_suffix(b"\n").unwrap_or(donnees);
            if tampon.len() + contenu.len() > max {
                trop_longue = true;
                *tampon = Vec::new();
            } else {
                tampon.extend_from_slice(contenu);
            }
        }
        lecteur.consume(pris);
        if fini {
            return Ok(Some(trop_longue));
        }
    }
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
            "compte invalide : une étiquette (minuscules sans accent, chiffres et -, 24 caractères au plus), jamais une adresse"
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
    comptes: &GardeComptes,
) -> Result<RunResume, ErreurRun> {
    recevoir_avec(pool, racine, body, now, comptes, Limites::DEFAUT).await
}

async fn recevoir_avec(
    pool: &SqlitePool,
    racine: &Path,
    body: Body,
    now: i64,
    comptes: &GardeComptes,
    limites: Limites,
) -> Result<RunResume, ErreurRun> {
    let nonce: u64 = rand::random();
    let tmp = racine.join(RECEPTION).join(format!("{nonce:016x}"));
    tokio::fs::create_dir_all(tmp.join("captures")).await?;
    let result = preparer(pool, racine, &tmp, body, now, comptes, limites).await;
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
    comptes: &GardeComptes,
    limites: Limites,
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

    // 2. Métadonnées, transcription, rapport et captures : un dépôt à la
    // fois, une ligne en mémoire à la fois, chaque capture sur le disque
    // aussitôt décodée.
    let _tour = DEPOTS
        .acquire()
        .await
        .map_err(|e| ErreurRun::Interne(e.into()))?;
    let mut lecteur = BufReader::with_capacity(64 * 1024, tokio::fs::File::open(&brut).await?);
    let mut meta: Option<MetaRun> = None;
    let mut transcript =
        BufWriter::new(tokio::fs::File::create(tmp.join("transcript.jsonl")).await?);
    let mut rapport = String::new();
    let mut fichiers: Vec<(String, i64, &'static str)> = Vec::new();
    let mut captures_octets: u64 = 0;
    let mut tampon: Vec<u8> = Vec::new();
    loop {
        let trop_longue = if meta.is_none() {
            // Première ligne (hors lignes vides) : les métadonnées, qui ne
            // vont pas dans la transcription.
            match lire_ligne(
                &mut lecteur,
                &mut tampon,
                limites.ligne,
                None::<&mut BufWriter<tokio::fs::File>>,
            )
            .await?
            {
                None => break,
                Some(trop_longue) => {
                    if tampon.iter().all(u8::is_ascii_whitespace) && !trop_longue {
                        continue;
                    }
                    if trop_longue {
                        return Err(ErreurRun::Invalide(
                            "première ligne trop longue pour des métadonnées".into(),
                        ));
                    }
                    let attendu = || {
                        ErreurRun::Invalide(
                            "première ligne : {\"memoire_run\": {…}} attendu".into(),
                        )
                    };
                    let v: Value = serde_json::from_slice(&tampon).map_err(|_| attendu())?;
                    let m = v.get("memoire_run").cloned().ok_or_else(attendu)?;
                    meta = Some(serde_json::from_value(m).map_err(|e| {
                        ErreurRun::Invalide(format!("métadonnées illisibles : {e}"))
                    })?);
                    continue;
                }
            }
        } else {
            match lire_ligne(
                &mut lecteur,
                &mut tampon,
                limites.ligne,
                Some(&mut transcript),
            )
            .await?
            {
                None => break,
                Some(trop_longue) => trop_longue,
            }
        };
        if trop_longue {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<Value>(&tampon) else {
            continue;
        };
        if let Some(texte) = texte_assistant(&v) {
            rapport = texte;
        }
        let mut trouvees = Vec::new();
        images(&v, &mut trouvees);
        for (octets, ext) in trouvees {
            if fichiers.len() >= CAPTURES_MAX
                || captures_octets + octets.len() as u64 > limites.captures_octets
            {
                continue;
            }
            captures_octets += octets.len() as u64;
            let nom = format!("{:03}.{ext}", fichiers.len() + 1);
            tokio::fs::write(tmp.join("captures").join(&nom), &octets).await?;
            fichiers.push((nom, octets.len() as i64, "capture"));
        }
    }
    drop(tampon);
    transcript.flush().await?;
    drop(transcript);
    drop(lecteur);
    tokio::fs::remove_file(&brut).await?;
    let mut meta = meta.ok_or_else(|| ErreurRun::Invalide("dépôt vide".into()))?;
    verifier(&mut meta, now)?;

    let md = run_md(&meta, &rapport);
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

    // Le compte est permis (voir `GardeComptes`) ; le verrou est gardé
    // jusqu'à l'indexation, pour que deux dépôts ne dépassent pas le plafond.
    let _compte = comptes
        .verifier(pool, &meta.compte)
        .await
        .map_err(ErreurRun::Invalide)?;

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

    // --- Dépôt : mémoire bornée (lignes, captures, un dépôt à la fois) ---

    async fn banc() -> (SqlitePool, PathBuf) {
        let n: u64 = rand::random();
        let dir = std::env::temp_dir().join(format!("memoire-runs-{n:016x}"));
        std::fs::create_dir_all(&dir).unwrap();
        let pool =
            crate::memoire::index::ouvrir(&format!("sqlite://{}", dir.join("index.db").display()))
                .await
                .unwrap();
        (pool, dir.join("runs"))
    }

    fn ligne_image(octets: usize) -> String {
        let data = STANDARD.encode(vec![7u8; octets]);
        serde_json::json!({"type":"assistant","message":{"role":"assistant","content":[
            {"type":"text","text":"Voir la capture."},
            {"type":"image","source":{"type":"base64","media_type":"image/png","data":data}}
        ]}})
        .to_string()
    }

    const META: &str =
        r#"{"memoire_run":{"compte":"perso","agent_type":"Explore","debut":1765190100}}"#;

    #[tokio::test]
    async fn lire_ligne_ne_garde_pas_une_ligne_trop_longue() {
        let texte = format!(
            "court
{}
dernier",
            "x".repeat(10_000)
        );
        let mut lecteur = BufReader::with_capacity(64, texte.as_bytes());
        let mut sortie: Vec<u8> = Vec::new();
        let mut tampon = Vec::new();
        let mut vues = Vec::new();
        while let Some(trop) = lire_ligne(&mut lecteur, &mut tampon, 100, Some(&mut sortie))
            .await
            .unwrap()
        {
            vues.push((trop, tampon.len()));
        }
        assert_eq!(vues, vec![(false, 5), (true, 0), (false, 7)]);
        // La transcription garde tout, fin de ligne comprise.
        assert_eq!(
            sortie,
            format!(
                "{texte}
"
            )
            .as_bytes()
        );
    }

    #[tokio::test]
    async fn depot_ligne_au_dela_du_plafond_ecrite_mais_pas_extraite() {
        let (pool, racine) = banc().await;
        // Plus de 8 Mio sur une seule ligne : la capture est ignorée, la
        // ligne reste dans la transcription, rien ne plante.
        let enorme = ligne_image(7 * 1024 * 1024);
        assert!(enorme.len() > LIGNE_EXTRACTION_MAX);
        let ok = ligne_image(1000);
        let corps = format!(
            "{META}
{enorme}
{}
{ok}
",
            r#"{"type":"assistant","message":{"role":"assistant","content":"Fin."}}"#
        );
        let run = recevoir(
            &pool,
            &racine,
            Body::from(corps.clone()),
            1_765_190_500,
            &GardeComptes::default(),
        )
        .await
        .unwrap();
        let dir = dossier(&racine, &run.id);
        let captures: Vec<_> = std::fs::read_dir(dir.join("captures"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(captures, vec!["001.png"]);
        assert_eq!(
            std::fs::metadata(dir.join("captures/001.png"))
                .unwrap()
                .len(),
            1000
        );
        let transcription = std::fs::read_to_string(dir.join("transcript.jsonl")).unwrap();
        assert!(transcription.contains(&enorme));
        assert_eq!(transcription.lines().count(), 3);
        let detail = detail(&pool, &racine, &run.id).await.unwrap().unwrap();
        assert!(
            detail.rapport_md.starts_with("Voir la capture."),
            "{}",
            detail.rapport_md
        );
        let _ = std::fs::remove_dir_all(racine.parent().unwrap());
    }

    #[tokio::test]
    async fn depot_captures_ecrites_au_fil_de_l_eau_et_plafonnees() {
        let (pool, racine) = banc().await;
        let limites = Limites {
            ligne: 2000,
            captures_octets: 1500,
        };
        // Trois captures de 600 octets : la troisième dépasse 1500.
        let l = ligne_image(600);
        assert!(l.len() < limites.ligne);
        let corps = format!(
            "{META}
{l}
{l}
{l}
"
        );
        let run = recevoir_avec(
            &pool,
            &racine,
            Body::from(corps),
            1_765_190_500,
            &GardeComptes::default(),
            limites,
        )
        .await
        .unwrap();
        let detail = detail(&pool, &racine, &run.id).await.unwrap().unwrap();
        let captures: Vec<_> = detail
            .fichiers
            .iter()
            .filter(|f| f.ends_with(".png"))
            .collect();
        assert_eq!(captures.len(), 2, "{:?}", detail.fichiers);
        // Le dossier de préparation est vide : rien ne traîne.
        assert_eq!(
            std::fs::read_dir(racine.join(RECEPTION)).unwrap().count(),
            0
        );
        let _ = std::fs::remove_dir_all(racine.parent().unwrap());
    }

    #[tokio::test]
    async fn depot_premiere_ligne_trop_longue_refusee() {
        let (pool, racine) = banc().await;
        let limites = Limites {
            ligne: 100,
            captures_octets: 100,
        };
        let meta = format!(
            r#"{{"memoire_run":{{"compte":"perso","titre":"{}"}}}}"#,
            "x".repeat(200)
        );
        let erreur = recevoir_avec(
            &pool,
            &racine,
            Body::from(meta),
            1,
            &GardeComptes::default(),
            limites,
        )
        .await
        .unwrap_err();
        assert!(matches!(erreur, ErreurRun::Invalide(_)), "{erreur:?}");
        let _ = std::fs::remove_dir_all(racine.parent().unwrap());
    }

    #[tokio::test]
    async fn un_seul_depot_a_la_fois() {
        // Le permis est pris : un second dépôt attend sans rien lire.
        let permis = DEPOTS.acquire().await.unwrap();
        let (pool, racine) = banc().await;
        let corps = format!(
            "{META}
"
        );
        let comptes = GardeComptes::default();
        let attente = recevoir(&pool, &racine, Body::from(corps), 1, &comptes);
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(300), attente)
                .await
                .is_err(),
            "le dépôt aurait dû attendre le permis"
        );
        drop(permis);
        let _ = std::fs::remove_dir_all(racine.parent().unwrap());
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
