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
//! **Usage** : les tokens de chaque réponse de l'API (voir `usage`) sont
//! comptés pendant la lecture du dépôt et rangés dans `usage_runs`. Les runs
//! reçus avant (`usage_calcule = 0`) sont rattrapés en tâche de fond
//! (`rattraper_usage`), un à la fois, depuis leur `transcript.jsonl`.
//!
//! **Conversation principale** : le hook `Stop` n'envoie pas de run mais un
//! résumé déjà compté (`POST /api/usage`, `usage::DepotUsage`), additionné
//! par `deposer_usage` dans `usage_runs` sous `principal/<jour>/<session>`.
//! Il n'y a ni run ni fichier derrière ces lignes, et aucun texte.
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
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader, BufWriter};
use tokio::sync::Semaphore;

use super::index::fts_query;
use super::modele::{
    HISTORIQUE_LIGNES_MAX, Historique, HistoriqueLigne, RUN_TAILLE_MAX, Run, RunResume,
    UsageModele, UsageTotaux, slugify,
};
use super::quota::{GardeComptes, compte_valide};
use super::secrets;
use super::usage::{AGENT_PRINCIPAL, DepotUsage, Extracteur, UsageRun};
use super::vecteurs::stockage;
use crate::time;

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

/// Ce qui remplace, dans la transcription, une ligne trop grosse pour être
/// triée (voir `preparer`).
const LIGNE_ECARTEE: &[u8] =
    b"{\"memoire_ligne_ecartee\":\"trop longue pour retirer les secrets\"}\n";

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
/// Les `max` premiers octets (sans la fin de ligne) vont dans `tampon` ;
/// au-delà, le tampon est vidé et la ligne est dite « trop longue ». Rend
/// `None` à la fin du flux, sinon `Some(trop longue)`.
async fn lire_ligne<R>(
    lecteur: &mut R,
    tampon: &mut Vec<u8>,
    max: usize,
) -> std::io::Result<Option<bool>>
where
    R: AsyncBufRead + Unpin,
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
            return Ok(Some(trop_longue));
        }
        vu = true;
        let (pris, fini) = match morceau.iter().position(|&b| b == b'\n') {
            Some(i) => (i + 1, true),
            None => (morceau.len(), false),
        };
        let donnees = &morceau[..pris];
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
    // « principal » désigne la conversation principale dans `usage_runs`.
    if meta.agent_type == AGENT_PRINCIPAL {
        meta.agent_type = format!("{AGENT_PRINCIPAL}-agent");
    }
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
    let mut usage = Extracteur::default();
    let mut retires = 0;
    loop {
        let trop_longue = if meta.is_none() {
            // Première ligne (hors lignes vides) : les métadonnées, qui ne
            // vont pas dans la transcription.
            match lire_ligne(&mut lecteur, &mut tampon, limites.ligne).await? {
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
            match lire_ligne(&mut lecteur, &mut tampon, limites.ligne).await? {
                None => break,
                Some(trop_longue) => trop_longue,
            }
        };
        if trop_longue {
            // Trop grosse pour être filtrée : rien ne dit qu'elle est sans
            // secret, elle n'est pas gardée.
            transcript.write_all(LIGNE_ECARTEE).await?;
            continue;
        }
        // Les secrets partent avant toute écriture sur le disque.
        let ligne = String::from_utf8_lossy(&tampon);
        let (ligne, n) = secrets::retirer_json(&ligne);
        retires += n;
        transcript.write_all(ligne.as_bytes()).await?;
        transcript.write_all(b"\n").await?;
        usage.ligne(ligne.as_bytes());
        let Ok(v) = serde_json::from_str::<Value>(&ligne) else {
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
    // Le rapport et les métadonnées (le titre vient de la tâche, le type
    // d'agent du hook) passent aussi par le tri.
    let (propre, n) = secrets::retirer(&rapport);
    retires += n;
    rapport = propre.into_owned();
    for texte in [
        &mut meta.agent_type,
        &mut meta.modele,
        &mut meta.effort,
        &mut meta.titre,
    ] {
        let (propre, n) = secrets::retirer(texte);
        retires += n;
        if n > 0 {
            *texte = propre.into_owned();
        }
    }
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
    if retires > 0 {
        // Le nombre seulement, jamais ce qui a été retiré.
        tracing::info!(run = chemin, "{retires} secrets retirés");
    }

    let usage = usage.usage;
    indexer(pool, &chemin, &meta, &rapport, &fichiers, &usage).await?;
    let mut run = resume(&chemin, &meta);
    run.usage = Some(super::usage::total(usage.values()));
    run.usage_modeles = usage
        .iter()
        .map(|((modele, palier), u)| UsageModele {
            modele: modele.clone(),
            palier: palier.clone(),
            usage: *u,
        })
        .collect();
    Ok(run)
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
        usage: None,
        usage_modeles: Vec::new(),
    }
}

async fn indexer(
    pool: &SqlitePool,
    chemin: &str,
    meta: &MetaRun,
    rapport: &str,
    fichiers: &[(String, i64, &str)],
    usage: &UsageRun,
) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    indexer_dans(&mut tx, chemin, meta, rapport, fichiers, usage).await?;
    tx.commit().await
}

/// Indexe un run, ou le met à jour s'il l'est déjà (même chemin, même id :
/// ses morceaux inchangés gardent leur vecteur).
async fn indexer_dans(
    conn: &mut sqlx::SqliteConnection,
    chemin: &str,
    meta: &MetaRun,
    rapport: &str,
    fichiers: &[(String, i64, &str)],
    usage: &UsageRun,
) -> sqlx::Result<()> {
    let taille: i64 = fichiers.iter().map(|f| f.1).sum();
    let (id,): (i64,) = sqlx::query_as(
        "INSERT INTO runs (chemin, compte, agent, modele, effort, tache, statut, debut, fin, duree,
                           outils, tokens, taille, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (chemin) DO UPDATE SET compte = excluded.compte, agent = excluded.agent,
            modele = excluded.modele, effort = excluded.effort, tache = excluded.tache,
            statut = excluded.statut, debut = excluded.debut, fin = excluded.fin,
            duree = excluded.duree, outils = excluded.outils, tokens = excluded.tokens,
            taille = excluded.taille, created_at = excluded.created_at
         RETURNING id",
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
    sqlx::query("DELETE FROM run_fichiers WHERE run_id = ?")
        .bind(id)
        .execute(&mut *conn)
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
    indexer_recherche(conn, id, &meta.titre, &meta.agent_type, rapport).await?;
    ecrire_usage(conn, chemin, usage).await
}

/// La recherche d'un run : `runs_fts` et ses morceaux, d'après sa tâche, son
/// agent et son rapport. La transcription n'y entre jamais.
async fn indexer_recherche(
    conn: &mut sqlx::SqliteConnection,
    id: i64,
    tache: &str,
    agent: &str,
    rapport: &str,
) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM runs_fts WHERE rowid = ?")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("INSERT INTO runs_fts (rowid, tache, agent, rapport) VALUES (?, ?, ?, ?)")
        .bind(id)
        .bind(tache)
        .bind(agent)
        .bind(rapport)
        .execute(&mut *conn)
        .await?;
    stockage::mettre_a_jour_run(conn, id, tache, rapport).await
}

/// Rattrapage : met dans la recherche les runs indexés avant la migration
/// 0006 (sans ligne dans `runs_fts`), d'après leur `run.md`. Un `run.md`
/// illisible compte pour un rapport vide, pour ne pas reboucler dessus.
/// Rend le nombre de runs traités.
pub async fn rattraper_recherche(pool: &SqlitePool, racine: &Path) -> anyhow::Result<usize> {
    let manquants: Vec<(i64, String, String, String)> = sqlx::query_as(
        "SELECT id, chemin, tache, agent FROM runs
         WHERE id NOT IN (SELECT rowid FROM runs_fts) ORDER BY id",
    )
    .fetch_all(pool)
    .await?;
    for (id, chemin, tache, agent) in &manquants {
        let rapport = match tokio::fs::read_to_string(dossier(racine, chemin).join("run.md")).await
        {
            Ok(text) => lire_run_md(&text).map(|(_, r)| r).unwrap_or_default(),
            Err(error) => {
                tracing::warn!(run = chemin, "rapport illisible : {error}");
                String::new()
            }
        };
        let mut tx = pool.begin().await?;
        // Effacé entre-temps : rien à indexer.
        let existe: Option<(i64,)> = sqlx::query_as("SELECT id FROM runs WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
        if existe.is_some() {
            indexer_recherche(&mut tx, *id, tache, agent, &rapport).await?;
        }
        tx.commit().await?;
    }
    if !manquants.is_empty() {
        tracing::info!(runs = manquants.len(), "runs mis dans la recherche");
    }
    Ok(manquants.len())
}

/// Remplace l'usage d'un run (ses étiquettes sont reprises de `runs`) et le
/// marque calculé. Sans run de ce chemin (effacé entre-temps), rien n'est
/// écrit.
async fn ecrire_usage(
    conn: &mut sqlx::SqliteConnection,
    chemin: &str,
    usage: &UsageRun,
) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM usage_runs WHERE chemin = ?")
        .bind(chemin)
        .execute(&mut *conn)
        .await?;
    for ((modele, palier), t) in usage {
        sqlx::query(
            "INSERT INTO usage_runs (chemin, modele, palier, compte, agent, effort, statut, debut,
                                     duree, outils, messages, entree, sortie, reflexion, cache_5m,
                                     cache_1h, cache_lu, recherches_web)
             SELECT chemin, ?, ?, compte, agent, effort, statut, debut, duree, outils,
                    ?, ?, ?, ?, ?, ?, ?, ?
             FROM runs WHERE chemin = ?",
        )
        .bind(modele)
        .bind(palier)
        .bind(t.messages)
        .bind(t.entree)
        .bind(t.sortie)
        .bind(t.reflexion)
        .bind(t.cache_5m)
        .bind(t.cache_1h)
        .bind(t.cache_lu)
        .bind(t.recherches_web)
        .bind(chemin)
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query("UPDATE runs SET usage_calcule = 1 WHERE chemin = ?")
        .bind(chemin)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Additionne le dépôt d'une conversation principale à `usage_runs`, sous
/// `principal/<jour>/<session>` (agent `principal`, statut `ok`, sans durée
/// ni outils : ces chiffres ne servent qu'aux runs). Un second dépôt de la
/// même session et du même jour s'ajoute au premier : le hook n'envoie que
/// les messages nouveaux. Rien n'est stocké hors des nombres et des
/// étiquettes validées. Le compte est vérifié (`MEMOIRE_COMPTES`) et gardé
/// jusqu'à l'écriture, comme pour un run.
pub async fn deposer_usage(
    pool: &SqlitePool,
    comptes: &GardeComptes,
    depot: &DepotUsage,
    now: i64,
) -> Result<(), ErreurRun> {
    depot.valider(now).map_err(ErreurRun::Invalide)?;
    let _compte = comptes
        .verifier(pool, &depot.compte)
        .await
        .map_err(ErreurRun::Invalide)?;
    let chemin = depot.chemin();
    let mut tx = pool.begin().await?;
    for l in &depot.lignes {
        sqlx::query(
            "INSERT INTO usage_runs (chemin, modele, palier, compte, agent, statut, debut,
                                     messages, entree, sortie, reflexion, cache_5m, cache_1h,
                                     cache_lu, recherches_web)
             VALUES (?, ?, ?, ?, ?, 'ok', ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (chemin, modele, palier) DO UPDATE SET
                 debut = MIN(debut, excluded.debut),
                 messages = messages + excluded.messages,
                 entree = entree + excluded.entree,
                 sortie = sortie + excluded.sortie,
                 reflexion = reflexion + excluded.reflexion,
                 cache_5m = cache_5m + excluded.cache_5m,
                 cache_1h = cache_1h + excluded.cache_1h,
                 cache_lu = cache_lu + excluded.cache_lu,
                 recherches_web = recherches_web + excluded.recherches_web",
        )
        .bind(&chemin)
        .bind(&l.modele)
        .bind(&l.palier)
        .bind(&depot.compte)
        .bind(AGENT_PRINCIPAL)
        .bind(depot.debut)
        .bind(l.messages)
        .bind(l.entree)
        .bind(l.sortie)
        .bind(l.reflexion)
        .bind(l.cache_5m)
        .bind(l.cache_1h)
        .bind(l.cache_lu)
        .bind(l.recherches_web)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// L'usage d'une transcription sur le disque, lue ligne à ligne (une ligne
/// de `ligne_max` octets au plus en mémoire ; une plus longue est ignorée).
/// Un lien symbolique n'est pas suivi : usage vide.
async fn usage_du_fichier(chemin: &Path, ligne_max: usize) -> std::io::Result<UsageRun> {
    let mut usage = Extracteur::default();
    match tokio::fs::symlink_metadata(chemin).await {
        Ok(m) if m.is_file() => {}
        Ok(_) => return Ok(usage.usage),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(usage.usage),
        Err(e) => return Err(e),
    }
    let mut lecteur = BufReader::with_capacity(64 * 1024, tokio::fs::File::open(chemin).await?);
    let mut tampon = Vec::new();
    while let Some(trop_longue) = lire_ligne(&mut lecteur, &mut tampon, ligne_max).await? {
        if !trop_longue {
            usage.ligne(&tampon);
        }
    }
    Ok(usage.usage)
}

/// Rattrapage : calcule l'usage des runs indexés sans (`usage_calcule = 0`),
/// un run à la fois, sous le même permis que les dépôts (mémoire bornée).
/// Rend le nombre de runs traités.
pub async fn rattraper_usage(pool: &SqlitePool, racine: &Path) -> anyhow::Result<usize> {
    let mut faits = 0;
    let mut dernier = 0_i64;
    loop {
        let suivant: Option<(i64, String)> = sqlx::query_as(
            "SELECT id, chemin FROM runs WHERE usage_calcule = 0 AND id > ? ORDER BY id LIMIT 1",
        )
        .bind(dernier)
        .fetch_optional(pool)
        .await?;
        let Some((id, chemin)) = suivant else {
            break;
        };
        dernier = id;
        let usage = {
            let _tour = DEPOTS.acquire().await?;
            let fichier = dossier(racine, &chemin).join("transcript.jsonl");
            match usage_du_fichier(&fichier, LIGNE_EXTRACTION_MAX).await {
                Ok(usage) => usage,
                // Illisible : compté vide, pour ne pas reboucler dessus.
                Err(error) => {
                    tracing::warn!(run = chemin, "usage illisible : {error}");
                    UsageRun::new()
                }
            }
        };
        // Une transaction : une rétention ne passe pas entre deux requêtes.
        let mut tx = pool.begin().await?;
        ecrire_usage(&mut tx, &chemin, &usage).await?;
        tx.commit().await?;
        faits += 1;
    }
    if faits > 0 {
        tracing::info!(runs = faits, "usage des runs rattrapé");
    }
    Ok(faits)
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
    usage_calcule: i64,
    u_messages: i64,
    u_entree: i64,
    u_sortie: i64,
    u_reflexion: i64,
    u_cache_5m: i64,
    u_cache_1h: i64,
    u_cache_lu: i64,
    u_recherches_web: i64,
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
            usage: (r.usage_calcule != 0).then_some(UsageTotaux {
                messages: r.u_messages,
                entree: r.u_entree,
                sortie: r.u_sortie,
                reflexion: r.u_reflexion,
                cache_5m: r.u_cache_5m,
                cache_1h: r.u_cache_1h,
                cache_lu: r.u_cache_lu,
                recherches_web: r.u_recherches_web,
            }),
            usage_modeles: Vec::new(),
        }
    }
}

#[derive(sqlx::FromRow)]
struct UsageModeleBrut {
    chemin: String,
    modele: String,
    palier: String,
    messages: i64,
    entree: i64,
    sortie: i64,
    reflexion: i64,
    cache_5m: i64,
    cache_1h: i64,
    cache_lu: i64,
    recherches_web: i64,
}

/// Remplit `usage_modeles` des runs donnés, en une requête. Les runs dont
/// l'usage n'est pas encore calculé n'ont aucune ligne : ils restent sans détail.
async fn ajouter_usage_modeles(pool: &SqlitePool, runs: &mut [RunResume]) -> sqlx::Result<()> {
    if runs.is_empty() {
        return Ok(());
    }
    let chemins: Vec<&str> = runs.iter().map(|r| r.id.as_str()).collect();
    let lignes: Vec<UsageModeleBrut> = sqlx::query_as(
        "SELECT chemin, modele, palier, messages, entree, sortie, reflexion, cache_5m, cache_1h,
                cache_lu, recherches_web
         FROM usage_runs WHERE chemin IN (SELECT value FROM json_each(?1))
         ORDER BY chemin, modele, palier",
    )
    .bind(serde_json::to_string(&chemins).unwrap_or_default())
    .fetch_all(pool)
    .await?;
    for l in lignes {
        if let Some(run) = runs.iter_mut().find(|r| r.id == l.chemin) {
            run.usage_modeles.push(UsageModele {
                modele: l.modele,
                palier: l.palier,
                usage: UsageTotaux {
                    messages: l.messages,
                    entree: l.entree,
                    sortie: l.sortie,
                    reflexion: l.reflexion,
                    cache_5m: l.cache_5m,
                    cache_1h: l.cache_1h,
                    cache_lu: l.cache_lu,
                    recherches_web: l.recherches_web,
                },
            });
        }
    }
    Ok(())
}

/// Les colonnes d'un run, avec les totaux de son usage (`FROM RUN_SOURCE`).
const RUN_COLONNES: &str = "r.chemin, r.compte, r.agent, r.modele, r.effort, r.tache, r.statut,
    r.debut, r.fin, r.outils, r.tokens, r.usage_calcule,
    COALESCE(SUM(u.messages), 0) AS u_messages, COALESCE(SUM(u.entree), 0) AS u_entree,
    COALESCE(SUM(u.sortie), 0) AS u_sortie, COALESCE(SUM(u.reflexion), 0) AS u_reflexion,
    COALESCE(SUM(u.cache_5m), 0) AS u_cache_5m, COALESCE(SUM(u.cache_1h), 0) AS u_cache_1h,
    COALESCE(SUM(u.cache_lu), 0) AS u_cache_lu,
    COALESCE(SUM(u.recherches_web), 0) AS u_recherches_web";
const RUN_SOURCE: &str = "runs r LEFT JOIN usage_runs u ON u.chemin = r.chemin";

/// Les runs, du plus récent au plus ancien, 50 par page : `avant` (secondes
/// Unix) donne la page suivante. `q` garde les runs dont la tâche, l'agent
/// ou le rapport contiennent tous les mots (requête nettoyée par
/// `index::fts_query`, comme pour les notes ; sans mot, aucun filtre).
pub async fn lister(
    pool: &SqlitePool,
    compte: Option<&str>,
    statut: Option<&str>,
    avant: Option<i64>,
    q: Option<&str>,
) -> sqlx::Result<Vec<RunResume>> {
    let fts = q.and_then(|q| fts_query(q, true));
    let filtre_mots = if fts.is_some() {
        " AND r.id IN (SELECT rowid FROM runs_fts WHERE runs_fts MATCH ?5)"
    } else {
        ""
    };
    let sql = format!(
        "SELECT {RUN_COLONNES} FROM {RUN_SOURCE}
         WHERE (?1 IS NULL OR r.compte = ?1) AND (?2 IS NULL OR r.statut = ?2) AND (?3 IS NULL OR r.created_at < ?3){filtre_mots}
         GROUP BY r.id ORDER BY r.created_at DESC, r.id DESC LIMIT ?4"
    );
    let mut requete = sqlx::query_as::<_, RunBrut>(&sql)
        .bind(compte)
        .bind(statut)
        .bind(avant)
        .bind(PAGE);
    if let Some(fts) = &fts {
        requete = requete.bind(fts);
    }
    let rows = requete.fetch_all(pool).await?;
    let mut runs: Vec<RunResume> = rows.into_iter().map(Into::into).collect();
    ajouter_usage_modeles(pool, &mut runs).await?;
    Ok(runs)
}

/// Les runs dont la tâche, l'agent ou le rapport contiennent les mots de
/// `q` (tous, puis n'importe lequel, comme les notes), du plus pertinent au
/// moins pertinent (bm25), avec un extrait du rapport autour des mots
/// (jamais la transcription, qui n'est pas dans `runs_fts`).
pub async fn chercher(pool: &SqlitePool, q: &str, limit: i64) -> sqlx::Result<Vec<(i64, String)>> {
    let Some(tous) = fts_query(q, true) else {
        return Ok(Vec::new());
    };
    let trouves = chercher_une_fois(pool, &tous, limit).await?;
    if !trouves.is_empty() {
        return Ok(trouves);
    }
    match fts_query(q, false) {
        Some(un) if un != tous => chercher_une_fois(pool, &un, limit).await,
        _ => Ok(trouves),
    }
}

async fn chercher_une_fois(
    pool: &SqlitePool,
    fts: &str,
    limit: i64,
) -> sqlx::Result<Vec<(i64, String)>> {
    sqlx::query_as(
        "SELECT rowid, snippet(runs_fts, 2, '', '', '…', 30) FROM runs_fts
         WHERE runs_fts MATCH ? ORDER BY bm25(runs_fts), rowid LIMIT ?",
    )
    .bind(fts)
    .bind(limit)
    .fetch_all(pool)
    .await
}

/// (id, chemin, tâche, début) des runs donnés par leur id interne.
pub async fn lignes(
    pool: &SqlitePool,
    ids: &[i64],
) -> sqlx::Result<Vec<(i64, String, String, i64)>> {
    sqlx::query_as(
        "SELECT id, chemin, tache, debut FROM runs WHERE id IN (SELECT value FROM json_each(?))",
    )
    .bind(serde_json::to_string(ids).unwrap_or_default())
    .fetch_all(pool)
    .await
}

/// Les débuts (secondes Unix) des jours de Paris qui couvrent
/// `[depuis, jusqua[`, dans l'ordre : minuit à Paris, donc 23 h ou 25 h
/// d'écart au changement d'heure (`time.rs` calcule le fuseau, pas ici).
fn debuts_de_jours(depuis: i64, jusqua: i64) -> Vec<i64> {
    let dernier = time::paris_date(jusqua - 1);
    std::iter::successors(Some(time::paris_date(depuis)), |d| d.succ_opt())
        .take_while(|d| *d <= dernier)
        .map(time::day_start)
        .collect()
}

/// L'usage par jour de Paris et par étiquettes, des runs commencés dans
/// `[depuis, jusqua[` : des nombres et des étiquettes seulement. Le jour d'une
/// ligne est celui de son début (`usage_runs.debut`) ; pour la conversation
/// principale, c'est le début du premier dépôt de la session ce jour UTC (voir
/// `deposer_usage`).
pub async fn historique(
    pool: &SqlitePool,
    depuis: i64,
    jusqua: i64,
    compte: Option<&str>,
) -> sqlx::Result<Historique> {
    let mut lignes: Vec<HistoriqueLigneBrute> = sqlx::query_as(
        "SELECT (SELECT MAX(value) FROM json_each(?5) WHERE value <= debut) AS jour,
                modele, palier, compte, agent, effort, statut,
                COUNT(*) AS runs, COALESCE(SUM(duree), 0) AS duree, SUM(outils) AS outils,
                SUM(messages) AS messages, SUM(entree) AS entree, SUM(sortie) AS sortie,
                SUM(reflexion) AS reflexion, SUM(cache_5m) AS cache_5m, SUM(cache_1h) AS cache_1h,
                SUM(cache_lu) AS cache_lu, SUM(recherches_web) AS recherches_web
         FROM usage_runs
         WHERE debut >= ?1 AND debut < ?2 AND (?3 IS NULL OR compte = ?3)
         GROUP BY jour, modele, palier, compte, agent, effort, statut
         ORDER BY jour, modele, palier, compte, agent, effort, statut
         LIMIT ?4",
    )
    .bind(depuis)
    .bind(jusqua)
    .bind(compte)
    .bind(HISTORIQUE_LIGNES_MAX + 1)
    .bind(serde_json::to_string(&debuts_de_jours(depuis, jusqua)).unwrap_or_default())
    .fetch_all(pool)
    .await?;
    let tronque = lignes.len() as i64 > HISTORIQUE_LIGNES_MAX;
    lignes.truncate(HISTORIQUE_LIGNES_MAX as usize);
    Ok(Historique {
        depuis,
        jusqua,
        lignes: lignes.into_iter().map(Into::into).collect(),
        tronque,
    })
}

#[derive(sqlx::FromRow)]
struct HistoriqueLigneBrute {
    jour: i64,
    modele: String,
    palier: String,
    compte: String,
    agent: String,
    effort: String,
    statut: String,
    runs: i64,
    duree: i64,
    outils: i64,
    messages: i64,
    entree: i64,
    sortie: i64,
    reflexion: i64,
    cache_5m: i64,
    cache_1h: i64,
    cache_lu: i64,
    recherches_web: i64,
}

impl From<HistoriqueLigneBrute> for HistoriqueLigne {
    fn from(l: HistoriqueLigneBrute) -> Self {
        HistoriqueLigne {
            jour: l.jour,
            modele: l.modele,
            palier: l.palier,
            compte: l.compte,
            agent: l.agent,
            effort: l.effort,
            statut: l.statut,
            runs: l.runs,
            duree: l.duree,
            outils: l.outils,
            usage: UsageTotaux {
                messages: l.messages,
                entree: l.entree,
                sortie: l.sortie,
                reflexion: l.reflexion,
                cache_5m: l.cache_5m,
                cache_1h: l.cache_1h,
                cache_lu: l.cache_lu,
                recherches_web: l.recherches_web,
            },
        }
    }
}

/// Un run complet : en-tête, rapport final, fichiers.
pub async fn detail(pool: &SqlitePool, racine: &Path, id: &str) -> anyhow::Result<Option<Run>> {
    let row: Option<RunBrut> = sqlx::query_as(&format!(
        "SELECT {RUN_COLONNES} FROM {RUN_SOURCE} WHERE r.chemin = ? GROUP BY r.id"
    ))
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
    let mut resume = [RunResume::from(row)];
    ajouter_usage_modeles(pool, &mut resume).await?;
    let [resume] = resume;
    Ok(Some(Run {
        resume,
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
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM usage_runs WHERE chemin = ?")
        .bind(chemin)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM runs WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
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
    // La conversation principale n'a ni run ni dossier : ses lignes d'usage
    // suivent la même durée de rétention.
    sqlx::query("DELETE FROM usage_runs WHERE agent = ? AND debut < ?")
        .bind(AGENT_PRINCIPAL)
        .bind(now - jours * 86_400)
        .execute(pool)
        .await?;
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
                let Some((meta, rapport)) = lire_run_md(&text) else {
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
                let usage =
                    usage_du_fichier(&run.path().join("transcript.jsonl"), LIGNE_EXTRACTION_MAX)
                        .await
                        .unwrap_or_else(|error| {
                            tracing::warn!(run = nom, "usage illisible : {error}");
                            UsageRun::new()
                        });
                trouves.push((format!("{nom_jour}/{nom}"), meta, rapport, fichiers, usage));
            }
        }
    }
    let mut tx = pool.begin().await?;
    // Les lignes de la conversation principale ne viennent d'aucun dossier :
    // elles restent.
    sqlx::query("DELETE FROM usage_runs WHERE agent <> ?")
        .bind(AGENT_PRINCIPAL)
        .execute(&mut *tx)
        .await?;
    // Les runs sans dossier partent (le déclencheur `runs_efface` retire
    // leur recherche et leurs morceaux) ; les autres sont mis à jour sur
    // place, sous le même id : leurs vecteurs encore valables restent.
    let chemins: Vec<&str> = trouves.iter().map(|t| t.0.as_str()).collect();
    sqlx::query("DELETE FROM runs WHERE chemin NOT IN (SELECT value FROM json_each(?))")
        .bind(serde_json::to_string(&chemins).unwrap_or_default())
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM runs_fts")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM morceaux WHERE source = 'run' AND ref NOT IN (SELECT id FROM runs)")
        .execute(&mut *tx)
        .await?;
    for (chemin, meta, rapport, fichiers, usage) in &trouves {
        indexer_dans(&mut tx, chemin, meta, rapport, fichiers, usage).await?;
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
        let mut tampon = Vec::new();
        let mut vues = Vec::new();
        while let Some(trop) = lire_ligne(&mut lecteur, &mut tampon, 100).await.unwrap() {
            vues.push((trop, tampon.len()));
        }
        assert_eq!(vues, vec![(false, 5), (true, 0), (false, 7)]);
    }

    #[tokio::test]
    async fn depot_ligne_au_dela_du_plafond_ecartee_et_pas_extraite() {
        let (pool, racine) = banc().await;
        // Plus de 8 Mio sur une seule ligne : la capture est ignorée, la
        // ligne (qu'on ne peut pas trier) est remplacée par un repère, rien
        // ne plante.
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
        assert!(!transcription.contains(&enorme));
        assert!(transcription.contains("memoire_ligne_ecartee"));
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

    #[tokio::test]
    async fn usage_d_une_ligne_trop_longue_ignore() {
        let (pool, racine) = banc().await;
        let limites = Limites {
            ligne: 400,
            captures_octets: 100,
        };
        let usage = |id: &str, texte: &str| {
            serde_json::json!({"type":"assistant","message":{"id":id,"model":"m","role":"assistant",
                "content":[{"type":"text","text":texte}],"usage":{"input_tokens":1,"output_tokens":2}}})
            .to_string()
        };
        let longue = usage("long", &"x".repeat(500));
        assert!(longue.len() > limites.ligne);
        let corps = format!(
            "{META}\n{longue}\n{{\"usage\": illisible\n{}\n{}\n",
            usage("a", "Fin."),
            usage("a", "Fin.")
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
        let attendu = UsageTotaux {
            messages: 1,
            entree: 1,
            sortie: 2,
            ..Default::default()
        };
        assert_eq!(run.usage, Some(attendu));
        // Relu depuis le disque, avec le même plafond : même résultat.
        let relu = usage_du_fichier(
            &dossier(&racine, &run.id).join("transcript.jsonl"),
            limites.ligne,
        )
        .await
        .unwrap();
        assert_eq!(super::super::usage::total(relu.values()), attendu);
        let detail = detail(&pool, &racine, &run.id).await.unwrap().unwrap();
        assert_eq!(detail.resume.usage, Some(attendu));
        let _ = std::fs::remove_dir_all(racine.parent().unwrap());
    }

    /// Un instant lu « 2026-12-12T23:30:00Z ».
    fn t(rfc3339: &str) -> i64 {
        chrono::DateTime::parse_from_rfc3339(rfc3339)
            .unwrap()
            .timestamp()
    }

    #[test]
    fn debuts_de_jours_de_paris_avec_les_jours_de_23_et_25_heures() {
        // Hiver : minuit à Paris, 23 h UTC la veille.
        assert_eq!(
            debuts_de_jours(t("2026-12-10T00:00:00Z"), t("2026-12-12T23:00:00Z")),
            [
                t("2026-12-09T23:00:00Z"),
                t("2026-12-10T23:00:00Z"),
                t("2026-12-11T23:00:00Z")
            ]
        );
        // La borne haute est exclue ; une seconde de plus ouvre un jour.
        assert_eq!(
            debuts_de_jours(t("2026-12-10T00:00:00Z"), t("2026-12-12T23:00:01Z")).len(),
            4
        );
        // Fin d'heure d'été (25 octobre 2026, 25 heures) : 22 h UTC, puis 23 h.
        assert_eq!(
            debuts_de_jours(t("2026-10-24T12:00:00Z"), t("2026-10-26T12:00:00Z")),
            [
                t("2026-10-23T22:00:00Z"),
                t("2026-10-24T22:00:00Z"),
                t("2026-10-25T23:00:00Z")
            ]
        );
        // Début d'heure d'été (28 mars 2027, 23 heures) : 23 h UTC, puis 22 h.
        assert_eq!(
            debuts_de_jours(t("2027-03-27T12:00:00Z"), t("2027-03-29T12:00:00Z")),
            [
                t("2027-03-26T23:00:00Z"),
                t("2027-03-27T23:00:00Z"),
                t("2027-03-28T22:00:00Z")
            ]
        );
    }

    async fn ligne_usage(pool: &SqlitePool, chemin: &str, debut: i64, entree: i64) {
        sqlx::query(
            "INSERT INTO usage_runs (chemin, modele, palier, compte, agent, debut, messages, entree)
             VALUES (?, 'm', 'standard', 'c', 'a', ?, 1, ?)",
        )
        .bind(chemin)
        .bind(debut)
        .bind(entree)
        .execute(pool)
        .await
        .unwrap();
    }

    /// Les jours de l'historique sont des jours de Paris : 23 h 30 UTC est le
    /// jour suivant, au changement d'heure comme le reste de l'année.
    #[tokio::test]
    async fn l_historique_groupe_par_jour_de_paris() {
        let (pool, racine) = banc().await;
        let cas = [
            // (instant UTC, début du jour de Paris attendu)
            ("2026-12-12T22:59:59Z", "2026-12-11T23:00:00Z"),
            ("2026-12-12T23:00:00Z", "2026-12-12T23:00:00Z"),
            ("2026-12-12T23:30:00Z", "2026-12-12T23:00:00Z"),
            ("2026-12-13T10:00:00Z", "2026-12-12T23:00:00Z"),
            // Heure d'été : minuit à Paris, c'est 22 h UTC.
            ("2026-07-14T21:59:59Z", "2026-07-13T22:00:00Z"),
            ("2026-07-14T22:00:00Z", "2026-07-14T22:00:00Z"),
            // Jour de 25 heures (25 octobre 2026) : 0 h 30 CEST, puis 23 h 30 CET.
            ("2026-10-24T22:30:00Z", "2026-10-24T22:00:00Z"),
            ("2026-10-25T22:30:00Z", "2026-10-24T22:00:00Z"),
            ("2026-10-25T23:00:00Z", "2026-10-25T23:00:00Z"),
            // Jour de 23 heures (28 mars 2027).
            ("2027-03-28T21:59:59Z", "2027-03-27T23:00:00Z"),
            ("2027-03-28T22:00:00Z", "2027-03-28T22:00:00Z"),
        ];
        for (i, (instant, _)) in cas.iter().enumerate() {
            ligne_usage(&pool, &format!("r/{i}"), t(instant), 1).await;
        }
        let h = historique(
            &pool,
            t("2026-07-01T00:00:00Z"),
            t("2027-04-01T00:00:00Z"),
            None,
        )
        .await
        .unwrap();
        assert!(!h.tronque);
        let mut obtenu: Vec<i64> = h.lignes.iter().map(|l| l.jour).collect();
        let mut attendu: Vec<i64> = cas.iter().map(|(_, j)| t(j)).collect();
        obtenu.sort_unstable();
        attendu.sort_unstable();
        attendu.dedup();
        assert_eq!(obtenu, attendu);
        // Deux lignes du même jour de Paris se somment.
        let somme = |jour: &str| {
            h.lignes
                .iter()
                .find(|l| l.jour == t(jour))
                .map(|l| (l.usage.entree, l.runs))
        };
        assert_eq!(somme("2026-12-12T23:00:00Z"), Some((3, 3)));
        assert_eq!(somme("2026-10-24T22:00:00Z"), Some((2, 2)));
        // La borne basse est celle de `debut`, pas du jour : rien avant.
        let h = historique(
            &pool,
            t("2026-12-12T23:30:00Z"),
            t("2026-12-14T00:00:00Z"),
            None,
        )
        .await
        .unwrap();
        assert_eq!(h.lignes.len(), 1);
        assert_eq!(h.lignes[0].jour, t("2026-12-12T23:00:00Z"));
        assert_eq!(h.lignes[0].usage.entree, 2);
        let _ = std::fs::remove_dir_all(racine.parent().unwrap());
    }

    /// Un run à deux modèles rend son usage par (modèle, palier), dans la
    /// liste comme dans le détail, et la somme des lignes est le total.
    #[tokio::test]
    async fn un_run_rend_son_usage_par_modele_et_par_palier() {
        let (pool, racine) = banc().await;
        let api = |id: &str, modele: &str, entree: i64, sortie: i64| {
            serde_json::json!({"type":"assistant","message":{"id":id,"model":modele,
                "role":"assistant","content":[{"type":"text","text":"Fini."}],
                "usage":{"input_tokens":entree,"output_tokens":sortie}}})
            .to_string()
        };
        let corps = format!(
            "{META}\n{}\n{}\n{}\n",
            api("a", "claude-opus-5-5", 10, 5),
            api("b", "claude-haiku-5-5", 100_001, 7),
            api("c", "claude-haiku-5-5", 20, 1),
        );
        let run = recevoir(
            &pool,
            &racine,
            Body::from(corps),
            1_765_190_500,
            &GardeComptes::default(),
        )
        .await
        .unwrap();
        let cles = |r: &RunResume| -> Vec<(String, String, i64, i64)> {
            r.usage_modeles
                .iter()
                .map(|l| {
                    (
                        l.modele.clone(),
                        l.palier.clone(),
                        l.usage.entree,
                        l.usage.sortie,
                    )
                })
                .collect()
        };
        let attendu = vec![
            (
                "claude-haiku-5-5".to_string(),
                "long".to_string(),
                100_001,
                7,
            ),
            (
                "claude-haiku-5-5".to_string(),
                "standard".to_string(),
                20,
                1,
            ),
            ("claude-opus-5-5".to_string(), "standard".to_string(), 10, 5),
        ];
        let mut recu = cles(&run);
        recu.sort();
        assert_eq!(recu, attendu);
        let liste = lister(&pool, None, None, None, None).await.unwrap();
        assert_eq!(liste.len(), 1);
        assert_eq!(cles(&liste[0]), attendu);
        let d = detail(&pool, &racine, &run.id).await.unwrap().unwrap();
        assert_eq!(cles(&d.resume), attendu);
        let somme = super::super::usage::total(d.resume.usage_modeles.iter().map(|l| &l.usage));
        assert_eq!(Some(somme), d.resume.usage);
        // L'ancien format reste lisible : un service sans le champ, un client sans détail.
        let v = serde_json::to_value(&d.resume).unwrap();
        let mut ancien = v.clone();
        ancien.as_object_mut().unwrap().remove("usage_modeles");
        let lu: RunResume = serde_json::from_value(ancien).unwrap();
        assert!(lu.usage_modeles.is_empty());
        assert_eq!(lu.usage, d.resume.usage);
        // Un run sans usage ne porte pas le champ du tout.
        let mut sans = d.resume.clone();
        sans.usage_modeles.clear();
        assert!(
            serde_json::to_value(&sans)
                .unwrap()
                .get("usage_modeles")
                .is_none()
        );
        let _ = std::fs::remove_dir_all(racine.parent().unwrap());
    }

    fn depot_essai(session: &str, debut: i64, messages: i64) -> DepotUsage {
        serde_json::from_value(serde_json::json!({
            "compte": "compte1", "session": session, "debut": debut, "fin": debut + 10,
            "lignes": [{"modele": "claude-opus-5-5", "palier": "standard", "messages": messages,
                "entree": 10, "sortie": 5, "reflexion": 1, "cache_5m": 2, "cache_1h": 3,
                "cache_lu": 100, "recherches_web": 1}]
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn usage_principal_additionne_et_ne_garde_que_des_nombres() {
        let (pool, racine) = banc().await;
        let now = 1_797_076_800; // 12 décembre 2026, 12 h UTC
        let comptes = GardeComptes::new(Some(vec!["compte1".into()]));
        deposer_usage(&pool, &comptes, &depot_essai("s1", now - 120, 2), now)
            .await
            .unwrap();
        deposer_usage(&pool, &comptes, &depot_essai("s1", now - 300, 3), now)
            .await
            .unwrap();
        // Une autre session, un autre jour.
        deposer_usage(
            &pool,
            &comptes,
            &depot_essai("s2", now - 86_400 - 120, 1),
            now,
        )
        .await
        .unwrap();
        type Ligne = (String, String, String, String, i64, i64, i64, i64, i64, i64);
        let lignes: Vec<Ligne> = sqlx::query_as(
            "SELECT chemin, agent, compte, statut, debut, messages, entree, cache_lu, cache_1h,
                        recherches_web FROM usage_runs ORDER BY chemin",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(lignes.len(), 2, "{lignes:?}");
        // Deux dépôts de s1 : sommes, et le plus ancien début.
        assert_eq!(
            lignes[1],
            (
                "principal/2026-12-12/s1".into(),
                "principal".into(),
                "compte1".into(),
                "ok".into(),
                now - 300,
                5,
                20,
                200,
                6,
                2
            )
        );
        assert_eq!(lignes[0].0, "principal/2026-12-11/s2");
        // Aucun run, aucun fichier : rien d'autre que les nombres et les étiquettes.
        let (runs,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM runs")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(runs, 0);
        // Compte hors de MEMOIRE_COMPTES, dépôt hors bornes : refusés, rien d'écrit.
        let mut autre = depot_essai("s3", now - 60, 1);
        autre.compte = "compte9".into();
        let e = deposer_usage(&pool, &comptes, &autre, now)
            .await
            .unwrap_err();
        assert!(matches!(e, ErreurRun::Invalide(m) if m.contains("compte9")));
        let ancien = depot_essai("s4", now - 91 * 86_400, 1);
        assert!(matches!(
            deposer_usage(&pool, &comptes, &ancien, now).await,
            Err(ErreurRun::Invalide(_))
        ));
        let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM usage_runs")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 2);
        // La reconstruction depuis les dossiers garde ces lignes ; la rétention
        // efface celles de plus de 90 jours, et elles seules.
        reindexer(&pool, &racine).await.unwrap();
        let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM usage_runs")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 2);
        retention(&pool, &racine, now + 89 * 86_400, 90, u64::MAX)
            .await
            .unwrap();
        let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM usage_runs")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 1, "s2 (hier) a plus de 90 jours, pas s1 (aujourd'hui)");
        let _ = std::fs::remove_dir_all(racine.parent().unwrap());
    }

    #[test]
    fn un_sous_agent_ne_se_fait_pas_passer_pour_la_conversation_principale() {
        let mut meta = MetaRun {
            compte: "perso".into(),
            agent_type: "principal".into(),
            ..Default::default()
        };
        verifier(&mut meta, 1).unwrap();
        assert_eq!(meta.agent_type, "principal-agent");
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
